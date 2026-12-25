//! Where a clip is, in the words the wall uses (`bsp_model::clip::ClipPlace`): the filter's three
//! values ([`Where`]) and the short name a card's mark gives a copy's place.
//!
//! The filter's values say "the cloud" for any add-on's target: today every add-on that keeps
//! a copy keeps it online, and the card's mark and the menu name the place itself.

use bsp_i18n::t;
use bsp_model::clip::{ClipCopy, ClipPlace, PlaceKind};
use serde::{Deserialize, Serialize};

/// Where a clip is, as the filter offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    /// The video is here and no copy stands for it.
    ThisPcOnly,
    /// The video is here and a copy stands for it.
    AlsoCopied,
    /// Only the copy: the video left this PC.
    OnlyCopy,
}

impl Where {
    pub const ALL: [Self; 3] = [Self::ThisPcOnly, Self::AlsoCopied, Self::OnlyCopy];

    /// Where a clip is whose video is here (`here`) with `copies`; `None` for a clip nowhere
    /// whole.
    pub fn of(here: bool, copies: &[ClipCopy]) -> Option<Self> {
        ClipPlace::of(here, copies).map(|place| Self::from_place(&place))
    }

    pub const fn from_place(place: &ClipPlace) -> Self {
        match place {
            ClipPlace::ThisPc => Self::ThisPcOnly,
            ClipPlace::ThisPcAnd { .. } => Self::AlsoCopied,
            ClipPlace::Only { .. } => Self::OnlyCopy,
        }
    }

    /// The same place as a collection's rule names it (`bsp_model::collection::ClipFilter`).
    pub const fn kind(self) -> PlaceKind {
        match self {
            Self::ThisPcOnly => PlaceKind::ThisPcOnly,
            Self::AlsoCopied => PlaceKind::AlsoCopied,
            Self::OnlyCopy => PlaceKind::OnlyCopy,
        }
    }

    pub const fn of_kind(kind: PlaceKind) -> Self {
        match kind {
            PlaceKind::ThisPcOnly => Self::ThisPcOnly,
            PlaceKind::AlsoCopied => Self::AlsoCopied,
            PlaceKind::OnlyCopy => Self::OnlyCopy,
        }
    }

    /// The value's words in the filter and on its chip.
    pub fn label(self) -> &'static str {
        match self {
            Self::ThisPcOnly => t!("place.this_pc"),
            Self::AlsoCopied => t!("place.also_copied"),
            Self::OnlyCopy => t!("place.only_copy"),
        }
    }

    /// The same words inside a sentence: a collection's rule line.
    pub fn inside(self) -> &'static str {
        match self {
            Self::ThisPcOnly => t!("place.inside.this_pc"),
            Self::AlsoCopied => t!("place.inside.also_copied"),
            Self::OnlyCopy => t!("place.inside.only_copy"),
        }
    }
}

/// The short name of a copy's place for a card's mark: its label up to the first " · "
/// ("Backblaze B2 · backspin" is "Backblaze B2").
pub fn short(label: &str) -> &str {
    label.split(" \u{b7} ").next().unwrap_or(label).trim()
}

/// The words of a card's mark for `place`: none for a clip only on this PC (the wall stays
/// quiet about the usual case).
pub fn mark(place: &ClipPlace) -> Option<String> {
    match place {
        ClipPlace::ThisPc => None,
        ClipPlace::ThisPcAnd { label } => Some(t!("place.also_on", place = short(label))),
        ClipPlace::Only { label } => Some(t!("place.only_on", place = short(label))),
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::ClipPlace;

    use super::mark;

    #[test]
    fn a_clip_only_on_this_pc_has_no_mark() {
        assert_eq!(mark(&ClipPlace::ThisPc), None, "the usual case stays quiet");
    }
}
