//! Points: places that take values. A region takes views, and the app draws them. A point takes
//! values of one type, and the add-on that reads it draws them its own way: marks on the timeline
//! of its match, columns of its table.
//!
//! - **Who gives** has a contribution at [`Place::Point`](crate::place::Place::Point). It is shown
//!   as any view is, with what the point is about ([`Subject::Own`](crate::place::Subject::Own)),
//!   answers with [`Content::Value`](crate::place::Content::Value), and again whenever its answer
//!   changes.
//! - **Who reads** has the host do [`Op::Point`](crate::op::Op::Point). It ends when nobody wants it
//!   any more, and until then every progress of it is the whole list as it is now, one [`Gift`] for
//!   each that gives something, in the user's order of add-ons.
//! - **Neither knows the other.** What both know is the [`Point`]: its name with its version, and
//!   the types on both sides as one number. Who was built for another version is left out, and the
//!   authors read that.

use serde::{Deserialize, Serialize};

use crate::{Blob, is_default};

/// The most bytes of one answer, and of all in one list. These five are our own bounds: a match has
/// some hundred marks of some fifty bytes.
pub const BYTES: usize = 256 << 10;
pub const ALL_BYTES: usize = 1 << 20;
/// The most elements of an answer that is a list, and of all in one list.
pub const ELEMENTS: usize = 2_000;
pub const ALL_ELEMENTS: usize = 10_000;
/// The most points an add-on reads at once; the same point about something else is another one.
pub const OPEN: usize = 64;

/// The most points that are read one for the other: who gives to one reads the next for it.
pub const CHAIN: usize = 8;

/// A point, as those who give and those who read it were built.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Point {
    /// `league-of-legends.match-marks/1`: the number behind the `/` is its version.
    pub name: String,
    /// The type it is about and the type of its values, as one number.
    #[serde(default, skip_serializing_if = "is_default")]
    pub shape: u64,
}

impl Point {
    /// Its name without the version: two of the same title were made for the same thing.
    pub fn title(&self) -> &str {
        self.name.rsplit_once('/').map_or(self.name.as_str(), |(title, _)| title)
    }

    /// What is wrong with the name.
    pub fn problem(&self) -> Option<String> {
        let is_word = |own: &str| {
            let is_letter = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            !own.is_empty() && own.chars().all(is_letter)
        };
        let parts = self.name.split_once('/');
        let is_fine = parts.is_some_and(|(title, version)| {
            title.split('.').count() >= 2
                && title.split('.').all(is_word)
                && version.parse::<u32>().is_ok_and(|own| own > 0)
        });
        (!is_fine).then(|| {
            format!(
                "the point `{}` needs the name of an add-on, a word of its own and a version: \
                 `league-of-legends.match-marks/1`",
                self.name
            )
        })
    }
}

/// What somebody gives while they read another point for it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Within {
    /// The name of the point it is given to.
    pub point: String,
    /// What it is about there.
    pub about: Blob,
}

/// What one contribution of an add-on gives to a point.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gift {
    /// The add-on, as the user knows it.
    pub addon: String,
    /// The value; `None` while it is still on its way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Blob>,
}

/// How many elements a value has: those of a list, one for anything else.
pub fn elements(value: &Blob) -> usize {
    crate::bytes::elements(&value.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode;

    #[test]
    fn a_name_has_whose_it_is_a_word_and_a_version() {
        let named = |name: &str| Point { name: name.to_owned(), shape: 0 };
        assert_eq!(named("league-of-legends.match-marks/1").problem(), None);
        assert_eq!(
            named("league-of-legends.match-marks/1").title(),
            "league-of-legends.match-marks"
        );
        for name in ["marks/1", "league.marks", "league.marks/", "league.marks/0", "League.marks/1"]
        {
            assert!(named(name).problem().is_some(), "{name}");
        }
    }

    #[test]
    fn a_list_counts_its_elements() {
        let count = |value: Vec<u8>| elements(&Blob(value));
        assert_eq!(count(encode(&vec![7_u8; 3])), 3);
        assert_eq!(count(encode(&vec!["a"; 40])), 40);
        assert_eq!(count(encode(&vec![true; 70_000])), 70_000);
        assert_eq!([count(encode("words")), count(Vec::new())], [1, 1]);
    }
}
