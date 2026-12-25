//! The kind of moment a clip holds, as the wall's filter offers it for the chosen game. A moment
//! names a kind by its id and, for a streak, one count of it; what counts as what and how a moment
//! reads come from the clips' own kinds (`bsp_model::clip::kinds`), so the filter knows no game's
//! events:
//!
//! - **A marker is a moment of its kind and of every kind that one counts as**: "Kills" finds
//!   the clips with a kill, a headshot or a one-tap.
//! - **A streak's marker goes by its count** ("3K", "Ace") and is a moment of the kind it
//!   counts too: a clip that holds only "multi-kill, 3" is found by "3K" and by "Kills", never
//!   by the streak without a count.
//! - **The words** are the kind's `many` ("Kills", "Headshots") and a count's own ("3K"); a
//!   kind no clip at hand has an entry for reads by the words older files have for it, and as
//!   its id where those have none ([`Moment::bare_label`]).
//!
//! The filter is kept in the UI state file as `{ "kind": id, "value": n? }` (`read` below).

use bsp_model::clip::ClipMarker;
use bsp_model::clip::kinds::{self, MarkerKind, OLD_KILL_STREAK};
use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};

/// One kind of moment (module doc).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Moment {
    /// The id of the kind.
    pub kind: String,
    /// A streak's count: only its markers with exactly this value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<u32>,
}

impl Moment {
    /// Any event of the kind `id`.
    pub fn any(id: &str) -> Self {
        Self { kind: id.to_owned(), value: None }
    }

    /// The moments `marker` is, by the clip's `kinds` (module doc): its own first.
    pub fn of(marker: &ClipMarker, kinds: &[MarkerKind]) -> Vec<Self> {
        let Some(kind) = kinds::find(kinds, &marker.kind) else {
            return vec![Self::any(&marker.kind)];
        };
        let count =
            kind.is_streak().then(|| Self { kind: kind.id.clone(), value: Some(marker.value) });
        let counted = kinds::counted_for(kinds, kind).map(|counted| Self::any(&counted.id));
        count.into_iter().chain(counted).collect()
    }

    /// Whether `marker` is this moment by the clip's `kinds`; what [`Self::of`] lists, without
    /// its list.
    fn is(&self, marker: &ClipMarker, kinds: &[MarkerKind]) -> bool {
        let Some(kind) = kinds::find(kinds, &marker.kind) else {
            return self.value.is_none() && self.kind == marker.kind;
        };
        match self.value {
            Some(value) => kind.is_streak() && self.kind == kind.id && marker.value == value,
            None => kinds::counted_for(kinds, kind).any(|counted| counted.id == self.kind),
        }
    }

    /// Whether any of `markers` is this moment by the clip's `kinds`.
    pub fn is_in(&self, markers: &[ClipMarker], kinds: &[MarkerKind]) -> bool {
        markers.iter().any(|marker| self.is(marker, kinds))
    }

    /// "Kills", "Headshots", "3K", "Ace": the words of a clip whose `kinds` hold the moment's
    /// kind, else `None`.
    pub fn label(&self, kinds: &[MarkerKind]) -> Option<String> {
        let kind = kinds::find(kinds, &self.kind)?;
        Some(self.value.map_or_else(|| kind.many().to_owned(), |value| kind.label(value)))
    }

    /// The moment without a clip that describes its kind (a kept filter over a wall whose
    /// clips with it are gone): by the words the files from before version 6 have for the kind
    /// ("3K" for the count an older build kept), else the id, and the count behind it.
    pub fn bare_label(&self) -> String {
        let older = kinds::of_older_files(&self.kind);
        older.and_then(|kind| self.label(std::slice::from_ref(&kind))).unwrap_or_else(|| {
            self.value.map_or_else(|| self.kind.clone(), |value| format!("{} {value}", self.kind))
        })
    }
}

