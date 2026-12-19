//! A clip's markers: the events inside it, each with the id of its kind (`Sidecar::markers`).
//! What the kind is (its words, its mark, what it counts as) the clip's own `kinds` say
//! ([`super::kinds`]), so a marker is plain data that any reader can keep.
//!
//! - **One moment, one marker**: a headshot is one `headshot` marker and never a `kill` beside it;
//!   a one-tap is one `one_tap` marker. A marker is made of one event ([`ClipMarker::of_event`]),
//!   and no event has a streak's kind, so a kill is the one marker at its time. Only files from
//!   before that hold a streak's count as a marker (`multi_kill` with its `value`), which no
//!   surface shows as a second moment (`kinds::is_moment`).
//! - **Stored shape** (sidecar version 6): `kind` (the id), `value` and `lead` where they are
//!   not zero, `at`, `source`, `confidence`. The key `kind` is the one every version wrote, so
//!   a plain kind (`{"kind":"assist", ...}`) reads the same in every version.
//! - **Reading** takes that shape and the one before it in any file (`super::legacy`).

use serde::{Deserialize, Deserializer, Serialize};

use super::legacy::{self, RawMarker};
use crate::event::{Confidence, Event, EventSource};
use crate::time::TimeSpan;

/// An event inside a clip, at its offset from the clip's first frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClipMarker {
    /// The id of its kind, as the game declares it (`EventDef::id`).
    pub kind: String,
    /// The event's value: a streak's count; 0 for a kind without one.
    #[serde(skip_serializing_if = "is_zero")]
    pub value: u32,
    /// How long the moment ran before its event: a highscore's run. Zero for a moment of its own.
    #[serde(skip_serializing_if = "is_none")]
    pub lead: TimeSpan,
    pub at: TimeSpan,
    pub source: EventSource,
    pub confidence: Confidence,
}

impl ClipMarker {
    /// The marker of `event` in a clip, at the offset `at`: the id of the event's kind with the
    /// event's own value and lead.
    pub fn of_event(event: &Event, at: TimeSpan) -> Self {
        Self {
            kind: event.kind.id().to_owned(),
            value: event.value,
            lead: event.lead,
            at,
            source: event.source,
            confidence: event.confidence,
        }
    }
}

impl<'de> Deserialize<'de> for ClipMarker {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        RawMarker::deserialize(deserializer).map(RawMarker::into_marker)
    }
}

/// Reads a sidecar's marker list in either shape (module doc, Reading).
pub(super) fn read_list<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<ClipMarker>, D::Error> {
    Vec::<RawMarker>::deserialize(deserializer).map(legacy::markers)
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if signature")]
const fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if signature")]
fn is_none(lead: &TimeSpan) -> bool {
    *lead == TimeSpan::ZERO
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::test_markers::{OBJECTIVE, at, list, marker, valued};

    /// Version 6's shape: the id under the key every version used, the value and the lead only
    /// where the marker carries one, so a plain kind is the same text in every version.
    #[test]
    fn a_marker_is_stored_by_its_id_with_a_value_and_a_lead_only_where_it_has_one() {
        let json = |marker: &ClipMarker| serde_json::to_string(marker).unwrap();
        let rest = r#""at":10000000,"source":"game_api","confidence":100}"#;
        assert_eq!(json(&marker("assist")), format!(r#"{{"kind":"assist",{rest}"#));
        assert_eq!(
            json(&valued("multi_kill", 3)),
            format!(r#"{{"kind":"multi_kill","value":3,{rest}"#)
        );
        let run = ClipMarker { lead: TimeSpan::from_secs(60), ..marker("highscore") };
        assert_eq!(json(&run), format!(r#"{{"kind":"highscore","lead":600000000,{rest}"#));
        for marker in [marker("assist"), valued("multi_kill", 3), run] {
            assert_eq!(serde_json::from_str::<ClipMarker>(&json(&marker)).unwrap(), marker);
        }
    }

    /// The shape up to version 5, whatever version the file says: the four old fields fold into
    /// the id, the value and the lead, and a run read wrong as negative reaches back over nothing.
    #[test]
    fn a_marker_of_the_old_shape_reads_as_its_id_value_and_lead() {
        let cases = [
            (r#"{"kind":"kill","headshot":false}"#, marker("kill")),
            (r#"{"kind":"kill","headshot":true}"#, marker("headshot")),
            (r#"{"kind":"one_tap"}"#, marker("one_tap")),
            (r#"{"kind":"multi_kill","count":4}"#, valued("multi_kill", 4)),
            (r#"{"kind":"clutch","against":2}"#, valued("clutch", 2)),
            (
                r#"{"kind":"highscore","run":600000000}"#,
                ClipMarker { lead: TimeSpan::from_secs(60), ..marker("highscore") },
            ),
            (r#"{"kind":"highscore","run":-5}"#, marker("highscore")),
            (r#"{"kind":"round_win"}"#, marker("round_win")),
            (r#"{"kind":"a_kind_of_tomorrow","value":7}"#, valued("a_kind_of_tomorrow", 7)),
        ];
        for (json, marker) in cases {
            assert_eq!(list(json), [marker], "{json}");
        }
    }

    /// One moment, one marker, in older files: a one-tap stood beside its headshot kill, at the
    /// same time, and reads as the one-tap alone. Only that pair folds: a headshot in version 6's
    /// shape is a kill of its own, as is an old one at another time.
    #[test]
    fn a_one_tap_and_its_headshot_kill_of_the_old_shape_read_as_one_marker() {
        let (head, tap) = (r#"{"kind":"kill","headshot":true}"#, r#"{"kind":"one_tap"}"#);
        let pair = list(&format!("{head},{tap}"));
        assert_eq!(pair, [marker("one_tap")]);
        let two = list(&format!("{tap},{head},{head},{tap},{head}"));
        let kinds: Vec<&str> = two.iter().map(|marker| marker.kind.as_str()).collect();
        assert_eq!(kinds, ["one_tap", "one_tap", "headshot"], "one headshot per one-tap");
        let new_shape = list(&format!(r#"{{"kind":"headshot"}},{tap}"#));
        assert_eq!(new_shape, [marker("headshot"), marker("one_tap")], "two kills in one payload");
        let plain = list(&format!(r#"{{"kind":"kill","headshot":false}},{tap}"#));
        assert_eq!(plain, [marker("kill"), marker("one_tap")]);
        let json = r#"[{"kind":"kill","headshot":true,"at":5,"source":"game_api","confidence":100},
            {"kind":"one_tap","at":6,"source":"game_api","confidence":100}]"#;
        let apart = read_list(&mut serde_json::Deserializer::from_str(json)).unwrap();
        assert_eq!(apart.len(), 2, "another time, another kill");
    }

    /// A marker is its event: the id of the event's kind, the event's value and lead, source
    /// and confidence, at the offset the clip gives it.
    #[test]
    fn a_marker_carries_its_events_kind_value_and_lead() {
        let time = crate::time::Timestamp::from_hns(0);
        let run = TimeSpan::from_secs(60);
        let event = Event {
            value: 3,
            confidence: Confidence::from_percent(80),
            ..Event::new(&OBJECTIVE, time, EventSource::Detector).after(run)
        };
        let made = ClipMarker::of_event(&event, TimeSpan::from_secs(4));
        let expected = ClipMarker {
            value: 3,
            lead: run,
            source: EventSource::Detector,
            confidence: Confidence::from_percent(80),
            ..at("objective", 4)
        };
        assert_eq!(made, expected);
    }
}
