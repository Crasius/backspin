use serde_json::Value;

use super::slot::{SlotLine, Tone};
use super::status::{Activity, FailedClip, InFlight, Problem, Space};
use super::*;
use crate::storage::VERSION;

fn every_to_storage() -> Vec<ToStorage> {
    let clip = a_clip;
    vec![
        ToStorage::Hello {
            version: VERSION,
            base_version: "0.1.0".to_owned(),
            language: Some("de".to_owned()),
        },
        ToStorage::SetLanguage { tag: "en".to_owned() },
        ToStorage::QueryStatus,
        ToStorage::Pause,
        ToStorage::Resume,
        ToStorage::Watch { on: true },
        ToStorage::ClipActions {
            ask: 4,
            clips: vec![clip(), "0190f3c2a1b04c5e9d7a6b5c4d3e2f11".to_owned()],
            video: Some("C:\\clips\\a.mp4".to_owned()),
        },
        ToStorage::Invoke { job: 7, action: action::DELETE_REMOTE.to_owned(), clip: Some(clip()) },
        ToStorage::Cancel { job: 7 },
        ToStorage::OpenStream { stream: 2, clip: clip(), near: true },
        ToStorage::ReadStream { stream: 2, track: 0, want: Want::Waits { offset: 7, len: 9 } },
        ToStorage::CloseStream { stream: 2 },
    ]
}

fn a_clip() -> String {
    "0190f3c2a1b04c5e9d7a6b5c4d3e2f10".to_owned()
}

/// A status with every optional field filled.
fn a_full_status() -> Status {
    Status {
        activity: Activity::Working,
        in_flight: Some(InFlight { clip: a_clip(), done: 48, total: 310 }),
        waiting: 12,
        waits_for: Some("A game is running.".to_owned()),
        failed: vec![FailedClip { clip: a_clip(), reason: "Refused.".to_owned(), retry_after: 9 }],
        last_problem: Some(Problem { at: 5, message: "The connection broke.".to_owned() }),
        space: Some(Space { used: 120, limit: 250, full: false }),
        can_delete: Some(true),
        target: Some("main".to_owned()),
    }
}

/// Every message of a storage, every optional field filled, so a walk sees every field name.
fn every_from_storage() -> Vec<FromStorage> {
    let clip = a_clip;
    let slot = ClipSlot {
        clip: clip(),
        badge: Some("Uploading".to_owned()),
        line: Some(SlotLine { text: "48 of 310 MB".to_owned(), tone: Tone::Good }),
        progress: Some(Progress { done: 48, total: 310 }),
        phase: Some(Phase::Going),
        rate: Some(3_100_000),
    };
    let action = Action {
        id: action::UPLOAD_NOW.to_owned(),
        label: "Upload now".to_owned(),
        disabled: Some("No target is set up.".to_owned()),
    };
    let track = Track {
        len: 9,
        identity: "e".to_owned(),
        folder: "f".to_owned(),
        layout: Some("l".to_owned()),
    };
    vec![
        FromStorage::Welcome { version: VERSION, id: "cloud-s3".to_owned() },
        FromStorage::Refused { reason: "Restart Backspin.".to_owned() },
        FromStorage::Status(a_full_status()),
        FromStorage::Slots(vec![slot]),
        FromStorage::Actions {
            ask: 4,
            offers: vec![ClipOffer { clip: clip(), actions: vec![action] }],
        },
        FromStorage::Started { job: 7 },
        FromStorage::Progress { job: 7, progress: Progress { done: 1, total: 2 } },
        FromStorage::Done {
            job: 7,
            outcome: Outcome::Changed,
            sentence: Some("The clip is back on this PC.".to_owned()),
        },
        FromStorage::Failed { job: 7, sentence: "The bucket did not answer.".to_owned() },
        FromStorage::Opened { stream: 2, tracks: vec![track] },
        FromStorage::Held { stream: 2, track: 0, map: vec![1, 2] },
        FromStorage::StreamFailed { stream: 2, sentence: "No copy.".to_owned(), retry: false },
        FromStorage::StreamState {
            stream: 2,
            state: StreamState::Lost { sentence: "The bucket did not answer.".to_owned() },
        },
        FromStorage::ClipChanged { clip: clip() },
        FromStorage::undecodable("unknown variant".to_owned()),
    ]
}

/// A message of another version costs that message, never the connection: it fails to decode, and
/// the unknown fields of a known one are ignored.
#[test]
fn an_unknown_message_is_an_error_and_an_unknown_field_is_ignored() {
    assert!(serde_json::from_str::<ToStorage>(r#"{"type":"teleport","body":{}}"#).is_err());
    let newer = r#"{"type":"watch","body":{"on":false,"since":4}}"#;
    assert_eq!(serde_json::from_str::<ToStorage>(newer).unwrap(), ToStorage::Watch { on: false });
}

fn field_names(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                into.push(name.to_lowercase());
                field_names(value, into);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| field_names(item, into)),
        _ => {}
    }
}

/// No key on the wire: no message of either side has a field named for a credential.
#[test]
fn no_message_has_a_field_for_a_credential() {
    let mut names = Vec::new();
    for message in every_to_storage() {
        field_names(&serde_json::to_value(message).unwrap(), &mut names);
    }
    for message in every_from_storage() {
        field_names(&serde_json::to_value(message).unwrap(), &mut names);
    }
    assert!(names.len() > 60, "the walk saw the fields: {}", names.len());
    for name in names {
        for word in ["key", "secret", "password", "token", "credential", "cookie", "signed"] {
            assert!(!name.contains(word), "field {name:?} names a credential");
        }
    }
}
