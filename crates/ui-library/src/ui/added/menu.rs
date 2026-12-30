//! The entries add-ons put into a clip's menu and into the menu of a day or a group.
//!
//! - A clip's menu holds the entries for its game and those for every game; on a selection only
//!   those that fit all its clips, in their words for several, and none that takes one clip alone.
//!   An entry that needs the video or a track of sound rests, with the reason, where a clip has
//!   none, and one that changes the clip while a change of it is being saved: the app knows that
//!   without asking.
//! - An entry whose add-on decides per clip ([`Does::Asks`]) is asked for as the button goes down on
//!   the tile or the pointer comes to its More plate ([`ask`]), so its entries are there when the
//!   menu opens. Until the answer it stands there resting under its own name. One for a single clip
//!   is asked about the clip whose menu it is, also in the menu of a selection.
//! - **What is alike stands together**, by the groups the entries name
//!   ([`backspin_contract::group`]), whichever add-on they are from. [`Stood`] merges them as the
//!   menu opens and keeps that until it closes ([`ui_view::menu`]); `crate::ui::menu` and
//!   [`heading`] say where each group stands.
//! - An entry's key works on the clip with the keyboard, or the selection it is in
//!   ([`keys`](fn@keys)), wherever the menu is closed. With no clip under the keyboard it works on
//!   the selection for an entry that has a button in the selection's bar
//!   (`crate::ui::added::buttons`).
//! - What an entry opens stands at the tile, the button or the heading it was picked on
//!   ([`Places::picked_at`]).

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::ClipId as ContractClip;
use backspin_contract::group::{Group, Known};
use backspin_contract::link::About;
use backspin_contract::op::Track;
use backspin_contract::place::{Content, Contribution, Does, Place, counted};
use backspin_contract::view::MenuEntry;
use bsp_groups::{Here, Merged, Own, Row};
use bsp_i18n::{Text, text};
use bsp_model::clip::AudioTrackKind;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::{Event, Id, Rect, Response, Ui, Vec2};
use ui_view::menu::{self, Choice, Held, Line, Rests, Waits, Whose};
use ui_view::{Added, KeyTurn, Places};

use super::heading::Said;
use crate::logic::Model;
use crate::ui::Page;
use crate::ui::tile::Ask;

/// Why an entry rests that needs the video, on one clip and on a selection.
const NOT_HERE: Text = text!("menu.why.not_here");
const NOT_ALL_HERE: Text = text!("menu.why.not_all_here");
/// Why one rests that needs a track of sound the clips do not have.
const NO_TRACK: Text = text!("menu.why.no_track");
/// Why one rests that changes the clips, while a change of one of a selection is being saved. On one
/// clip it rests without a word, as the app's own entries do.
const SAVING: Text = text!("menu.why.saving");

/// What a menu is about: its clips and what the app knows of them.
pub(in crate::ui) struct Target<'a> {
    pub places: &'a Places,
    pub place: Place,
    pub model: &'a Model,
    pub clips: &'a [ClipId],
    /// The clip the menu opened on; none for a day's or a group's.
    pub at: Option<ClipId>,
    /// The game all of them are of; none where they are of several.
    pub game: Option<&'a str>,
    pub common: Cow<'a, Common>,
}

/// What the app knows of the clips of a menu together, which an entry can rest for.
#[derive(Clone, Debug, Default)]
pub(in crate::ui) struct Common {
    /// The video of each is on this PC.
    pub is_here: bool,
    /// The tracks of sound each of them has.
    pub tracks: Vec<AudioTrackKind>,
    /// A change of one of them is being saved.
    pub is_saving: bool,
}

impl Common {
    pub fn of(model: &Model, clips: &[ClipId]) -> Self {
        let kinds = [AudioTrackKind::Game, AudioTrackKind::System, AudioTrackKind::Microphone];
        let have = |kind: &AudioTrackKind| {
            clips.iter().all(|&clip| {
                let entry = model.entry(clip);
                entry.is_some_and(|own| own.sidecar.audio.iter().any(|track| track.kind == *kind))
            })
        };
        Self {
            is_here: clips.iter().all(|&clip| model.is_here(clip)),
            tracks: kinds.into_iter().filter(have).collect(),
            is_saving: clips.iter().any(|&clip| model.is_pending(clip)),
        }
    }
}

