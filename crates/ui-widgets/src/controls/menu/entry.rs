//! What a menu shows, as data: its rows, what each says and does, and the menus beside them.

use ui_theme::theme::icons::{self, Action, Icon};

/// One row of a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry<'a> {
    Item(Item<'a>),
    /// Quiet words over the items that follow.
    Caption(&'a str),
    Separator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item<'a> {
    pub icon: Option<Icon>,
    pub label: &'a str,
    pub shortcut: Option<&'a str>,
    pub is_enabled: bool,
    /// A destructive action (Delete clip), in the error colour.
    pub is_danger: bool,
    /// An option that is on or off ([`Entry::check`]): a check mark while on, and the state for
    /// screen readers.
    pub is_checked: Option<bool>,
    /// Why a disabled item is disabled: its tooltip and its description for screen readers.
    pub why: Option<&'a str>,
    /// Two values after the label ("720p60", "20 MB"); an empty one leaves its column blank.
    pub columns: Option<[&'a str; 2]>,
    /// 1 to 9: the digit that picks the item, drawn as a key cap.
    pub digit: Option<u8>,
    /// The menu that opens beside the item; the item itself is then no choice, unless
    /// `on_pick` makes it one.
    pub sub: Option<Box<Menu<'a>>>,
    /// How the item stands, at its right end.
    pub state: Option<State<'a>>,
    pub on_pick: OnPick,
}

/// What a pick of an item does besides being reported.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OnPick {
    /// It closes the menu; one with a sub menu opens that and is no choice.
    #[default]
    Close,
    /// It closes the menu, also for an item with a sub menu ([`Entry::variants`]).
    CloseAsVariant,
    /// It leaves the menu open ([`Entry::stays_open`]).
    Stay,
}

/// How an item stands (`Entry::state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State<'a> {
    Word(&'a str),
    /// A word that warns.
    Warning(&'a str),
    /// A spinner; the words are for screen readers.
    Busy(&'a str),
}

impl<'a> State<'a> {
    pub(super) const fn words(self) -> &'a str {
        match self {
            Self::Word(words) | Self::Warning(words) | Self::Busy(words) => words,
        }
    }
}

/// A menu with its optional head line (left and right words) and note line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Menu<'a> {
    pub head: Option<[&'a str; 2]>,
    pub entries: Vec<Entry<'a>>,
    pub note: Option<&'a str>,
}

impl<'a> Menu<'a> {
    pub fn new(entries: impl Into<Vec<Entry<'a>>>) -> Self {
        Self { head: None, entries: entries.into(), note: None }
    }

    /// A head line above the entries: what is taken, on the left and the right ("Kept part,
    /// 0:28.70", "Game, Microphone").
    #[must_use]
    pub fn head(self, left: &'a str, right: &'a str) -> Self {
        Self { head: Some([left, right]), ..self }
    }

    /// A note line under the entries ("Re-encodes a copy into the Exports folder.").
    #[must_use]
    pub fn note(self, note: &'a str) -> Self {
        Self { note: Some(note), ..self }
    }

    pub(super) fn item(&self, entry: usize) -> Option<&Item<'a>> {
        match self.entries.get(entry)? {
            Entry::Item(item) => Some(item),
            Entry::Caption(_) | Entry::Separator => None,
        }
    }

    pub(super) fn sub_of(&self, entry: usize) -> Option<&Self> {
        self.item(entry)?.sub.as_deref()
    }

    /// Whether a pick of `entry` itself chooses it: one without a sub menu, or one whose sub
    /// menu holds its variants.
    pub(super) fn chooses(&self, entry: usize) -> bool {
        self.item(entry)
            .is_some_and(|item| item.sub.is_none() || item.on_pick == OnPick::CloseAsVariant)
    }
}

/// What was chosen: the place of the entry in the menu, or of the item whose sub menu holds it and
/// then its place in there, as deep as it lies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick(pub Vec<usize>);

impl Pick {
    /// The item `entry` of the menu itself, or what lies below it.
    pub fn split(&self) -> Option<(usize, &[usize])> {
        self.0.split_first().map(|(first, below)| (*first, below))
    }
}

impl<'a> Entry<'a> {
    /// An item without an icon; [`Self::with_icon`] adds one.
    pub const fn item(label: &'a str) -> Self {
        Self::Item(Item {
            icon: None,
            label,
            shortcut: None,
            is_enabled: true,
            is_danger: false,
            is_checked: None,
            why: None,
            columns: None,
            digit: None,
            sub: None,
            state: None,
            on_pick: OnPick::Close,
        })
    }

    /// An option that is on or off: a check mark in the icon's place while on.
    pub fn check(label: &'a str, is_on: bool) -> Self {
        let icon = if is_on { Some(icons::CHECK) } else { None };
        match Self::item(label) {
            Self::Item(item) => Self::Item(Item { icon, is_checked: Some(is_on), ..item }),
            other => other,
        }
    }

    /// The item of `action`: its icon, label and shortcut.
    pub fn action(action: Action) -> Self {
        let (icon, label, shortcut) = action.parts();
        match Self::item(label) {
            Self::Item(item) => Self::Item(Item { icon: Some(icon), shortcut, ..item }),
            other => other,
        }
    }

    /// The item with `icon` before its label.
    #[must_use]
    pub fn with_icon(self, icon: Icon) -> Self {
        self.map(|item| Item { icon: Some(icon), ..item })
    }

    #[must_use]
    pub fn shortcut(self, shortcut: &'a str) -> Self {
        self.map(|item| Item { shortcut: Some(shortcut), ..item })
    }

    #[must_use]
    pub fn enabled(self, is_enabled: bool) -> Self {
        self.map(|item| Item { is_enabled, ..item })
    }

    /// Disabled, and why (a tooltip; the description a screen reader reads).
    #[must_use]
    pub fn disabled_because(self, why: &'a str) -> Self {
        self.map(|item| Item { is_enabled: false, why: Some(why), ..item })
    }

    #[must_use]
    pub fn danger(self) -> Self {
        self.map(|item| Item { is_danger: true, ..item })
    }

    /// Two values after the label, in the menu's columns; `""` leaves one blank.
    #[must_use]
    pub fn columns(self, first: &'a str, second: &'a str) -> Self {
        self.map(|item| Item { columns: Some([first, second]), ..item })
    }

    /// The digit 1 to 9 that picks the item; any other number shows and picks nothing.
    #[must_use]
    pub fn digit(self, digit: u8) -> Self {
        let digit = (1..=9).contains(&digit).then_some(digit);
        self.map(|item| Item { digit, ..item })
    }

    /// The menu that opens beside the item.
    #[must_use]
    pub fn submenu(self, menu: Menu<'a>) -> Self {
        self.map(|item| Item { sub: Some(Box::new(menu)), ..item })
    }

    /// The menu beside the item holds other ways to do what the item does when it is picked
    /// itself (module doc, Sub menus).
    #[must_use]
    pub fn variants(self, menu: Menu<'a>) -> Self {
        self.map(|item| Item { sub: Some(Box::new(menu)), on_pick: OnPick::CloseAsVariant, ..item })
    }

    /// How the item stands, at its right end, in the place of a shortcut.
    #[must_use]
    pub fn state(self, state: State<'a>) -> Self {
        self.map(|item| Item { state: Some(state), ..item })
    }

    /// Picking the item leaves the menu open.
    #[must_use]
    pub fn stays_open(self) -> Self {
        self.map(|item| Item { on_pick: OnPick::Stay, ..item })
    }

    fn map(self, change: impl FnOnce(Item<'a>) -> Item<'a>) -> Self {
        match self {
            Self::Item(item) => Self::Item(change(item)),
            other => other,
        }
    }
}

/// The entry an enabled item with `digit` stands at.
pub fn digit_pick(entries: &[Entry<'_>], digit: u8) -> Option<usize> {
    entries.iter().position(
        |entry| matches!(entry, Entry::Item(item) if item.is_enabled && item.digit == Some(digit)),
    )
}

impl Menu<'_> {
    /// Whether the menu closes with `pick`.
    pub(super) fn closes(&self, pick: &Pick) -> bool {
        let Some((entry, below)) = pick.split() else { return true };
        match self.sub_of(entry) {
            Some(sub) if !below.is_empty() => sub.closes(&Pick(below.to_vec())),
            _ => self.item(entry).is_none_or(|item| item.on_pick != OnPick::Stay),
        }
    }
}
