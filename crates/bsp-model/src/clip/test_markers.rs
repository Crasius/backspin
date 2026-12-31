//! Markers for this crate's tests: by id, and read from the JSON an older file holds; and the
//! kinds of a made-up game ([`EVENTS`]), which no shipped game and no older file names, with an
//! event of one ([`happened`]).

use super::marker::{self, ClipMarker};
use crate::event::{
    ClipDefault, Confidence, Event, EventDef, EventSource, Mark, Role, ValueWords, Words,
};
use crate::time::{TimeSpan, Timestamp};
use bsp_i18n::Text;

const BLANK: EventDef = EventDef {
    id: "",
    words: Words {
        one: Text::plain(""),
        many: Text::plain(""),
        title: Text::plain(""),
        hint: None,
    },
    value: None,
    mark: Mark::Plain,
    clip: ClipDefault::new(false, 0, 0),
    role: Role::Moment,
    counts_as: None,
    weight: 30,
};
/// An objective taken.
pub(crate) static OBJECTIVE: EventDef = EventDef {
    id: "objective",
    words: Words {
        one: Text::plain("Objective"),
        many: Text::plain("Objectives"),
        title: Text::plain("objective"),
        hint: None,
    },
    ..BLANK
};
/// An objective taken by a capture: it counts as an objective.
pub(crate) static CAPTURE: EventDef = EventDef {
    id: "capture",
    words: Words {
        one: Text::plain("Capture"),
        many: Text::plain("Captures"),
        title: Text::plain("capture"),
        hint: None,
    },
    mark: Mark::Trophy,
    counts_as: Some("objective"),
    weight: 31,
    ..BLANK
};
/// A streak of objectives; three are a hat-trick.
static SPREE: EventDef = EventDef {
    id: "spree",
    words: Words {
        one: Text::plain("Spree"),
        many: Text::plain("Sprees"),
        title: Text::plain("spree"),
        hint: None,
    },
    value: Some(ValueWords {
        pattern: Text::plain("{n} in a row"),
        named: &[(3, Text::plain("Hat-trick"))],
    }),
    role: Role::Streak { of: "objective", tiers: &[] },
    ..BLANK
};
/// The made-up game's kinds.
pub(crate) static EVENTS: [&EventDef; 3] = [&OBJECTIVE, &CAPTURE, &SPREE];

/// An event of the kind `def` from a game's API, one second into its clip: what [`marker`]
/// of its id is the marker of.
pub(crate) fn happened(def: &'static EventDef) -> (Event, TimeSpan) {
    let event = Event::new(def, Timestamp::from_hns(0), EventSource::GameApi);
    (event, TimeSpan::from_secs(1))
}

/// A marker of `kind` one second in, from a game's API.
pub(crate) fn marker(kind: &str) -> ClipMarker {
    at(kind, 1)
}

/// A marker of `kind` at `secs`.
pub(crate) fn at(kind: &str, secs: i64) -> ClipMarker {
    ClipMarker {
        kind: kind.to_owned(),
        value: 0,
        lead: TimeSpan::ZERO,
        at: TimeSpan::from_secs(secs),
        source: EventSource::GameApi,
        confidence: Confidence::CERTAIN,
        label: None,
    }
}

/// A marker of `kind` that carries `value`.
pub(crate) fn valued(kind: &str, value: u32) -> ClipMarker {
    ClipMarker { value, ..marker(kind) }
}

/// The markers a sidecar reads from `entries`, the entries of its marker list without their
/// time, source and confidence (`{"kind":"kill","headshot":true},{"kind":"one_tap"}`): each
/// gets one second, the game's API and full confidence.
pub(crate) fn list(entries: &str) -> Vec<ClipMarker> {
    let rest = r#"{"at":10000000,"source":"game_api","confidence":100,"kind""#;
    let json = format!("[{}]", entries.replace(r#"{"kind""#, rest));
    let mut reader = serde_json::Deserializer::from_str(&json);
    marker::read_list(&mut reader).unwrap_or_else(|error| panic!("{json}: {error}"))
}
