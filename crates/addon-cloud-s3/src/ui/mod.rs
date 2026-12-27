//! The S3 add-on's views: egui code on the app's theme and widgets, run by the kit's view runner in
//! this program and drawn by the app through the shared section, so the page looks and behaves like
//! the app's own settings.
//!
//! One view, the settings page (`page`), on the app's settings look: a title, then groups of
//! one card each, sparse and function-first (rule `ui`):
//! - **Uploads** (the kit's card, `bsp_addon_kit::view::uploads`): the switch that pauses them, what
//!   they do or why they wait, how many go up, wait and are up, how far it all is, what failed.
//! - **Where clips go** (`target`): the provider (`preset`), the endpoint (which names the
//!   region, so only `MinIO` and other stores ask for one), bucket and folder, the keys, and
//!   "Save and test" with the test's outcome under it, the key's delete rights included. Once it
//!   passed, "Add to library" brings the clips of the bucket back that the library is missing.
//! - **What uploads** and **After upload** (`rules`): the age and the kinds; keep or remove
//!   the local video, with what Remove does said before it is set.
//! - **Network** and **Upload hours** (the kit's cards, `bsp_addon_kit::view::network`): open like every group; the speed limit
//!   (off unless the user sets one), the line's upload speed busy is a share of, the speed test
//!   with "Test speed" and its life while it runs, the metered connection, and the
//!   hours.
//!
//! **Data, not calls.** The page reads [`Model`], which the control thread keeps current in
//! `crate::front::Facts`, and says what the user asked for as an [`Ask`] in the control
//! thread's mailbox. It never touches a file, the Credential Manager or the network itself.
//!
//! **The key.** The secret key is typed into a masked field (`ui_widgets` `secret_field`),
//! lives in the page's form only until the user saves, goes to the control thread inside
//! `bsp_cloud::secret::S3Keys` (which clears itself on drop) and from there to Windows'
//! Credential Manager. It is never logged, written to a file or shown again: the page says only
//! whether keys are stored.

mod page;
mod preset;
mod rules;
mod target;
mod words;

#[cfg(test)]
#[path = "../../../bsp-addon-kit/tests/overviews/mod.rs"]
mod overviews;
#[cfg(test)]
mod speed_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod uploads_tests;

pub(crate) use page::page;

use bsp_addon_kit::uploads::measure::{PlaceWords, Speed};
use bsp_addon_kit::uploads::overview::Overview;
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{CloudSettings, CloudTarget};
use bsp_i18n::{Kept, t, text};

/// The bucket in the words of the Network card.
pub(crate) const PLACE: PlaceWords = PlaceWords {
    to: text!("speed.to"),
    from: text!("speed.from"),
    at: text!("speed.at"),
    tested: |free| t!("speed.line", free),
    typed: |free| t!("speed.typed", free),
};

/// What the last save or connection test came to, for the line under "Save and test".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Test {
    /// Saved; the test starts in the next round.
    Waiting,
    /// The test runs now.
    Testing,
    Passed {
        can_delete: bool,
    },
    /// The test, the save or the key store failed; why, in the user's words.
    Failed(Kept),
}

/// How the clips from the bucket come into the library (`crate::restore`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Restore {
    /// The bucket is listed.
    Reading,
    /// So many of the missing clips were read.
    Clips { done: usize, total: usize },
    /// So many were added, and why not all.
    Ended { added: usize, why: Option<Kept> },
}

/// What the settings page shows (module doc).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Model {
    pub(crate) cloud: CloudSettings,
    /// The first target's keys are in the Credential Manager.
    pub(crate) keys_stored: bool,
    pub(crate) overview: Overview,
    pub(crate) paused: bool,
    /// The last save's or test's outcome, while the program runs.
    pub(crate) test: Option<Test>,
    /// The last "Add to library", while the program runs.
    pub(crate) restore: Option<Restore>,
    /// The speed test's life.
    pub(crate) speed: Speed,
    /// Rises whenever the settings changed under the page, so its form reads them again.
    pub(crate) revision: u64,
}

impl Model {
    /// The configured target, the first one.
    pub(crate) fn target(&self) -> Option<&CloudTarget> {
        self.cloud.targets.first()
    }
}

/// What the user asked for on the page (module doc).
pub(crate) enum Ask {
    /// The page opened: its figures are wanted now.
    Opened,
    /// Save `target` as the add-on's target, with new keys when the user typed them, and test
    /// the connection.
    Save { target: Box<CloudTarget>, keys: Option<S3Keys> },
    /// Test the saved target again.
    Test,
    /// Take the rules of `cloud`: the age, the kinds, the network limits (without the
    /// measurement, which is the control thread's) and what happens after an upload.
    Rules(Box<CloudSettings>),
    /// Measure the line before the next clip.
    Measure,
    /// Uploads stop (`true`) or go on.
    Pause(bool),
    /// Try again now what failed.
    TryAgain,
    /// Bring the clips of the bucket that the library is missing into it.
    AddClips,
}

impl std::fmt::Debug for Ask {
    /// Names the ask only: a key never reaches a log line.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Opened => "Opened",
            Self::Save { .. } => "Save",
            Self::Test => "Test",
            Self::Rules(_) => "Rules",
            Self::Measure => "Measure",
            Self::Pause(_) => "Pause",
            Self::TryAgain => "TryAgain",
            Self::AddClips => "AddClips",
        })
    }
}
