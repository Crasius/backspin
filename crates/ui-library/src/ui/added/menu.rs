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
//! - An entry says what it belongs to ([`Topic`]), and stands there ([`of_topic`],
//!   `crate::ui::menu`). One that says nothing stands last. The entries of one add-on stand side by
//!   side, in the order it adds them; where several have some of a kind, the kind has one line that
//!   opens them.
//! - Entries that name the same submenu stand together in it, of whichever add-on they are. The menu
//!   has one level beside it; what an add-on nests deeper follows in the same one.
//! - An entry's key works on the clip with the keyboard, or the selection it is in
//!   ([`keys`](fn@keys)), wherever the menu is closed. With no clip under the keyboard it works on
//!   the selection for an entry that has a button in the selection's bar ([`on_selection`]).
//! - What an entry opens stands at the tile, the button or the heading it was picked on
//!   ([`Places::picked_at`]).
//!
//! [`Does::Asks`]: Becomes::Asks

use std::rc::Rc;

use backspin_contract::clip::ClipId as ContractClip;
use backspin_contract::link::About;
use backspin_contract::op::Track;
use backspin_contract::place::{
    Content, Contribution, Does as Becomes, Place, SelectionButton, Topic, counted,
};
use backspin_contract::view::{MenuEntry, Value};
use bsp_i18n::{Text, t, text};
use bsp_model::clip::AudioTrackKind;
use bsp_model::ids::ClipId;
use egui::{Id, Rect, Response, Ui, Vec2};
use ui_view::{Added, KeyTurn, Places};
use ui_widgets::controls::menu::{self, Entry};

use super::heading::Said;
use crate::logic::Model;
use crate::ui::Page;
use crate::ui::menu::rows::{self, Row, fold};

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
    /// A change of one of the clips is being saved.
    pub is_saving: bool,
}

impl Target<'_> {
    /// The clips `own` is about: one for a single clip that is asked is about the clip whose menu it
    /// is. None where it does not stand in the menu of these clips.
    fn clips_of(&self, own: &Contribution) -> Option<&[ClipId]> {
        match &self.at {
            _ if self.clips.len() <= 1 || !own.one_clip => Some(self.clips),
            Some(at) if own.does == Becomes::Asks => Some(std::slice::from_ref(at)),
            _ => None,
        }
    }

    /// Who fills this place for these clips.
    fn added(&self) -> Vec<Rc<Added>> {
        self.places.at(&self.place, game_of(self.model, self.clips))
    }

    /// Why the entry `own` rests on these clips, as far as the app knows it without asking.
    fn why(&self, own: &Contribution, clips: &[ClipId]) -> Option<Text> {
        if own.needs_video && !clips.iter().all(|&clip| self.model.is_here(clip)) {
            return Some(if clips.len() > 1 { NOT_ALL_HERE } else { NOT_HERE });
        }
        let kind = match own.needs_track? {
            Track::Game => AudioTrackKind::Game,
            Track::Others => AudioTrackKind::System,
            Track::Microphone => AudioTrackKind::Microphone,
            Track::Newer => return Some(NO_TRACK),
        };
        let has_track = |clip: &ClipId| {
            let entry = self.model.entry(*clip);
            entry.is_some_and(|entry| entry.sidecar.audio.iter().any(|track| track.kind == kind))
        };
        (!clips.iter().all(has_track)).then_some(NO_TRACK)
    }
}

/// The game all of `clips` are of; none where they are of several.
fn game_of<'m>(model: &'m Model, clips: &[ClipId]) -> Option<&'m str> {
    let game = |clip: &ClipId| Some(model.entry(*clip)?.sidecar.game.as_str());
    let first = clips.first().and_then(game)?;
    clips.iter().all(|clip| game(clip) == Some(first)).then_some(first)
}

/// What a line does when it is picked.
#[derive(Clone, Debug)]
pub(in crate::ui) enum Does {
    Run(Rc<Added>, About),
    Act(Rc<Added>, About, u32),
}