impl<'a> Target<'a> {
    /// The menu in `place` of `clips`, as the library has them.
    pub fn of(
        (places, place): (&'a Places, Place),
        model: &'a Model,
        clips: &'a [ClipId],
        at: Option<ClipId>,
    ) -> Self {
        let game = game_of(clips.iter().filter_map(|&clip| model.entry(clip)));
        let common = Cow::Owned(Common::of(model, clips));
        Self { places, place, model, clips, at, game, common }
    }
}

impl Target<'_> {
    /// The clips `own` is about: one for a single clip that is asked is about the clip whose menu it
    /// is. None where it does not stand in the menu of these clips.
    fn clips_of(&self, own: &Contribution) -> Option<&[ClipId]> {
        match &self.at {
            _ if self.clips.len() <= 1 || !own.one_clip => Some(self.clips),
            Some(at) if own.does == Does::Asks => Some(std::slice::from_ref(at)),
            _ => None,
        }
    }

    /// Who fills this place for these clips.
    pub fn added(&self) -> Vec<Rc<Added>> {
        self.places.at(&self.place, self.game)
    }

    /// Whether `own` can be done to all of these clips, as far as the app knows it.
    pub fn can(&self, own: &Contribution) -> bool {
        self.clips_of(own).is_some_and(|clips| self.rests(own, clips) == Rests::No)
    }

    /// Whether `own` rests on these clips, and why, as far as the app knows it without asking. Its
    /// line, its button and its key all go by this, as they are drawn and once more as the user
    /// picks them ([`choose`]).
    fn rests(&self, own: &Contribution, clips: &[ClipId]) -> Rests {
        match self.why(own, clips) {
            Some(why) => Rests::Because(why.get().to_owned()),
            None if !(own.changes_clip && self.common.is_saving) => Rests::No,
            None if clips.len() > 1 => Rests::Because(SAVING.get().to_owned()),
            None => Rests::Silent,
        }
    }

    /// The line of an entry that runs, on `clips`.
    fn runs(&self, added: &Added, clips: &[ClipId]) -> Line<Ask> {
        let pick = Some(Ask::Added(Choice { whose: whose_on(added, clips), entry: None }));
        Line { pick, ..self.line(&added.contribution, clips) }
    }

    /// The line of an entry with a button in the bar of the selection.
    pub fn in_bar(&self, added: &Added) -> Line<Ask> {
        self.runs(added, self.clips)
    }

    /// Whether the button of `own` in that bar rests, and why: as its line does.
    pub fn rests_in_bar(&self, own: &Contribution) -> Rests {
        self.rests(own, self.clips)
    }

    /// What a pick of `added` on all of these clips stands for.
    pub fn choice(&self, added: &Added) -> Choice {
        Choice { whose: whose_on(added, self.clips), entry: None }
    }

    /// The line of `own` on `clips`, which nothing can pick yet.
    fn line(&self, own: &Contribution, clips: &[ClipId]) -> Line<Ask> {
        let count = clips.len();
        let words = own.title_of_many.as_str();
        let many = (count > 1 && !words.is_empty()).then(|| counted(words, count));
        // Under the word of a group it is called by its title, also on several clips.
        let (label, alone) = if own.alone.is_empty() {
            (many.unwrap_or_else(|| own.title.clone()), String::new())
        } else {
            (own.title.clone(), many.unwrap_or_else(|| own.alone.clone()))
        };
        let rests = self.rests(own, clips);
        let key = own.key.clone().unwrap_or_default();
        Line { label, alone, key, rests, ..Line::default() }
    }

