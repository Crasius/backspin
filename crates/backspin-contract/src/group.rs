//! What belongs together, whichever add-on it is from.
//!
//! The name says what belongs together, the place says how that looks: in a menu a group is a
//! submenu, in the navigation one entry with tabs, above the wall one button with a menu. A
//! [`Group`] is a path from the root and is found by the keys on it, never by the words: add-ons
//! that say the same one stand in it together and need not know of each other. Nobody hosts it; it
//! comes with its first entry and goes with its last.
//!
//! Backspin knows some groups itself ([`Known`]): it has their words in every language, their
//! icon and their spot in each place. Any other brings its word along. When several bring one, that
//! of the add-on whose key it is counts, else that of the first in the user's order.

use serde::{Deserialize, Serialize};

use crate::is_default;
use crate::view::Icon;

/// How many steps a path has at most: a menu opens no deeper.
pub const DEPTH: usize = 4;

/// A group Backspin knows itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Known {
    /// What gives a clip to somebody or to another device. In a clip's menu right under Play.
    Share,
    /// What sorts a clip: into a collection, under a tag. After Rename; in a clip's details between
    /// its name and its facts.
    Organise,
    /// What makes something new from a clip: a video of the best moments. After Export and
    /// Re-encode.
    Make,
    /// What a clip belongs to: its match, its run. Above Delete.
    About,
    /// Where a copy of a clip can go.
    Uploads,
    /// Where an export can go, beside the presets under Export: in a clip's menu and in the player.
    Export,
    /// The matches of the games.
    Matches,
}

impl Known {
    pub const ALL: [Self; 7] = [
        Self::Share,
        Self::Organise,
        Self::Make,
        Self::About,
        Self::Uploads,
        Self::Export,
        Self::Matches,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Share => "share",
            Self::Organise => "organise",
            Self::Make => "make",
            Self::About => "about",
            Self::Uploads => "uploads",
            Self::Export => "export",
            Self::Matches => "matches",
        }
    }

    /// Its entries stand in the menu itself, and fold into one line only when several add-ons have
    /// some. Any other group is a submenu.
    pub const fn is_spot(self) -> bool {
        matches!(self, Self::Share | Self::Organise | Self::Make | Self::About)
    }
}

/// A group, as the way to it from the root.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Group(pub Vec<Step>);

/// One group on the way.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    /// Lowercase letters, digits, `-` and `.`. `nas/export` is the group `export` of the add-on
    /// `nas`, said by another one.
    pub key: String,
    /// The key is one of the add-on's own, which nobody else means by the same word.
    #[serde(skip_serializing_if = "is_default")]
    pub is_own: bool,
    /// What the user reads; empty for one Backspin knows.
    #[serde(skip_serializing_if = "is_default")]
    pub word: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
}

impl Group {
    /// The one Backspin knows that it is or lies in.
    pub fn known(&self) -> Option<Known> {
        let first = self.0.first().filter(|step| !step.is_own)?;
        Known::ALL.into_iter().find(|known| known.key() == first.key)
    }

    /// Whether it is a spot of a menu itself, and no submenu there.
    pub fn is_spot(&self) -> bool {
        self.0.len() == 1 && self.known().is_some_and(Known::is_spot)
    }

    /// Its keys, as a log names it: `uploads/backups`.
    pub fn path(&self) -> String {
        self.0.iter().map(|step| step.key.as_str()).collect::<Vec<_>>().join("/")
    }

    /// The way on to it for what stands in `outer` already: none where it is that one, and all of
    /// it where it lies elsewhere.
    pub fn below(&self, outer: Option<&Self>) -> Option<Self> {
        let steps = outer.map_or(&[][..], |outer| &outer.0);
        let is_same =
            |(own, outer): (&Step, &Step)| (&own.key, own.is_own) == (&outer.key, outer.is_own);
        let is_in = self.0.len() >= steps.len() && self.0.iter().zip(steps).all(is_same);
        let below = if is_in { self.0.get(steps.len()..)? } else { &self.0 };
        (!below.is_empty()).then(|| Self(below.to_vec()))
    }

