//! Points: places of an add-on that take values from others. A [`region`](crate::region) takes
//! views, and the app draws them. A point takes values of one type, and whoever reads it draws them
//! its own way: marks on the timeline of a match, columns of a table.
//!
//! ```ignore
//! // A small crate of its own, which all sides use:
//! #[point("league-of-legends.match-marks/1")]
//! pub type MatchMarks = fn(MatchId) -> Vec<Mark>;
//!
//! // `build-tips`, which has some:
//! app.gives::<MatchMarks>(Self::marks);
//! fn marks(&self, id: MatchId) -> Vec<Mark> { .. }
//!
//! // `league-of-legends`, in the view of a match:
//! for gift in gifts::<MatchMarks>(&own.id) {
//!     let marks = gift.value().map_or(&[][..], Vec::as_slice);
//! }
//! ```
//!
//! - **Read like a [`State`](crate::State).** The view is drawn again when somebody answers, answers
//!   differently, comes or goes. An answer for another match never gets to it.
//! - **In the user's order of add-ons**, and nobody waits for anybody: who has not answered yet is
//!   there without a value.
//! - **Another version is another point.** Raise the number behind the `/` when a type changes. Who
//!   still gives to the old one is left out, and both authors read a line that says so.

use std::rc::Rc;

use backspin_contract::decode;
use backspin_contract::point::Gift as Given;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::run;

pub use backspin_macros::point;

/// A point by its name. Written by `#[point]`.
pub trait Point: 'static {
    #[doc(hidden)]
    const NAME: &'static str;
    #[doc(hidden)]
    const SHAPE: u64;
    /// What it is about: the id of a match.
    type About: Serialize + DeserializeOwned;
    /// What each add-on gives.
    type Value: Serialize + DeserializeOwned + 'static;
}

/// What the point is called in the contract.
pub(crate) fn of<P: Point>() -> backspin_contract::point::Point {
    backspin_contract::point::Point { name: P::NAME.to_owned(), shape: P::SHAPE }
}

/// What one add-on gives to a point.
#[derive(Debug)]
pub struct Gift<V> {
    addon: String,
    value: Option<Rc<V>>,
}

impl<V> Clone for Gift<V> {
    fn clone(&self) -> Self {
        Self { addon: self.addon.clone(), value: self.value.clone() }
    }
}

impl<V> Gift<V> {
    /// The add-on it is from, as the user knows it.
    pub fn addon(&self) -> &str {
        &self.addon
    }

    /// `None` while it is still on its way.
    pub fn value(&self) -> Option<&V> {
        self.value.as_deref()
    }
}

/// What add-ons give to a point about this, one [`Gift`] for each. A view reads it; a handler gets
/// what the view has.
#[track_caller]
pub fn gifts<P: Point>(about: &P::About) -> Vec<Gift<P::Value>> {
    let Some(about) = run::written(P::NAME, about) else { return Vec::new() };
    let all = run::gifts(of::<P>(), about, |given: &[Given]| {
        given.iter().filter_map(read::<P>).collect::<Vec<_>>()
    });
    all.map(|all| Vec::clone(&all)).unwrap_or_default()
}

fn read<P: Point>(given: &Given) -> Option<Gift<P::Value>> {
    let value = match &given.value {
        None => None,
        Some(value) => match decode(&value.0) {
            Ok(value) => Some(Rc::new(value)),
            Err(error) => {
                let says =
                    format!("got something else from {}, which is left out: {error}", given.addon);
                run::say_once(backspin_contract::message::Level::Error, P::NAME, &says);
                return None;
            }
        },
    };
    Some(Gift { addon: given.addon.clone(), value })
}
