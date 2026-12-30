//! What belongs together, whichever add-on it is from: `.group(group::UPLOADS)`.
//!
//! A group has a name, and everybody who says the same one is in it. The place says how it looks: a
//! submenu in a menu, one entry with tabs in the navigation and in the settings, one button with a
//! menu above the wall. Nobody hosts it: it comes with its first entry and goes with its last.
//!
//! ```ignore
//! use backspin::group::{self, Group};
//!
//! app.clip_menu(t!("nas"), Self::upload)       // under "Uploads", beside every other storage: "NAS"
//!     .group(group::UPLOADS)
//!     .alone(t!("nas.upload"));                // while no other add-on is in it: "Upload to the NAS"
//!
//! let backups = group::UPLOADS.sub("backups", t!("backups"));   // below another one
//! let export = Group::own("export", t!("export"));              // this add-on's alone
//! let friends = Group::named("friends", t!("friends"));         // everybody's who says "friends"
//!
//! // Entries that are made anew for each clip say it too.
//! vec![backups.of([entry(t!("daily"), Self::daily), entry(t!("weekly"), Self::weekly)])]
//! ```
//!
//! - **Backspin knows some itself** and has their words in every language, their icon and their spot.
//!   Four are a **spot** of a clip's menu: [`SHARE`] right under Play, [`ORGANISE`] after Rename,
//!   [`MAKE`] after Re-encode, [`ABOUT`] above Delete. Their entries stand in the menu itself and
//!   fold into one line only when several add-ons have some. The others are a submenu:
//!   [`UPLOADS`], [`EXPORT`] and [`MATCHES`].
//! - **The key is what counts, never the words.** Two groups that read the same and are not get the
//!   name of their add-on behind it. The words of a group are those of the add-on whose key it is,
//!   else of the first one in the user's order.
//! - Entries stand in the user's order of add-ons, then by `.order(..)`, then as you add them.
//! - A group is at most four deep.

use backspin_contract::group as contract;
use backspin_contract::group::{Known, Step};
use backspin_contract::message::Level;
use backspin_contract::view::Icon;

use crate::run;
use crate::view::Entry;

/// What gives a clip to somebody or to another device.
pub const SHARE: Group = Group::backspins(Known::Share);
/// What sorts a clip: into a collection, under a tag. A part of a clip's details can be in it too,
/// and then stands between the name and the facts.
pub const ORGANISE: Group = Group::backspins(Known::Organise);
/// What makes something new from a clip: a video of the best moments, a copy with clean sound.
pub const MAKE: Group = Group::backspins(Known::Make);
/// What a clip belongs to: its match, its run.
pub const ABOUT: Group = Group::backspins(Known::About);
/// Where a copy of a clip can go. Every storage is in it by itself.
pub const UPLOADS: Group = Group::backspins(Known::Uploads);
/// Where an export can go: below Backspin's own presets under Export, in a clip's menu and in the
/// player. It gets the clip there too, not the part the user kept.
pub const EXPORT: Group = Group::backspins(Known::Export);
/// The matches of a game, for its page in the navigation.
pub const MATCHES: Group = Group::backspins(Known::Matches);

/// A name for what belongs together (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    known: Option<Known>,
    /// The steps below it, or from the root.
    brought: Vec<Step>,
}

impl Group {
    const fn backspins(known: Known) -> Self {
        Self { known: Some(known), brought: Vec::new() }
    }

    /// One of this add-on alone: no other means it by the same key. `key` stays when you change the
    /// word: small letters, digits and `-`.
    #[must_use]
    pub fn own(key: &str, word: impl Into<String>) -> Self {
        let step = Step { is_own: true, ..step(key, word) };
        Self { known: None, brought: vec![step] }
    }

    /// One of everybody who says the same key. `nas/export` is the group `export` that the add-on
    /// `nas` made with [`Group::own`].
    #[must_use]
    pub fn named(key: &str, word: impl Into<String>) -> Self {
        Self { known: None, brought: vec![step(key, word)] }
    }

    /// One below it, of everybody who says the same: `group::UPLOADS.sub("backups", "Backups")`.
    #[must_use]
    pub fn sub(mut self, key: &str, word: impl Into<String>) -> Self {
        self.brought.push(step(key, word));
        self
    }

    /// Its icon, where a place shows one. Those Backspin knows have theirs.
    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        if let Some(last) = self.brought.last_mut() {
            last.icon = Some(icon);
        }
        self
    }

    /// Entries that stand in it, for a menu that is made anew each time (module doc).
    #[must_use]
    pub fn of(self, entries: impl IntoIterator<Item = Entry>) -> Entry {
        Entry::in_group(self, entries)
    }

    /// Its name in an answer; its author hears of one that can be none, whose entries then stand
    /// without it.
    pub(crate) fn said(self) -> Option<contract::Group> {
        let own = contract::Group::from(self);
        let Some(problem) = own.problem() else { return Some(own) };
        run::say_once(Level::Error, &own.path(), &format!("is no group: {problem}"));
        None
    }
}

fn step(key: &str, word: impl Into<String>) -> Step {
    Step { key: key.to_owned(), word: word.into(), ..Step::default() }
}

impl From<Group> for contract::Group {
    fn from(own: Group) -> Self {
        let first = own.known.map(|known| step(known.key(), ""));
        Self(first.into_iter().chain(own.brought).collect())
    }
}