    /// What the add-ons have for this place, and the views it is from. One that has nothing for
    /// these clips still counts for whether another stands alone in its group.
    fn parts(&self) -> (Vec<Part>, Vec<Asked>) {
        let (mut parts, mut asked) = (Vec::new(), Vec::new());
        let here = self.added();
        for added in self.places.at_every_game(&self.place) {
            let own = &added.contribution;
            let part = |group: Option<&Group>, line| Part {
                addon: added.addon.clone(),
                name: added.addon_name.clone(),
                group: group.cloned(),
                line,
            };
            let nothing = part(own.group.as_ref(), None);
            let clips = self.clips_of(own).filter(|_| here.iter().any(|at| Rc::ptr_eq(at, &added)));
            let Some(clips) = clips else {
                parts.push(nothing);
                continue;
            };
            if own.does != Does::Asks || self.why(own, clips).is_some() {
                parts.push(part(own.group.as_ref(), Some(self.runs(&added, clips))));
                continue;
            }
            let whose = whose_on(&added, clips);
            let answer = self.places.answer_of(&whose);
            asked.push(Asked { whose: whose.clone(), group: own.group.clone() });
            let Some((content, answer)) = answer else {
                let waits = Some(Waits::View(whose));
                let line = self.line(own, clips);
                let line = Line { rests: Rests::Silent, waits, ..line };
                parts.push(part(own.group.as_ref(), Some(line)));
                continue;
            };
            let count = parts.len();
            for (group, entry) in menu::grouped(entries(&content), own.group.as_ref()) {
                let line = menu::line(entry, &picks(&whose, answer));
                parts.extend((!line.is_separator()).then(|| part(group, Some(line))));
            }
            if parts.len() == count {
                parts.push(nothing);
            }
        }
        (parts, asked)
    }

    /// Why the entry `own` rests on these clips, as far as the app knows it without asking.
    fn why(&self, own: &Contribution, clips: &[ClipId]) -> Option<Text> {
        let common = if clips.len() == self.clips.len() {
            Cow::Borrowed(&*self.common)
        } else {
            Cow::Owned(Common::of(self.model, clips))
        };
        if own.needs_video && !common.is_here {
            return Some(if clips.len() > 1 { NOT_ALL_HERE } else { NOT_HERE });
        }
        let kind = match own.needs_track? {
            Track::Game => AudioTrackKind::Game,
            Track::Others => AudioTrackKind::System,
            Track::Microphone => AudioTrackKind::Microphone,
            Track::Newer => return Some(NO_TRACK),
        };
        (!common.tracks.contains(&kind)).then_some(NO_TRACK)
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

fn entries(content: &Content) -> &[MenuEntry] {
    if let Content::Menu(entries) = content { entries } else { &[] }
}

/// What a pick of an action in `answer` asks for.
fn picks(whose: &Whose, answer: ui_view::places::Answer) -> impl Fn(u32) -> Ask {
    let whose = whose.clone();
    move |action| Ask::Added(Choice { whose: whose.clone(), entry: Some((answer, action)) })
}

/// The view or the action of `added` about `clips`.
fn whose_on(added: &Added, clips: &[ClipId]) -> Whose {
    added.whose(about(clips))
}

/// What an add-on has for a group of a menu, or that it has nothing there now.
#[derive(Clone, Debug)]
pub(in crate::ui) struct Part {
    pub addon: String,
    pub name: String,
    pub group: Option<Group>,
    pub line: Option<Line<Ask>>,
}

impl Part {
    /// `addon` is there, and has something elsewhere in the menu.
    const fn nothing(addon: String) -> Self {
        Self { addon, name: String::new(), group: None, line: None }
    }
}

/// A view entries of a menu are from, and the group its contribution is in.
#[derive(Clone, Debug)]
struct Asked {
    whose: Whose,
    group: Option<Group>,
}

/// What stands in a menu since it opened, of whoever.
#[derive(Clone, Debug)]
pub(in crate::ui) struct Stood {
    merged: Merged<Line<Ask>>,
    /// What is in no group: the other entries of the storages for a clip, a heading's own.
    pub own: Vec<Line<Ask>>,
    /// They are asked for while it is open, so that a pick in one still finds what it means.
    asked: Vec<Asked>,
    waiting: Vec<Waits>,
    /// It was one line that only opened others, so those stand in it.
    is_opened: bool,
}

/// The rows that came for a line, by where that stands.
type Came<'a> = Box<dyn Fn(&mut Here<'_>) -> Vec<Row<Line<Ask>>> + 'a>;

impl Stood {
    /// What the add-ons have for `target`, with the `others` that come from elsewhere and their `own`
    /// lines, each with its add-on.
    pub fn of(
        target: Option<&Target<'_>>,
        others: Vec<Part>,
        own: Vec<(String, Line<Ask>)>,
    ) -> Self {
        let (mut parts, asked) = target.map(Target::parts).unwrap_or_default();
        parts.extend(others);
        // They have their part of the menu too.
        let nothing = |(addon, _): &(String, _)| Part::nothing(addon.clone());
        parts.extend(own.iter().map(nothing));
        let mut merged = menu::merged(parts.iter().map(|part| Own {
            addon: &part.addon,
            addon_name: &part.name,
            // `Places` has an add-on's entries in their order.
            order: 0,
            group: part.group.as_ref(),
            can_stand_alone: part.line.as_ref().is_some_and(|line| !line.alone.is_empty()),
            size: part.line.as_ref().map(Line::size).unwrap_or_default(),
            levels: part.line.as_ref().map_or(0, Line::levels),
            what: part.line.clone(),
        }));
        let own = own.into_iter().flat_map(|(addon, line)| {
            menu::stand(menu::came(&addon, [(None, line)], &mut merged.at_the_root()))
        });
        let own: Vec<_> = own.collect();
        let lines = parts.iter().filter_map(|part| part.line.as_ref()).chain(&own);
        let waiting = lines.filter_map(|line| line.waits.clone()).collect();
        Self { merged, own, asked, waiting, is_opened: false }
    }

