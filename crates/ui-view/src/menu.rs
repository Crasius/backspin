//! A menu that holds what add-ons have, as it stood when it opened.
//!
//! **An open menu never moves and means what it says.** What stands in it is found out once, as it
//! opens ([`held`]), and stays until it closes: no line comes, goes or changes its words while the
//! pointer is on its way to one. The next opening finds out anew. One menu is held for each kind of
//! it, the last one that opened: some fifty lines.
//!
//! - **An add-on that has not answered yet** has its line from the start, resting ([`Line::waits`]).
//!   Its answer comes into that line ([`Line::answered`]): one entry in its place, several beside
//!   it. What an entry says of its group is read from where the line stands ([`answer`]): the group
//!   that is over it already is neither opened once more nor missed.
//! - **What several add-ons have is merged** ([`bsp_groups`]) as the menu opens; [`stand`] makes
//!   its rows lines.
//! - **A pick goes to what the user read** ([`Choice`]): that package of the add-on ([`Whose`]),
//!   that subject, that answer and that entry in it. Where that is gone by then nothing runs, and
//!   the user is told ([`Places::choose`](crate::Places::choose)).
//! - [`clips`]: what add-ons have in a menu about clips, wherever one opens.

pub mod clips;

use std::sync::Arc;

use backspin_contract::group::Group;
use backspin_contract::limits::budget::Share;
pub use backspin_contract::link::Whose;
use backspin_contract::view::MenuEntry;
use bsp_groups::{Here, LeftOut, Merged, Own, Row};
use bsp_i18n::t;
use egui::{Id, Response, Ui};
use ui_theme::theme::icons::Icon;
use ui_widgets::controls::menu::{self, Entry, Menu, Pick};

use crate::look;
use crate::places::Answer;

/// What a line of an add-on's does: it runs the contribution, or an entry of what that answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub whose: Whose,
    /// The answer the entry stood in, and its action there.
    pub entry: Option<(Answer, u32)>,
}

/// Whose answer a line stands for while that is on its way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Waits {
    /// What a contribution shows.
    View(Whose),
    /// Whether a storage takes the clips.
    Upload(String),
    /// What else a storage offers for them.
    Stored(String),
}

/// Whether a line rests, and why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Rests {
    #[default]
    No,
    /// Without a word: a change is being saved, or an answer is on its way.
    Silent,
    Because(String),
}

/// A line of a menu with those beside it; `P` is what a pick of it stands for. One without words is
/// a line between others.
#[derive(Clone, Debug, PartialEq)]
pub struct Line<P> {
    pub label: String,
    /// What it says where no word of a group stands over it; empty when that is its label.
    pub alone: String,
    pub icon: Option<Icon>,
    pub key: String,
    /// The two quiet words at its end.
    pub columns: [String; 2],
    pub digit: Option<u8>,
    /// The quiet words below those beside it.
    pub note: String,
    pub rests: Rests,
    /// Whether it is on, for one that has a check mark or the room for one.
    pub is_on: Option<bool>,
    pub is_danger: bool,
    pub pick: Option<P>,
    /// Those that open beside it. One with a pick of its own is picked itself or as one of them.
    pub beside: Vec<Self>,
    pub waits: Option<Waits>,
}

impl<P> Default for Line<P> {
    fn default() -> Self {
        Self {
            label: String::new(),
            alone: String::new(),
            icon: None,
            key: String::new(),
            columns: Default::default(),
            digit: None,
            note: String::new(),
            rests: Rests::No,
            is_on: None,
            is_danger: false,
            pick: None,
            beside: Vec::new(),
            waits: None,
        }
    }
}

impl<P> Line<P> {
    pub fn new(label: impl Into<String>, pick: P) -> Self {
        Self { label: label.into(), pick: Some(pick), ..Self::default() }
    }

    /// One that only opens those beside it.
    pub fn opens(label: impl Into<String>, beside: Vec<Self>) -> Self {
        Self { label: label.into(), beside, ..Self::default() }
    }