/// Reads a kept moment: `{ "kind": id, "value": n? }`, and the count alone a build before the
/// clips' own kinds kept for a multi-kill (`{"kills": 3}`). Anything else is no moment and
/// never an error: the filter sits in the UI state file, and a file that does not decode loses
/// the window's placement, the zoom and the volumes with it.
pub(super) fn read<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Moment>, D::Error> {
    /// What the file holds for the moment.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Kept {
        Moment {
            kind: String,
            #[serde(default)]
            value: Option<u32>,
        },
        Kills {
            kills: u32,
        },
        Other(IgnoredAny),
    }
    Ok(match Kept::deserialize(deserializer)? {
        Kept::Moment { kind, value } => Some(Moment { kind, value }),
        Kept::Kills { kills } => {
            Some(Moment { kind: OLD_KILL_STREAK.to_owned(), value: Some(kills) })
        }
        Kept::Other(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::ClipMarker;
    use bsp_model::clip::kinds::MarkerKind;

    use super::Moment;
    use crate::logic::tests::{described, marker, valued};

    fn streak(count: u32) -> Moment {
        Moment { kind: "multi_kill".to_owned(), value: Some(count) }
    }

    /// The moments of each marker and their words, by the kinds of the clip that holds all.
    fn moments(markers: &[ClipMarker]) -> (Vec<MarkerKind>, Vec<Vec<String>>) {
        let kinds = described(markers);
        let words = |moment: Moment| moment.label(&kinds).unwrap_or_else(|| moment.bare_label());
        let per_marker = markers.iter().map(|marker| {
            let moments = Moment::of(marker, &kinds);
            for moment in &moments {
                assert!(moment.is_in(std::slice::from_ref(marker), &kinds), "{moment:?}");
            }
            moments.into_iter().map(words).collect()
        });
        let listed = per_marker.collect();
        (kinds, listed)
    }

    /// "Kills" finds what counts as a kill, "3K" a streak's value.
    #[test]
    fn a_marker_is_a_moment_of_every_kind_it_counts_as_and_a_streak_goes_by_its_count() {
        let markers = [
            marker("kill"),
            marker("headshot"),
            marker("one_tap"),
            valued("multi_kill", 3),
            valued("multi_kill", 5),
            valued("clutch", 2),
            marker("round_win"),
            marker("a_kind_of_a_newer_build"),
        ];
        let (kinds, listed) = moments(&markers);
        let expected: [&[&str]; 8] = [
            &["Kills"],
            &["Headshots", "Kills"],
            &["One-taps", "Headshots", "Kills"],
            &["3K", "Kills"],
            &["Ace", "Kills"],
            &["Clutches"],
            &["Round wins"],
            &["a_kind_of_a_newer_build"],
        ];
        assert_eq!(listed, expected);
        let held = |moment: &Moment, markers: &[ClipMarker]| moment.is_in(markers, &kinds);
        let triple = [valued("multi_kill", 3)];
        assert!(held(&streak(3), &triple) && held(&Moment::any("kill"), &triple));
        assert!(!held(&streak(4), &triple), "another count");
        assert!(!held(&Moment::any("multi_kill"), &triple), "a streak goes by its count");
        assert!(!held(&Moment::any("headshot"), &triple), "a count is no headshot");
        assert!(!held(&Moment::any("headshot"), &[marker("kill")]), "a plain kill");
        let clutch = Moment { kind: "clutch".to_owned(), value: Some(2) };
        assert!(!held(&clutch, &[valued("clutch", 2)]), "only a streak is found by a value");
        assert_eq!(streak(3).bare_label(), "3K", "the words of older files without a clip");
        assert_eq!(Moment::any("headshot").bare_label(), "Headshots");
        let spree = Moment { kind: "spree".to_owned(), value: Some(4) };
        assert_eq!(spree.bare_label(), "spree 4", "an id no file and no clip describes");
    }

    #[test]
    fn a_moment_is_kept_by_its_kind_and_value_and_an_older_or_unknown_shape_still_reads() {
        /// A kept sub-filter's moment.
        #[derive(serde::Deserialize)]
        struct Kept {
            #[serde(default, deserialize_with = "super::read")]
            moment: Option<Moment>,
        }
        let json = serde_json::to_string(&[Moment::any("headshot"), streak(3)]).unwrap();
        assert_eq!(json, r#"[{"kind":"headshot"},{"kind":"multi_kill","value":3}]"#);
        let cases = [
            (r#"{"moment":{"kind":"headshot"}}"#, Some(Moment::any("headshot"))),
            (r#"{"moment":{"kind":"multi_kill","value":3}}"#, Some(streak(3))),
            (r#"{"moment":{"kills":3}}"#, Some(streak(3))),
            (r#"{"moment":{"kind":"headshot","value":null}}"#, Some(Moment::any("headshot"))),
            (r#"{"moment":{"kind":7}}"#, None),
            (r#"{"moment":{"streak":"ace"}}"#, None),
            (r#"{"moment":"kills"}"#, None),
            (r#"{"moment":null}"#, None),
            ("{}", None),
        ];
        for (json, expected) in cases {
            let kept: Kept = serde_json::from_str(json).unwrap_or_else(|e| panic!("{json}: {e}"));
            assert_eq!(kept.moment, expected, "{json}");
        }
    }
}
