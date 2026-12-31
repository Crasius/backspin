//! What the add-ons that keep clips elsewhere share: the cards of their page that are the same for
//! every place, and what the user chose on them. The copying itself is the app's
//! (`backspin::storage`).
//!
//! | Component | What it is |
//! |---|---|
//! | [`UploadsCard`] | what the clips on their way do |
//! | [`RulesCard`] | which clips go |
//! | [`AfterUploadCard`] | what happens to the video on this PC then |
//! | [`NetworkCard`] | how much of the user's line they take, and the test of that line |
//! | [`HoursCard`] | at which hours |
//!
//! An add-on keeps what the user [`Chosen`] on them, says its [`Words`], and puts the cards on its
//! page:
//!
//! ```ignore
//! struct MyBucket { chosen: Saved<Chosen> }
//!
//! fn page(&self) -> View {
//!     let left = UploadsCard::new(words());
//!     let right = column((
//!         RulesCard::new(&self.chosen, words()),
//!         AfterUploadCard::new(&self.chosen, words()),
//!     ));
//!     columns(COLUMN_MIN, left, right).on_arrive(storage::show)
//! }
//! ```

mod network;
mod rates;
mod rules;
mod speed;
mod uploads;

use backspin::storage::{Line, Rules};
use serde::{Deserialize, Serialize};

pub use network::{HoursCard, NetworkCard};
pub use rules::{AfterUploadCard, RulesCard};
pub use uploads::UploadsCard;

/// The narrowest half of such a page (our own number: a row's label beside a text field that shows
/// a region's hint whole, about 340 px).
pub const COLUMN_MIN: f32 = 520.0;

/// What the user chose for a place, whatever the place is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chosen {
    pub rules: Rules,
    pub line: Line,
}

/// The cards in the words of a place, in the user's language. In a language with cases each stands
/// in one: in German the last three carry their preposition ("zu deinem Bucket").
#[derive(Clone, Debug, Default)]
pub struct Words {
    /// The card of the clips on their way ("Uploads"), and its switch.
    pub uploads_title: &'static str,
    pub uploads_switch: &'static str,
    /// The figure of the clips at the place ("In the cloud").
    pub stored_clips: &'static str,
    /// Why nothing goes while there is no place yet; one whose page has no such card leaves it out.
    pub no_place_yet: &'static str,
    /// The place is a folder: clips are copied there.
    pub is_copy: bool,

    /// "What uploads".
    pub rules_title: &'static str,
    /// "Upload clips older than".
    pub age_label: &'static str,

    /// "After upload".
    pub after_upload_title: &'static str,
    /// The line under "Keep on this PC".
    pub keep_explained: &'static str,
    /// What "Remove from this PC" does, said before and after it is set.
    pub remove_explained: &'static str,
    /// The question over the confirmation, and its button.
    pub remove_question: &'static str,
    pub remove_confirm: &'static str,

    /// Under the line's speed while it is the test's, with the share of it that must be free.
    pub tested_speed_hint: String,
    /// Under it once the user typed it.
    pub typed_speed_hint: String,
    /// "121 Mbit/s to your bucket".
    pub to_place: &'static str,
    /// "the cleanup at the bucket".
    pub at_place: &'static str,
}