    /// Why nothing can stand in it.
    pub fn problem(&self) -> Option<String> {
        let path = self.path();
        if self.0.is_empty() {
            return Some("a group without a name".to_owned());
        }
        if self.0.len() > DEPTH {
            return Some(format!("the group `{path}` is more than {DEPTH} deep"));
        }
        if let Some(step) = self.0.iter().find(|step| !is_key(&step.key, !step.is_own)) {
            let key = &step.key;
            return Some(format!(
                "`{key}` is no name of a group: small letters, digits, `-` and `.`"
            ));
        }
        let mut brought = self.0.iter().skip(usize::from(self.known().is_some()));
        let key = &brought.find(|step| step.word.is_empty())?.key;
        Some(format!("the group `{key}` needs a word the user reads"))
    }
}

/// Whether `key` can be one; `may_be_anothers` allows `nas/export`.
fn is_key(key: &str, may_be_anothers: bool) -> bool {
    let is_plain = |part: &str| {
        let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.');
        !part.is_empty() && part.chars().all(fits)
    };
    match key.split_once('/') {
        Some((addon, own)) => may_be_anothers && is_plain(addon) && is_plain(own),
        None => is_plain(key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(key: &str, word: &str) -> Step {
        Step { key: key.to_owned(), word: word.to_owned(), ..Step::default() }
    }

    #[test]
    fn a_group_says_why_it_can_be_none() {
        let problem = |steps: &[Step]| Group(steps.to_vec()).problem();
        assert_eq!(problem(&[step("uploads", "")]), None, "the app has its word");
        assert_eq!(problem(&[step("uploads", ""), step("backups", "Backups")]), None);
        assert_eq!(problem(&[step("nas/export", "Export")]), None, "another add-on's own");
        let own = Step { is_own: true, ..step("nas/export", "Export") };
        assert!(problem(&[own]).is_some(), "its own are in no other add-on");
        assert!(problem(&[]).is_some());
        assert!(problem(&[step("friends", "")]).unwrap().contains("needs a word"));
        assert!(
            problem(&[step("uploads", ""), step("backups", "")]).unwrap().contains("`backups`")
        );
        assert!(problem(&[step("My Friends", "Friends")]).unwrap().contains("small letters"));
        let deep = vec![step("a", "A"); DEPTH + 1];
        assert_eq!(problem(&deep).unwrap(), "the group `a/a/a/a/a` is more than 4 deep");
    }

    #[test]
    fn the_way_on_starts_where_the_groups_part() {
        let [uploads, backups, share] =
            [step("uploads", ""), step("backups", "Backups"), step("share", "")];
        let below = Group(vec![uploads.clone(), backups.clone()]);
        let own = Group(vec![uploads.clone()]);
        assert_eq!(below.below(None), Some(below.clone()));
        assert_eq!(below.below(Some(&own)), Some(Group(vec![backups])));
        assert_eq!(below.below(Some(&below)), None, "it stands there already");
        assert_eq!(own.below(Some(&below)), Some(own.clone()), "above it is elsewhere");
        assert_eq!(own.below(Some(&Group(vec![share]))), Some(own.clone()));
        let of_its_own = Group(vec![Step { is_own: true, ..uploads }]);
        assert_eq!(of_its_own.below(Some(&own)).as_ref(), Some(&of_its_own), "another one's word");
    }

    #[test]
    fn only_a_groups_first_step_is_one_of_backspins() {
        let spot = Group(vec![step("share", "")]);
        assert!(spot.is_spot());
        let below = Group(vec![step("share", ""), step("friends", "Friends")]);
        assert!(!below.is_spot() && below.known().is_some());
        let own = Group(vec![Step { is_own: true, ..step("share", "Mine") }]);
        assert_eq!((own.known(), own.is_spot()), (None, false));
        assert_eq!(Group(vec![step("x", "X"), step("share", "")]).known(), None);
    }
}