/// One line of a menu, and those beside it.
#[derive(Clone, Debug, Default)]
pub(in crate::ui) struct Line {
    label: String,
    /// Whose it is.
    addon: String,
    topic: Option<Topic>,
    /// What the contribution it is of calls itself.
    title: String,
    key: Option<String>,
    /// The quiet word at its end, and the line under those beside it.
    detail: String,
    note: String,
    /// It rests without a reason: its add-on has not answered yet, or the clip is being saved.
    is_resting: bool,
    why: Option<String>,
    is_checked: bool,
    is_danger: bool,
    pub does: Option<Does>,
    pub beside: Vec<Line>,
}

impl Line {
    /// The line of `own` on `count` clips; `is_saving` while a change of one is being saved.
    pub fn of(own: &Contribution, count: usize, is_saving: bool) -> Self {
        let is_many = count > 1;
        let label = match own.title_of_many.as_str() {
            words if is_many && !words.is_empty() => counted(words, count),
            _ => own.title.clone(),
        };
        let rests = own.changes_clip && is_saving;
        Self {
            label,
            topic: own.group.clone(),
            key: own.key.clone(),
            is_resting: rests && !is_many,
            why: (rests && is_many).then(|| SAVING.get().to_owned()),
            ..Self::default()
        }
    }

    /// Only a line between two groups of an add-on's entries.
    fn is_separator(&self) -> bool {
        self.label.is_empty() && self.does.is_none() && self.beside.is_empty()
    }

    /// Its entry; `is_way` for one of the ways the entry beside it runs, which all have room for
    /// the check mark.
    fn entry(&self, is_way: bool) -> Entry<'_> {
        if self.is_separator() {
            return Entry::Separator;
        }
        let entry = if self.is_checked || is_way {
            Entry::check(&self.label, self.is_checked)
        } else {
            Entry::item(&self.label)
        };
        let entry = match &self.key {
            Some(key) => entry.shortcut(key),
            None => entry,
        };
        let entry = if self.detail.is_empty() { entry } else { entry.columns("", &self.detail) };
        let entry = if self.is_danger { entry.danger() } else { entry };
        match &self.why {
            Some(why) => entry.disabled_because(why),
            None => entry.enabled(!self.is_resting),
        }
    }

    /// The line at `index` as a row of the menu, its picks as [`pick`] takes them.
    fn row(&self, index: usize) -> Row<'_, At> {
        let rests = self.why.is_some() || self.is_resting;
        let beside = if rests { &[][..] } else { &self.beside };
        let beside = beside.iter().enumerate().map(|(sub, line)| {
            let pick = (!line.is_separator()).then_some((index, Some(sub)));
            (line.entry(self.does.is_some()), pick)
        });
        let note = Some(self.note.as_str()).filter(|note| !note.is_empty());
        let own = Row::new(self.entry(false), (index, None));
        // One that only opens those beside it is no choice itself.
        let pick = own.pick.filter(|_| self.does.is_some());
        Row { beside: beside.collect(), note, pick, ..own }
    }
}

/// Where a line stands among [`lines`], or one beside it.
type At = (usize, Option<usize>);

/// `entries` of `added` about `about` as lines (module doc).
fn lines_of(added: &Rc<Added>, about: &About, entries: &[MenuEntry]) -> Vec<Line> {
    let line = |entry: &MenuEntry| Line {
        label: entry.label.clone(),
        why: entry.disabled_because.clone(),
        key: Some(entry.key.clone()).filter(|key| !key.is_empty()),
        is_checked: entry.is_checked,
        is_danger: entry.is_danger,
        detail: entry.detail.clone(),
        note: entry.note.clone(),
        does: entry.action.map(|action| Does::Act(Rc::clone(added), about.clone(), action)),
        beside: inner(added, about, &entry.entries),
        ..Line::default()
    };
    entries.iter().map(line).collect()
}