    #[must_use]
    pub fn key(self, key: &str) -> Self {
        Self { key: key.to_owned(), ..self }
    }

    #[must_use]
    pub fn because(self, why: &str) -> Self {
        Self { rests: Rests::Because(why.to_owned()), ..self }
    }

    /// Whether it only stands between others.
    pub fn is_separator(&self) -> bool {
        self.label.is_empty()
    }

    pub fn can_be_picked(&self) -> bool {
        self.pick.is_some() && self.rests == Rests::No
    }

    /// What it takes of what a menu may hold, with those beside it.
    pub fn size(&self) -> Share {
        let because = if let Rests::Because(why) = &self.rests { why.as_str() } else { "" };
        let [first, second] = &self.columns;
        let words = [&self.label, &self.alone, &self.key, first, second, &self.note];
        let bytes = words.map(String::len).iter().sum::<usize>() + because.len();
        self.beside.iter().map(Self::size).fold(Share::new(1, bytes), Share::and)
    }

    /// How many menus open in each other from it.
    pub fn levels(&self) -> usize {
        self.beside.iter().map(|own| 1 + own.levels()).max().unwrap_or_default()
    }

    /// The answer it waited for has these `rows`: a single entry stands in its place, anything else
    /// opens beside it, and with none it rests.
    pub fn answered(&mut self, rows: Vec<Row<Self>>) {
        self.waits = None;
        let is_one = matches!(&rows[..], [Row::One { .. }]);
        let mut lines = stand(rows);
        match lines.pop() {
            None => self.rests = Rests::Because(t!("menu.nothing").to_owned()),
            Some(line) if is_one => *self = line,
            Some(last) => {
                lines.push(last);
                self.rests = Rests::No;
                self.beside = lines;
            }
        }
    }

    /// The line with its picks as `to` says them.
    pub fn map<Q>(self, to: &impl Fn(P) -> Q) -> Line<Q> {
        let Self { label, alone, icon, key, columns, digit, note, rests, is_on, is_danger, .. } =
            self;
        let beside = self.beside.into_iter().map(|line| line.map(to)).collect();
        let (pick, waits) = (self.pick.map(to), self.waits);
        Line {
            label,
            alone,
            icon,
            key,
            columns,
            digit,
            note,
            rests,
            is_on,
            is_danger,
            pick,
            beside,
            waits,
        }
    }

    /// Its entry in the widget, which borrows its words.
    fn entry(&self) -> Entry<'_> {
        if self.is_separator() {
            return Entry::Separator;
        }
        let mut entry = match (self.is_on, self.icon) {
            (Some(is_on), _) => Entry::check(&self.label, is_on),
            (None, Some(icon)) => Entry::item(&self.label).with_icon(icon),
            (None, None) => Entry::item(&self.label),
        };
        if !self.key.is_empty() {
            entry = entry.shortcut(&self.key);
        }
        if let [first, second] = &self.columns
            && !(first.is_empty() && second.is_empty())
        {
            entry = entry.columns(first, second);
        }
        if let Some(digit) = self.digit {
            entry = entry.digit(digit);
        }
        if self.is_danger {
            entry = entry.danger();
        }
        let entry = match &self.rests {
            Rests::Because(why) => return entry.disabled_because(why),
            Rests::Silent => return entry.enabled(false),
            Rests::No => entry,
        };
        if self.beside.is_empty() {
            return entry;
        }
        let note = Some(self.note.as_str()).filter(|note| !note.is_empty());
        let beside = Menu { note, ..Menu::new(entries(&self.beside)) };
        if self.pick.is_some() { entry.variants(beside) } else { entry.submenu(beside) }
    }
}

fn entries<P>(lines: &[Line<P>]) -> Vec<Entry<'_>> {
    lines.iter().map(Line::entry).collect()
}

/// The lines of an add-on's own `entries`, its groups as submenus; `to` says what a pick of an
/// action stands for.
pub fn lines<P>(entries: &[MenuEntry], to: &impl Fn(u32) -> P) -> Vec<Line<P>> {
    lines_by(entries, &|entry| entry.action.map(to))
}

