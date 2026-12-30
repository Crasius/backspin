//! The menus about clips of the library: of a tile, of a day and of a group. What add-ons have in
//! them, and how it is merged, is [`ui_view::menu::clips`]; here is what the library knows of its
//! clips, and the menu of a [`heading`].
//!
//! - An add-on that decides per clip is asked as the button goes down on the tile or the pointer
//!   comes to its More plate ([`ask`]).
//! - `crate::ui::menu` and [`heading`] say where each group stands.
//! - An entry's key works while the menu is closed ([`super::keys`]).
//! - What an entry opens stands at the tile, the button or the heading it was picked on.
//!
//! [`ask`]: ui_view::menu::clips::ask

use std::borrow::Cow;

use backspin_contract::clip::ClipId as ContractClip;
use backspin_contract::group::Known;
use backspin_contract::link::About;
use backspin_contract::op::Track;
use backspin_contract::place::{Content, Place};
use bsp_model::clip::AudioTrackKind;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::{Id, Rect, Response, Ui};
use ui_view::Places;
use ui_view::menu::clips::{self, Clips, Target};
use ui_view::menu::{self, Choice, Line, Rests, Whose};

use super::heading::Said;
use crate::logic::Model;
use crate::ui::tile::Ask;

/// What stands in a menu of the library since it opened.
pub(in crate::ui) type Stood = clips::Stood<Ask>;
/// What an add-on or a storage has for a group of it.
pub(in crate::ui) type Part = clips::Part<Ask>;

/// The menu in `place` of `clips`, as the library has them; `at` is the one it opened on.
pub(in crate::ui) fn target_of<'a>(
    (places, place): (&'a Places, Place),
    model: &'a Model,
    clips: &[ClipId],
    at: Option<ClipId>,
) -> Target<'a> {
    let game = game_of(clips.iter().filter_map(|&clip| model.entry(clip)));
    let at = at.map(|at| known_of(model, &[at]));
    Target { places, place, clips: Cow::Owned(known_of(model, clips)), at, game }
}

/// What the library knows of `clips` together.
pub(in crate::ui) fn known_of(model: &Model, clips: &[ClipId]) -> Clips {
    let have = |kind: AudioTrackKind| {
        clips.iter().all(|&clip| {
            let entry = model.entry(clip);
            entry.is_some_and(|own| own.sidecar.audio.iter().any(|track| track.kind == kind))
        })
    };
    let kinds = [
        (AudioTrackKind::Game, Track::Game),
        (AudioTrackKind::System, Track::Others),
        (AudioTrackKind::Microphone, Track::Microphone),
    ];
    Clips {
        ids: ids(clips),
        is_here: clips.iter().all(|&clip| model.is_here(clip)),
        tracks: kinds.into_iter().filter_map(|(kind, track)| have(kind).then_some(track)).collect(),
        is_saving: clips.iter().any(|&clip| model.is_pending(clip)),
    }
}

/// The game all of `clips` are of; none where they are of several.
pub(in crate::ui) fn game_of<'m>(
    clips: impl IntoIterator<Item = &'m ClipEntry>,
) -> Option<&'m str> {
    let mut games = clips.into_iter().map(|clip| clip.sidecar.game.as_str());
    let first = games.next()?;
    games.all(|game| game == first).then_some(first)
}

pub(in crate::ui) fn about(clips: &[ClipId]) -> About {
    About::Clips(ids(clips))
}

fn ids(clips: &[ClipId]) -> Vec<ContractClip> {
    clips.iter().map(|clip| ContractClip(clip.as_u128())).collect()
}

/// The clips something in a menu is about.
pub(in crate::ui) fn clips_in(about: &About) -> Vec<ClipId> {
    let About::Clips(clips) = about else { return Vec::new() };
    clips.iter().map(|clip| ClipId::from_u128(clip.0)).collect()
}

/// Does what the user picked at `owner`, on its clips as the library has them now
/// ([`clips::choose`]).
pub(in crate::ui) fn choose(
    (places, model): (&Places, &Model),
    choice: &Choice,
    owner: (Rect, Option<Id>),
) {
    let clips = known_of(model, &clips_in(&choice.whose.about));
    clips::choose(places, &clips, choice, owner);
}