/// The entries beside one, those nested deeper after the one they are of.
fn inner(added: &Rc<Added>, about: &About, entries: &[MenuEntry]) -> Vec<Line> {
    let mut flat = Vec::new();
    for mut line in lines_of(added, about, entries) {
        let deeper = std::mem::take(&mut line.beside);
        if deeper.is_empty() || line.does.is_some() {
            flat.push(line);
        }
        flat.extend(deeper);
    }
    flat
}

/// The add-ons' lines in the menu of `target` (module doc). `is_open` says that the menu stands
/// open, so an add-on that decides per clip is asked.
pub(in crate::ui) fn lines(target: &Target<'_>, is_open: bool) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for added in target.added() {
        let own = &added.contribution;
        let Some(clips) = target.clips_of(own) else { continue };
        let about = about(clips);
        let line = Line::of(own, clips.len(), target.is_saving);
        let made = if let Some(why) = target.why(own, clips) {
            vec![Line { why: Some(why.get().to_owned()), ..line }]
        } else if own.does == Becomes::Asks {
            let content = is_open.then(|| target.places.show(&added, about.clone()));
            match content.flatten().as_deref() {
                Some(Content::Menu(entries)) => lines_of(&added, &about, entries),
                Some(_) => Vec::new(),
                None => vec![Line { is_resting: true, ..line }],
            }
        } else {
            vec![Line { does: Some(Does::Run(Rc::clone(&added), about)), ..line }]
        };
        // What a newer contract groups by stands as if it had said nothing.
        let topic = own.group.clone().filter(|topic| *topic != Topic::Newer);
        let (addon, title) = (&added.addon, &own.title);
        let of_it = |line: Line| Line {
            topic: topic.clone(),
            addon: addon.clone(),
            title: title.clone(),
            ..line
        };
        match &own.submenu {
            Some(name) if !made.is_empty() => {
                let is_it = |line: &&mut Line| {
                    line.label == *name && line.does.is_none() && line.topic == topic
                };
                if let Some(held) = lines.iter_mut().find(is_it) {
                    held.beside.extend(made);
                } else {
                    let label = name.clone();
                    lines.push(of_it(Line { label, beside: made, ..Line::default() }));
                }
            }
            _ => lines.extend(made.into_iter().map(of_it)),
        }
    }
    lines
}

fn about(clips: &[ClipId]) -> About {
    About::Clips(clips.iter().map(|clip| ContractClip(clip.as_u128())).collect())
}

/// Asks the add-ons that decide per clip, before the menu of `target` opens (module doc).
pub(in crate::ui) fn ask(target: &Target<'_>) {
    for added in target.added() {
        let own = &added.contribution;
        if let Some(clips) = target.clips_of(own).filter(|_| own.does == Becomes::Asks) {
            target.places.show(&added, about(clips));
        }
    }
}

/// The rows of those of `lines` that say `topic`, or nothing (module doc).
pub(in crate::ui) fn of_topic<'a>(lines: &'a [Line], topic: Option<&Topic>) -> Vec<Row<'a, At>> {
    let is_of = |line: &Line| line.topic.as_ref() == topic && !line.is_separator();
    let own = || lines.iter().enumerate().filter(|(_, line)| is_of(line));
    let rows = own().map(|(index, line)| line.row(index)).collect();
    let mut whose = own().map(|(_, line)| &line.addon);
    let first = whose.next();
    if whose.all(|addon| Some(addon) == first) {
        return rows;
    }
    let word = match topic {
        Some(Topic::About) => about_word(lines),
        Some(Topic::Organise) => t!("menu.organise"),
        Some(Topic::Make) => t!("menu.make"),
        Some(Topic::Share) => t!("menu.share"),
        // They have no word they share.
        _ => return rows,
    };
    fold(word, rows)
}

/// The word over what the clips belong to: the one a single add-on gives it, else the app's.
fn about_word(lines: &[Line]) -> &str {
    let mut titles = lines.iter().filter(|line| line.topic == Some(Topic::About));
    let first = titles.next().map(|line| line.title.as_str()).filter(|title| !title.is_empty());
    let is_one = |title: &&str| titles.all(|line| line.title == *title);
    first.filter(is_one).unwrap_or(t!("menu.about"))
}

