//! What the add-ons that keep clips elsewhere share: the cards of their page that are the same for
//! every place, and what the user chose on them. The copying itself is the app's
//! (`backspin::storage`).
//!
//! | Module | What it is |
//! |---|---|
//! | [`uploads`] | what the clips on their way do |
//! | [`rules`] | which clips go, and what happens to the video on this PC then |
//! | [`network`] | how much of the user's line they take, and at which hours |
//! | [`speed`] | the test of that line, a row of the card above |
//! | [`rates`] | rates as a line is sold |
//!
//! An add-on keeps a [`Page`], says its words in a [`Place`], and puts the cards on its page:
//!
//! ```ignore
//! impl kit_storage::Place for MyBucket {
//!     fn page(&self) -> &Page { &self.page }
//!     fn words() -> Words { .. }
//! }
//!
//! columns(COLUMN_MIN, column(uploads::card(self, &storage_state, None)), column(rules::cards(self, true)))
//! ```

pub mod network;
pub mod rates;
pub mod rules;
pub mod speed;
pub mod uploads;

use backspin::prelude::*;
use backspin::storage::{self, Line, Rules};
use serde::{Deserialize, Serialize};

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

/// What an add-on keeps for these cards.
#[derive(Clone, Default)]
pub struct Page {
    pub chosen: Saved<Chosen>,
    form: State<Form>,
}

impl Page {
    /// The user came to the page: no question of an earlier visit stands there, and the app looks
    /// for what the page shows.
    pub fn opened(&self) {
        self.form.set(Form::default());
        storage::show();
    }

    fn change_chosen(&self, change: impl FnOnce(&mut Chosen)) {
        self.chosen.update(change);
    }
}

/// What the user clicked and the app has not taken yet, or reads before it holds.
#[derive(Clone, Debug, Default)]
struct Form {
    /// They picked "Remove" and read what it does.
    is_asking_to_remove: bool,
    /// The count of tries when they clicked "Try again".
    tries_when_clicked: Option<u32>,
    /// The count of asks when they clicked "Test speed".
    asks_when_clicked: Option<u32>,
}

/// An add-on with a page of these cards.
pub trait Place: Sized + 'static {
    fn page(&self) -> &Page;
    fn words() -> Words;
}

/// The cards in the words of a place, in the user's language. In a language with cases each stands
/// in one: in German the last three carry their preposition ("zu deinem Bucket").
#[derive(Clone, Debug, Default)]
pub struct Words {
    /// The card of the clips on their way ("Uploads"), and its switch.
    pub uploads: &'static str,
    pub switch: &'static str,
    /// The figure of the clips at the place ("In the cloud").
    pub stored: &'static str,
    /// Why nothing goes while there is no place yet; one whose page has no such card leaves it out.
    pub no_place: &'static str,
    /// The place is a folder: clips are copied there.
    pub is_copy: bool,

    /// "What uploads".
    pub what: &'static str,
    /// "Upload clips older than".
    pub age: &'static str,
    /// "After upload".
    pub after: &'static str,
    /// The line under "Keep on this PC".
    pub kept: &'static str,
    /// What "Remove from this PC" does, said before and after it is set.
    pub remove_explained: &'static str,
    /// The question over the confirmation, and its button.
    pub question: &'static str,
    pub confirm: &'static str,

    /// Under the line's speed while it is the test's, with the share of it that must be free.
    pub tested: String,
    /// Under it once the user typed it.
    pub typed: String,
    /// "121 Mbit/s to your bucket".
    pub to: &'static str,
    /// "the cleanup at the bucket".
    pub at: &'static str,
}