/// [`lines`] where `to` says what a pick of an entry stands for, and which there is none of.
pub(crate) fn lines_by<P>(
    entries: &[MenuEntry],
    to: &impl Fn(&MenuEntry) -> Option<P>,
) -> Vec<Line<P>> {
    let own = grouped(entries, None).into_iter();
    stand(merged(own.map(|(group, entry)| of_one("", group, line_by(entry, to)))).rest())
}

/// `what` in `group`, where only `addon` has something.
fn of_one<'a, P>(addon: &'a str, group: Option<&'a Group>, what: Line<P>) -> Own<'a, Line<P>> {
    Own {
        addon,
        addon_name: "",
        order: 0,
        group,
        can_stand_alone: !what.alone.is_empty(),
        size: what.size(),
        levels: what.levels(),
        what: Some(what),
    }
}

/// The `entries` that `addon` answered for a line that stands `here`, in `group`, since its menu
/// opened: for [`Line::answered`]. `to` as in [`lines`].
pub fn answer<P>(
    entries: &[MenuEntry],
    (addon, group): (&str, Option<&Group>),
    here: &mut Here<'_>,
    to: &impl Fn(u32) -> P,
) -> Vec<Row<Line<P>>> {
    let all = grouped(entries, None).into_iter().filter(|(_, entry)| !entry.label.is_empty());
    came(
        addon,
        all.map(|(own, entry)| (own.and_then(|own| own.below(group)), line(entry, to))),
        here,
    )
}

/// What came of `addon` for a line that stands `here`: each with the group it is in from there on.
pub fn came<P>(
    addon: &str,
    all: impl IntoIterator<Item = (Option<Group>, Line<P>)>,
    here: &mut Here<'_>,
) -> Vec<Row<Line<P>>> {
    let (groups, lines): (Vec<_>, Vec<_>) = all.into_iter().unzip();
    let own = groups.iter().zip(lines).map(|(group, mut line)| {
        if group.is_none() && !here.is_alone {
            line.alone.clear();
        }
        of_one(addon, group.as_ref(), line)
    });
    let own: Vec<_> = own.collect();
    let (rows, left_out) = bsp_groups::later(own, here);
    tell(&left_out);
    rows
}

/// What add-ons have for a place, merged by their groups. What cannot stand there is in the log, for
/// its author.
pub fn merged<'a, T>(all: impl IntoIterator<Item = Own<'a, T>>) -> Merged<T> {
    let merged = bsp_groups::merge(all);
    tell(&merged.left_out);
    merged
}

fn tell(left_out: &[LeftOut]) {
    for left in left_out {
        tracing::warn!(addon = left.addon, why = left.why, "an entry or its group is left out");
    }
}

/// Each of `entries` with the group it stands in: `group` where it says none itself. One without
/// words that says a group is only there for those in it.
pub fn grouped<'a>(
    entries: &'a [MenuEntry],
    group: Option<&'a Group>,
) -> Vec<(Option<&'a Group>, &'a MenuEntry)> {
    let of = |entry: &'a MenuEntry| {
        let own = entry.group.as_ref();
        if own.is_some() && entry.label.is_empty() {
            grouped(&entry.entries, own)
        } else {
            vec![(own.or(group), entry)]
        }
    };
    entries.iter().flat_map(of).collect()
}

/// The line of one entry. The ways beside one that runs itself all have room for the check mark.
pub fn line<P>(entry: &MenuEntry, to: &impl Fn(u32) -> P) -> Line<P> {
    line_by(entry, &|entry| entry.action.map(to))
}