/// Does what the line at `index`, or the one at `sub` beside it, is for.
///
/// `owner` is what the menu was of, and what gets the focus back when what opens there closes.
pub(in crate::ui) fn pick(target: &Target<'_>, owner: (Rect, Option<Id>), (index, sub): At) {
    let lines = lines(target, true);
    let line = lines.get(index);
    let line = line.and_then(|line| sub.map_or(Some(line), |sub| line.beside.get(sub)));
    if let Some(does) = line.and_then(|line| line.does.as_ref()) {
        run(target.places, does, owner);
    }
}

fn run(places: &Places, does: &Does, (at, from): (Rect, Option<Id>)) {
    match does {
        Does::Run(added, about) => places.run(added, about.clone()),
        Does::Act(added, about, action) => places.act(added, about, *action, Value::None),
    }
    places.picked_at(at, from);
}

/// Where the tile of `clip` stands, for what opens at it, and its id, which gets the focus back.
pub(in crate::ui) fn tile_of(ctx: &egui::Context, clip: ClipId) -> (Rect, Option<Id>) {
    let tile = crate::ui::tile::tile_id(clip);
    (ctx.read_response(tile).map_or(Rect::NOTHING, |response| response.rect), Some(tile))
}

/// The entries that have a button in the bar of the selection, which rest as in its menu.
pub(in crate::ui) struct Buttons(Vec<Rc<Added>>);

impl Buttons {
    /// Those for the clips of `target`.
    pub fn of(target: &Target<'_>) -> Self {
        let mut added = target.added();
        added.retain(|added| added.contribution.on_selection.is_some());
        Self(added)
    }

    pub fn each(&self) -> impl Iterator<Item = (usize, &SelectionButton, &Contribution)> {
        let own = self.0.iter().map(|added| &added.contribution).enumerate();
        own.filter_map(|(index, own)| Some((index, own.on_selection.as_ref()?, own)))
    }

    /// Does what the one at `index` is for, which was picked at `owner`.
    pub fn pick(&self, target: &Target<'_>, index: usize, owner: (Rect, Option<Id>)) {
        if let Some(added) = self.0.get(index) {
            run(target.places, &Does::Run(Rc::clone(added), about(target.clips)), owner);
        }
    }
}

/// The keys of the add-ons' entries (module doc) that are `asked` now.
pub(in crate::ui) fn keys(ui: &Ui, page: &Page<'_>, asked: KeyTurn) {
    let Some(places) = page.places else { return };
    let ctx = ui.ctx();
    let is_busy = page.is_covered || page.state.confirming.is_some() || page.state.grid.has_menu;
    if !ui.is_enabled() || ui_theme::keys::is_typing(ctx) || is_busy {
        return;
    }
    let focused = page.state.grid.focused(ctx);
    let clips = match focused {
        Some(clip) => crate::ui::card::answer::chosen_with(page, clip),
        None => crate::ui::card::answer::selected(page),
    };
    if clips.is_empty() {
        return;
    }
    let (place, model) = (Place::ClipMenu, page.model);
    let is_saving = clips.iter().any(|clip| model.is_pending(*clip));
    let target = Target { places, place, model, clips: &clips, at: focused, is_saving };
    let owner = match focused {
        Some(clip) => tile_of(ctx, clip),
        None => (Rect::from_center_size(ctx.content_rect().center(), Vec2::ZERO), None),
    };
    let lines = lines(&target, false);
    let bar = Buttons::of(&target);
    let is_in_reach = |line: &&Line| match &line.does {
        Some(Does::Run(added, _)) => {
            focused.is_some() || bar.0.iter().any(|own| Rc::ptr_eq(own, added))
        }
        Some(Does::Act(..)) => focused.is_some(),
        None => false,
    };
    let all = lines.iter().flat_map(|line| std::iter::once(line).chain(&line.beside));
    for line in all.filter(|line| line.why.is_none() && !line.is_resting).filter(is_in_reach) {
        let (Some(does), Some(key)) = (&line.does, line.key.as_deref().and_then(ui_view::shortcut))
        else {
            continue;
        };
        if KeyTurn::of(key) == asked
            && ctx.input_mut(|input| ui_theme::keys::consume_shortcut(input, key))
        {
            run(places, does, owner);
            return;
        }
    }
}

