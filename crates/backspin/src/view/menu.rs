//! The entries of a menu.

use backspin_contract::view::{Icon, MenuEntry};

use super::keep;
use crate::action::{Action, Handler, parts};
use crate::group::Group;

/// An entry of a menu.
#[derive(Default)]
pub struct Entry {
    own: MenuEntry,
    handler: Option<Handler>,
    entries: Vec<Entry>,
    group: Option<Group>,
}

/// An entry of a menu: `entry("Rename", Self::rename.with(id))`, `entry("Show all", all.flip())`.
pub fn entry<T: 'static, M: 'static>(
    label: impl Into<String>,
    action: impl Action<T, (), M>,
) -> Entry {
    let (handler, does) = parts(action);
    let does = does.into_iter().collect();
    let own = MenuEntry { label: label.into(), does, ..MenuEntry::default() };
    Entry { own, handler, ..Entry::default() }
}

/// An entry that opens more of them.
pub fn submenu(label: impl Into<String>, entries: impl IntoIterator<Item = Entry>) -> Entry {
    let own = MenuEntry { label: label.into(), ..MenuEntry::default() };
    Entry { own, entries: entries.into_iter().collect(), ..Entry::default() }
}

/// A line between two groups of a menu's entries.
pub fn separator() -> Entry {
    Entry::default()
}

impl Entry {
    pub(crate) fn in_group(group: Group, entries: impl IntoIterator<Item = Self>) -> Self {
        Self { group: Some(group), entries: entries.into_iter().collect(), ..Self::default() }
    }

    /// What it belongs to, so it stands with what is alike in the menu, of other add-ons too:
    /// `.group(group::SHARE)` ([`mod@crate::group`]). [`Group::of`] says it for several.
    #[must_use]
    pub fn group(mut self, group: Group) -> Self {
        self.group = Some(group);
        self
    }

    /// Its words while no other add-on is in its group
    /// ([`More::alone`](crate::setup::More::alone)).
    #[must_use]
    pub fn alone(mut self, words: impl Into<String>) -> Self {
        self.own.alone = words.into();
        self
    }

    /// The other ways to do what the entry does by itself, beside it: the one it runs as is
    /// [`Entry::checked`]. `entry("Share link", Self::share.with(best)).variants(all)`.
    #[must_use]
    pub fn variants(mut self, entries: impl IntoIterator<Item = Entry>) -> Self {
        self.entries = entries.into_iter().collect();
        self
    }

    /// A quiet word at its end: what it comes to, `1080p60 · 12 MB`.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.own.detail = detail.into();
        self
    }

    /// A quiet line below the entries beside it.
    #[must_use]
    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.own.note = note.into();
        self
    }

    /// One of the app's icons.
    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.own.icon = Some(icon);
        self
    }

    /// With a check mark.
    #[must_use]
    pub fn checked(mut self, is_checked: bool) -> Self {
        self.own.is_checked = is_checked;
        self
    }

    /// Drawn as something that cannot be taken back.
    #[must_use]
    pub fn danger(mut self) -> Self {
        self.own.is_danger = true;
        self
    }

    /// Cannot be picked, and says why.
    #[must_use]
    pub fn disabled(mut self, because: impl Into<String>) -> Self {
        self.own.disabled_because = Some(because.into());
        self
    }

    /// Its key, `Del` or `Ctrl+Shift+N`, while what has the menu has the focus.
    #[must_use]
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.own.key = key.into();
        self
    }
}

pub(crate) fn entries(own: Vec<Entry>, handlers: &mut Vec<Handler>) -> Vec<MenuEntry> {
    let convert = |entry: Entry| MenuEntry {
        group: entry.group.and_then(Group::said),
        action: entry.handler.map(|handler| keep(handlers, handler)),
        entries: entries(entry.entries, handlers),
        ..entry.own
    };
    own.into_iter().map(convert).collect()
}