    /// The menu has a line of its own that opens what is in `known`.
    pub fn has_word(&mut self, known: Known) {
        self.merged.has_word(known);
    }

    /// Takes the answers that came since the menu of `held` opened: `stored` says those of a
    /// storage, with its add-on.
    pub fn renew(
        held: &mut Held<Self>,
        (ui, places): (&Ui, Option<&Places>),
        stored: impl Fn(&Waits) -> Option<(String, Vec<Line<Ask>>)>,
    ) {
        let was = Arc::clone(&held.what);
        let mut came: Vec<(Waits, Came<'_>)> = Vec::new();
        for Asked { whose, group } in &was.asked {
            let answer = places.and_then(|own| own.answer_of(whose));
            let waits = Waits::View(whose.clone());
            if let Some((content, answer)) = answer.filter(|_| was.waiting.contains(&waits)) {
                let rows = move |here: &mut Here<'_>| {
                    let (own, to) = ((&*whose.addon, group.as_ref()), picks(whose, answer));
                    menu::answer(entries(&content), own, here, &to)
                };
                came.push((waits, Box::new(rows)));
            }
        }
        for waits in &was.waiting {
            let rows = stored(waits).map(|(addon, lines)| -> Came<'_> {
                Box::new(move |here| {
                    let all = lines.iter().map(|line| (None, line.clone()));
                    menu::came(&addon, all, here)
                })
            });
            came.extend(rows.map(|rows| (waits.clone(), rows)));
        }
        if came.is_empty() {
            return;
        }
        let answers = |line: &mut Line<Ask>, here: &mut Here<'_>| {
            let answer = came.iter().find(|(of, _)| Some(of) == line.waits.as_ref());
            if let Some((_, rows)) = answer {
                line.answered(rows(here));
            }
        };
        held.change(ui, |own| {
            own.waiting.retain(|waits| !came.iter().any(|(of, _)| of == waits));
            own.merged.each_mut(&mut |line, here| answers(line, here));
            for line in &mut own.own {
                answers(line, &mut own.merged.at_the_root());
            }
        });
    }

    /// The lines of `known`, which has a place of its own in this menu.
    pub fn take(&mut self, known: Known) -> Vec<Line<Ask>> {
        plain(menu::stand(self.merged.take(known)))
    }

    /// All others.
    pub fn rest(self) -> Vec<Line<Ask>> {
        plain(menu::stand(self.merged.rest()))
    }
}

/// `lines` without icons (`crate::ui::menu`).
fn plain(lines: Vec<Line<Ask>>) -> Vec<Line<Ask>> {
    let line = |line: Line<Ask>| Line { icon: None, beside: plain(line.beside), ..line };
    lines.into_iter().map(line).collect()
}

pub(in crate::ui) fn about(clips: &[ClipId]) -> About {
    About::Clips(clips.iter().map(|clip| ContractClip(clip.as_u128())).collect())
}

/// Asks the add-ons that decide per clip, before the menu of `target` opens (module doc).
pub(in crate::ui) fn ask(target: &Target<'_>) {
    for added in target.added() {
        let own = &added.contribution;
        if let Some(clips) = target.clips_of(own).filter(|_| own.does == Does::Asks) {
            target.places.show(&added, about(clips));
        }
    }
}