fn line_by<P>(entry: &MenuEntry, to: &impl Fn(&MenuEntry) -> Option<P>) -> Line<P> {
    let mut beside = lines_by(&entry.entries, to);
    let pick = to(entry);
    if pick.is_some() {
        for way in beside.iter_mut().filter(|way| !way.is_separator()) {
            way.is_on.get_or_insert(false);
        }
    }
    let because = entry.disabled_because.clone();
    Line {
        label: entry.label.clone(),
        alone: entry.alone.clone(),
        icon: entry.icon.as_ref().map(look::icon),
        key: entry.key.clone(),
        columns: [String::new(), entry.detail.clone()],
        note: entry.note.clone(),
        rests: because.map_or(Rests::No, Rests::Because),
        is_on: entry.is_checked.then_some(true),
        is_danger: entry.is_danger,
        pick,
        beside,
        ..Line::default()
    }
}

/// The rows of a merged place as lines: a group opens its own, and one that stands without the word
/// of its group says its words for that.
pub fn stand<P>(rows: Vec<Row<Line<P>>>) -> Vec<Line<P>> {
    let line = |row: Row<Line<P>>| match row {
        Row::One { what, is_alone: true } if !what.alone.is_empty() => {
            Line { label: what.alone, alone: String::new(), ..what }
        }
        Row::One { what, .. } => what,
        Row::Group { word, icon, rows, .. } => {
            Line { icon: icon.as_ref().map(look::icon), ..Line::opens(word, stand(rows)) }
        }
    };
    rows.into_iter().map(line).collect()
}

/// What stands in the menu of `owner` since it opened, as `make` found it then; none while it is
/// closed.
pub fn held<M: Send + Sync + 'static>(
    ui: &Ui,
    owner: &Response,
    make: impl FnOnce() -> M,
) -> Option<Held<M>> {
    let opening = (owner.id, menu::opening(ui, owner)?);
    let own = ui.data(|data| data.get_temp::<Kept<M>>(slot()));
    if let Some((_, what)) = own.filter(|(own, _)| *own == opening) {
        return Some(Held { opening, what });
    }
    let held = Held { opening, what: Arc::new(make()) };
    held.keep(ui);
    Some(held)
}

type Kept<M> = ((Id, u64), Arc<M>);

fn slot() -> Id {
    Id::unique("the menu that is open")
}

/// What stands in an open menu ([`held`]).
pub struct Held<M> {
    opening: (Id, u64),
    pub what: Arc<M>,
}

impl<M: Clone + Send + Sync + 'static> Held<M> {
    /// Something in it came: an answer it waited for.
    pub fn change(&mut self, ui: &Ui, change: impl FnOnce(&mut M)) {
        change(Arc::make_mut(&mut self.what));
        self.keep(ui);
    }
}

impl<M: Send + Sync + 'static> Held<M> {
    fn keep(&self, ui: &Ui) {
        let own: Kept<M> = (self.opening, Arc::clone(&self.what));
        ui.data_mut(|data| data.insert_temp(slot(), own));
    }
}

/// Draws `blocks` as the menu of `owner` while it is open, a line between two of them; what was
/// picked.
pub fn show<P: Clone>(ui: &Ui, owner: &Response, blocks: &[Vec<Line<P>>]) -> Option<P> {
    show_with(ui, owner, blocks, |menu| menu)
}

/// [`show`] with what `dress` gives the menu besides its lines: a head, a note.
pub fn show_with<'l, P: Clone>(
    ui: &Ui,
    owner: &Response,
    blocks: &'l [Vec<Line<P>>],
    dress: impl FnOnce(Menu<'l>) -> Menu<'l>,
) -> Option<P> {
    let mut all: Vec<Option<&Line<P>>> = Vec::new();
    for block in blocks.iter().filter(|block| !block.is_empty()) {
        if !all.is_empty() {
            all.push(None);
        }
        all.extend(block.iter().map(Some));
    }
    let entries = all.iter().map(|line| line.map_or(Entry::Separator, Line::entry));
    let Pick(way) = menu::show(ui, owner, &dress(Menu::new(entries.collect::<Vec<_>>())))?;
    let (first, below) = way.split_first()?;
    let line = all.get(*first).copied().flatten()?;
    let picked = below.iter().try_fold(line, |line, at| line.beside.get(*at))?;
    picked.pick.clone()
}
