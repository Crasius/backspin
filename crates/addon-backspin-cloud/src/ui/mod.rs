//! The settings page: egui code on the app's theme and widgets, run by the kit's view runner in
//! this program and drawn by the app through the shared section. One page, little text (rule `ui`):
//!
//! - **Signed out**: one row with "Get started". While the browser is open, one line and "Open
//!   again".
//! - **Signed in without a plan**: "Open account page" and the account.
//! - **Running**: the switch of the uploads with their state in words; the used space as a line
//!   and a bar, with the one thing that is wrong under it, if one is; the account. At the right the
//!   kit's rules' cards (`bsp_addon_kit::view::rules`), while the plan includes links what a
//!   link plays, and the kit's Network and Upload hours cards (`bsp_addon_kit::view::network`).
//! - **The plan ended**: until when the clips play.
//! - **Clips this library does not have** (`crate::restore`), under the space: how far they are
//!   while they come, else how many there are and "Add to library". Nothing when none is missing.
//!
//! **Data, not calls.** The page reads [`Model`], which the control thread keeps current
//! (`crate::desk`), and says what the user asked for as an [`Ask`] in the control thread's
//! mailbox. It says there too when it opened and when the pointer came back to it, which is all
//! the page knows of a user who returns from the browser.

mod page;
mod words;

#[cfg(test)]
mod network_tests;
#[cfg(test)]
mod tests;

pub(crate) use page::page;

use bsp_addon::message::Status;
use bsp_addon::message::status::InFlight;
use bsp_addon_kit::uploads::measure::{PlaceWords, Speed};
use bsp_i18n::{t, text};

use crate::settings::CloudStorageSettings;

/// Backspin Cloud in the words of the Network card.
pub(crate) const PLACE: PlaceWords = PlaceWords {
    to: text!("speed.to"),
    from: text!("speed.from"),
    at: text!("words.at"),
    tested: |_free| t!("speed.line").to_owned(),
    typed: |free| t!("speed.typed", free),
};

/// Whether the clips that are due fit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Room {
    #[default]
    Fits,
    /// Only uploads that never finished are in the way.
    Held,
    Full,
}

/// Where the user stands with Backspin Cloud.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stand {
    #[default]
    Out,
    /// The sign-in is open in the browser.
    Browser,
    /// Signed in; the account has not been read yet.
    Unread,
    NoPlan,
    Running {
        payment_failed: bool,
        used: u64,
        limit: u64,
        room: Room,
    },
    /// The plan ended.
    Ended {
        /// When the clips are deleted; `None` when none are left.
        until: Option<String>,
        /// That moment has passed.
        is_due: bool,
    },
}

/// What the page shows (module doc).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Model {
    pub(crate) stand: Stand,
    pub(crate) email: Option<String>,
    /// What the last sign-in came to, when it did not end well.
    pub(crate) note: Option<String>,
    /// Why the account could not be read just now.
    pub(crate) trouble: Option<String>,
    /// The clips that come into the library from the cloud now, so many of so many.
    pub(crate) adding: Option<(usize, usize)>,
    /// The user asked for the missing clips and they are not all here yet.
    pub(crate) is_searching: bool,
    /// So many came the last time the user asked for them.
    pub(crate) added: Option<usize>,
    /// The clips in the cloud that the library does not have.
    pub(crate) missing: usize,
    /// Why not every clip was added.
    pub(crate) not_added: Option<String>,
    /// The clips only in the cloud, while the page asks whether to sign out.
    pub(crate) leaving: Option<usize>,
    /// The plan includes links to clips.
    pub(crate) can_share: bool,
    pub(crate) settings: CloudStorageSettings,
    pub(crate) status: Status,
    /// Every clip in flight, in the order they started; the status names the first alone.
    pub(crate) flights: Vec<InFlight>,
    /// The speed test's life.
    pub(crate) speed: Speed,
    pub(crate) is_paused: bool,
}

/// What the user asked for on the page, or that they came to it (module doc).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    Opened,
    /// The pointer came back to the page.
    Back,
    /// Sign in.
    Start,
    /// Open the sign-in in the browser once more.
    OpenAgain,
    /// Open the account's page in the browser.
    AccountPage,
    /// Take the rules of these settings.
    Rules(Box<CloudStorageSettings>),
    /// Test the line's speed.
    Measure,
    /// Add every clip that is missing here to the library.
    AddClips,
    /// Uploads stop (`true`) or go on.
    Pause(bool),
    /// Sign out, after a question when clips are only in the cloud.
    SignOut,
    /// The answer to the question.
    SignOutNow,
    Stay,
}
