//! The add-on's settings page: egui code on the app's theme and widgets, run by the
//! kit's view runner in this program and drawn by the app through the shared section, as the S3
//! add-on's page is (`addon_cloud_s3`'s `ui`). Sparse and function-first (rule `ui`): three
//! groups and nothing about the line.
//!
//! - **Status** (the kit's card, `bsp_addon_kit::view::uploads`): the switch that pauses the moves,
//!   what they do or why they wait, how many wait and are there, how far it is, what failed.
//! - **Where clips go** (`place`): the folder, how Windows reaches it, a user name and password
//!   when the user gives one, and "Save and test" with the test's outcome under it: whether the
//!   folder answers, takes files and lets them be deleted, and its free space.
//! - **What moves** and **After the copy**: the kit's rules' cards (`bsp_addon_kit::view::rules`),
//!   the same the S3 page draws, in this add-on's words.
//!
//! **Data, not calls.** The page reads [`Model`], which the control thread keeps current
//! (`crate::desk`), and says what the user asked for as an [`Ask`] in the control
//! thread's mailbox. It never touches a file, the Credential Manager or the share itself.
//!
//! **The password** is typed into a masked field, lives in the page's form only until the user
//! saves, goes to the control thread inside `ShareLogin` (whose password clears itself on drop)
//! and from there to Windows' Credential Manager. It is never logged, written to a file or shown
//! again: the page says only for which user one is stored.

mod page;
mod place;
mod words;

#[cfg(test)]
#[path = "../../../bsp-addon-kit/tests/overviews/mod.rs"]
mod overviews;
#[cfg(test)]
mod tests;

pub(crate) use page::page;

use bsp_addon_kit::uploads::overview::Overview;
use bsp_cloud::target::share::ShareLogin;
use bsp_i18n::Kept;
use bsp_model::units::ByteSize;

use crate::settings::{SharePlace, ShareSettings};

/// What a passing test found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// A file written there can be removed again.
    pub(crate) can_delete: bool,
    /// The bytes the user may still write there; `None` when Windows did not say.
    pub(crate) free: Option<ByteSize>,
}

/// What the last save or test came to, for the line under "Save and test".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Test {
    /// Saved; the test starts in the next round.
    Waiting,
    /// The test runs now.
    Testing,
    Passed(Found),
    /// The test, the save or the key store failed; why, in the user's words.
    Failed(Kept),
}

/// What the settings page shows (module doc).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Model {
    pub(crate) settings: ShareSettings,
    /// The user a stored login is for; `None` when none is stored.
    pub(crate) stored_user: Option<String>,
    pub(crate) overview: Overview,
    pub(crate) paused: bool,
    /// The last save's or test's outcome, while the program runs.
    pub(crate) test: Option<Test>,
    /// Rises whenever the settings changed under the page, so its form reads them again.
    pub(crate) revision: u64,
}

impl Model {
    pub(crate) fn place(&self) -> Option<&SharePlace> {
        self.settings.place.as_ref()
    }
}

/// What the user asked for on the page (module doc).
pub(crate) enum Ask {
    /// The page opened: its figures are wanted now.
    Opened,
    /// Save `place`, with a new login when the user typed one, and test it.
    Save { place: Box<SharePlace>, login: Option<ShareLogin> },
    /// Test the saved place again.
    Test,
    /// Take the rules of these settings: the age, the kinds, keep or remove.
    Rules(Box<ShareSettings>),
    /// Moves stop (`true`) or go on.
    Pause(bool),
    /// Try again now what failed.
    TryAgain,
}

impl std::fmt::Debug for Ask {
    /// Names the ask only: a password never reaches a log line.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Opened => "Opened",
            Self::Save { .. } => "Save",
            Self::Test => "Test",
            Self::Rules(_) => "Rules",
            Self::Pause(_) => "Pause",
            Self::TryAgain => "TryAgain",
        })
    }
}