/// Where the tile of `clip` stands, for what opens at it, and its id, which gets the focus back.
pub(in crate::ui) fn tile_of(ctx: &egui::Context, clip: ClipId) -> (Rect, Option<Id>) {
    let tile = crate::ui::tile::tile_id(clip);
    (ctx.read_response(tile).map_or(Rect::NOTHING, |response| response.rect), Some(tile))
}

/// The menu of a group's or a day's heading `owner` while it is open: the group's own entries, then
/// those the add-ons have for any (`target`), by what they belong to as in a clip's menu.
pub(in crate::ui) fn heading(
    ui: &Ui,
    owner: &Response,
    group: Option<&Said>,
    (target, model): (&Target<'_>, &Model),
) -> bool {
    let places = target.places;
    let make = || {
        let own = group.map(|group| own_entries(places, group)).unwrap_or_default().into_iter();
        let whose = |line| (group.map_or_else(String::new, |own| own.added.addon.clone()), line);
        let own = own.map(whose).collect();
        let mut stood = Stood::of(Some(target), Vec::new(), own);
        if let Some(group) = group {
            stood.asks(whose_of(group));
        }
        stood.is_opened = is_one_to_open(&heading_blocks(stood.clone()));
        stood
    };
    let Some(mut held) = menu::held(ui, owner, make) else { return false };
    Stood::renew(&mut held, (ui, Some(places)), |_| None);
    let mut blocks = heading_blocks((*held.what).clone());
    if held.what.is_opened {
        blocks = blocks.map(|block| block.into_iter().flat_map(|line| line.beside).collect());
    }
    if blocks.iter().all(Vec::is_empty) {
        return false;
    }
    if let Some(Ask::Added(choice)) = menu::show(ui, owner, &blocks) {
        choose((places, model), &choice, (owner.rect, Some(owner.id)));
    }
    true
}

/// The blocks of a heading's menu: the group's own entries with what it is about, what sorts,
/// makes and gives, and the rest.
fn heading_blocks(mut stood: Stood) -> [Vec<Line<Ask>>; 3] {
    let mut own = std::mem::take(&mut stood.own);
    own.extend(stood.take(Known::About));
    let known = [Known::Organise, Known::Make, Known::Share];
    let sorts = known.into_iter().flat_map(|known| stood.take(known)).collect();
    [own, sorts, stood.rest()]
}

/// Whether a menu that opens is a single line that only opens others: then it shows those at once,
/// until it closes.
fn is_one_to_open(blocks: &[Vec<Line<Ask>>; 3]) -> bool {
    let mut lines = blocks.iter().flatten();
    let is_it = |line: &Line<Ask>| {
        line.pick.is_none() && line.rests == Rests::No && !line.beside.is_empty()
    };
    lines.next().is_some_and(is_it) && lines.next().is_none()
}

/// The view the heading `group` is from.
fn whose_of(group: &Said) -> Whose {
    group.added.whose(group.about.clone())
}

/// The own entries of `group`, as the add-on answered them last. What the wall shows can be older
/// than that, from before the add-on started: then they stand as the user reads them and rest.
fn own_entries(places: &Places, group: &Said) -> Vec<Line<Ask>> {
    let Some(shown) = group.group() else { return Vec::new() };
    let whose = whose_of(group);
    let answer = places.answer_of(&whose);
    let now = answer.as_ref().and_then(|(content, answer)| match &**content {
        Content::Groups(groups) => Some((groups.iter().find(|own| own.key == shown.key)?, answer)),
        _ => None,
    });
    let entry = |action| now.map(|(_, answer)| (*answer, action));
    let pick = |action| Choice { whose: whose.clone(), entry: entry(action) }.into();
    let mut lines = menu::lines(now.map_or(&shown.menu, |(own, _)| &own.menu), &pick);
    lines.retain(|line| !line.is_separator());
    if now.is_none() {
        for line in &mut lines {
            line.rests = Rests::Silent;
        }
    }
    lines
}

/// Whether a heading over clips of `game` has a menu.
pub(in crate::ui) fn has_any(places: &Places, group: Option<&Said>, game: Option<&str>) -> bool {
    group.and_then(Said::group).is_some_and(|group| !group.menu.is_empty())
        || !places.at(&Place::GroupMenu, game).is_empty()
}