/// What was picked in a heading's menu.
#[derive(Clone)]
enum Picked {
    /// One of the group's own entries.
    Own(At),
    Added(At),
}

/// The menu of a group's or a day's heading `owner` while it is open: the group's own entries, then
/// those the add-ons have for any (`target`), by what they belong to as in a clip's menu.
pub(in crate::ui) fn heading(
    ui: &Ui,
    owner: &Response,
    group: Option<&Said>,
    target: &Target<'_>,
) -> bool {
    if !owner.secondary_clicked() && !menu::is_open(ui, owner) {
        return false;
    }
    let own = group
        .and_then(|group| Some(lines_of(&group.added, &group.about, &group.group()?.menu)))
        .unwrap_or_default();
    let added = lines(target, true);
    if own.is_empty() && added.is_empty() {
        return false;
    }
    let blocks = heading_blocks(&own, &added);
    // A menu of one line that only opens another one shows that one at once.
    let is_one = blocks.iter().map(Vec::len).sum::<usize>() == 1;
    let blocks = if is_one { rows::unfolded(blocks) } else { blocks };
    let at_heading = (owner.rect, Some(owner.id));
    match (rows::show(ui, owner, blocks), group) {
        (Some(Picked::Added(at)), _) => pick(target, at_heading, at),
        (Some(Picked::Own(at)), Some(group)) => {
            pick_own(target.places, group, at);
            target.places.picked_at(owner.rect, Some(owner.id));
        }
        _ => {}
    }
    true
}

/// The blocks of a heading's menu: the group's own entries with what it is about, what sorts,
/// makes and gives, and the rest.
fn heading_blocks<'a>(own: &'a [Line], added: &'a [Line]) -> [Vec<Row<'a, Picked>>; 3] {
    let of = |topic: Option<Topic>| {
        of_topic(added, topic.as_ref()).into_iter().map(|row| row.map(Picked::Added))
    };
    let own = own.iter().enumerate().filter(|(_, line)| !line.is_separator());
    let own = own.map(|(index, line)| line.row(index).map(Picked::Own));
    [
        own.chain(of(Some(Topic::About))).collect(),
        of(Some(Topic::Organise))
            .chain(of(Some(Topic::Make)))
            .chain(of(Some(Topic::Share)))
            .collect(),
        of(None).collect(),
    ]
}

/// Runs the entry at `at` of the group's own menu. What the wall shows can be older than what the
/// add-on answered last, whose actions are the ones it knows: the entry is found again there.
fn pick_own(places: &Places, group: &Said, (index, sub): (usize, Option<usize>)) {
    let find = |entries: &[MenuEntry]| -> Option<Line> {
        let line = lines_of(&group.added, &group.about, entries).into_iter().nth(index)?;
        match sub {
            Some(sub) => line.beside.into_iter().nth(sub),
            None => Some(line),
        }
    };
    let Some(own) = group.group() else { return };
    let Some(shown) = find(&own.menu) else { return };
    let Some(now) = places.show(&group.added, group.about.clone()) else { return };
    let Content::Groups(groups) = &*now else { return };
    let now = groups.iter().find(|now| now.key == own.key);
    let Some(line) = now.and_then(|now| find(&now.menu)) else { return };
    if line.label == shown.label
        && let Some(Does::Act(added, _, action)) = line.does
    {
        places.act(&added, &group.about, action, Value::None);
    }
}

/// Whether a heading over clips of `game` has a menu.
pub(in crate::ui) fn has_any(places: &Places, group: Option<&Said>, game: Option<&str>) -> bool {
    group.and_then(Said::group).is_some_and(|group| !group.menu.is_empty())
        || !places.at(&Place::GroupMenu, game).is_empty()
}