/// The clips something in a menu is about.
pub(in crate::ui) fn clips_in(about: &About) -> Vec<ClipId> {
    let About::Clips(clips) = about else { return Vec::new() };
    clips.iter().map(|clip| ClipId::from_u128(clip.0)).collect()
}

/// Does what the user picked at `owner`, which gets the focus back when what opens there closes. What
/// a line of its kind rests for can have come since it was drawn: then nothing is done either.
pub(in crate::ui) fn choose(
    (places, model): (&Places, &Model),
    choice: &Choice,
    (at, from): (Rect, Option<Id>),
) {
    let whose = &choice.whose;
    let clips = clips_in(&whose.about);
    let rests = |own: Rc<Added>| {
        let target = Target::of((places, own.contribution.place.clone()), model, &clips, None);
        target.rests(&own.contribution, &clips) != Rests::No
    };
    if !clips.is_empty() && places.named(whose).is_some_and(rests) {
        places.says_gone(&whose.addon);
    } else {
        places.choose(choice);
    }
    places.picked_at(at, from);
}

/// Where the tile of `clip` stands, for what opens at it, and its id, which gets the focus back.
pub(in crate::ui) fn tile_of(ctx: &egui::Context, clip: ClipId) -> (Rect, Option<Id>) {
    let tile = crate::ui::tile::tile_id(clip);
    (ctx.read_response(tile).map_or(Rect::NOTHING, |response| response.rect), Some(tile))
}

/// The keys of the add-ons' entries (module doc) that are `asked` now.
pub(in crate::ui) fn keys(ui: &Ui, page: &mut Page<'_>, asked: KeyTurn) {
    let Some(places) = page.places else { return };
    let ctx = ui.ctx();
    let is_busy = page.is_covered || page.state.confirming.is_some() || page.state.grid.has_menu;
    let is_pressed = |event: &Event| matches!(event, Event::Key { pressed: true, .. });
    let has_key = ctx.input(|input| input.events.iter().any(is_pressed));
    if !has_key || !ui.is_enabled() || ui_theme::keys::is_typing(ctx) || is_busy {
        return;
    }
    let focused = page.state.grid.focused(ctx);
    let clips = match focused {
        Some(clip) => crate::ui::card::answer::chosen_with(page, clip),
        None => crate::ui::card::answer::picked(page).clips.clone(),
    };
    if clips.is_empty() {
        return;
    }
    let target = Target::of((places, Place::ClipMenu), page.model, &clips, focused);
    for added in target.added() {
        let own = &added.contribution;
        // Without a clip under the keyboard only what has a button in the bar takes the selection.
        let is_in_reach = focused.is_some() || own.on_selection.is_some();
        let key = own.key.as_deref().filter(|_| own.does == Does::Runs && is_in_reach);
        let Some(key) = key.and_then(ui_view::shortcut) else { continue };
        if KeyTurn::of(key) == asked
            && target.can(own)
            && ctx.input_mut(|input| ui_theme::keys::consume_shortcut(input, key))
        {
            let owner = match focused {
                Some(clip) => tile_of(ctx, clip),
                None => (Rect::from_center_size(ctx.content_rect().center(), Vec2::ZERO), None),
            };
            let choice = Choice { whose: whose_on(&added, &clips), entry: None };
            choose((places, page.model), &choice, owner);
            return;
        }
    }
}

/// The menu of a group's or a day's heading `owner` while it is open: the group's own entries, then
/// those the add-ons have for any (`target`), by what they belong to as in a clip's menu.
pub(in crate::ui) fn heading(
    ui: &Ui,
    owner: &Response,
    group: Option<&Said>,
    target: &Target<'_>,
) -> bool {
    let places = target.places;
    let make = || {
        let own = group.map(|group| own_entries(places, group)).unwrap_or_default().into_iter();
        let whose = |line| (group.map_or_else(String::new, |own| own.added.addon.clone()), line);
        let own = own.map(whose).collect();
        let mut stood = Stood::of(Some(target), Vec::new(), own);
        stood.asked.extend(group.map(|group| Asked { whose: whose_of(group), group: None }));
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
        choose((places, target.model), &choice, (owner.rect, Some(owner.id)));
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
    let pick = |action| Ask::Added(Choice { whose: whose.clone(), entry: entry(action) });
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
