use serde_json::Value;

use super::action::{Choice, Does, Icon};
use super::slot::{SlotLine, Tone};
use super::status::{Activity, FailedClip, InFlight, Problem, Space};
use super::*;
use crate::{CONTRACT, SPOKEN};

fn every_to_addon() -> Vec<ToAddon> {
    let clip = a_clip;
    vec![
        ToAddon::Hello {
            contracts: SPOKEN.to_vec(),
            base_version: "0.1.0".to_owned(),
            language: None,
        },
        ToAddon::QueryStatus,
        ToAddon::Pause,
        ToAddon::Resume,
        ToAddon::Shutdown,
        ToAddon::Watch { on: true },
        ToAddon::ClipActions {
            ask: 4,
            clips: vec![clip(), "0190f3c2a1b04c5e9d7a6b5c4d3e2f11".to_owned()],
            copies_text: true,
            video: Some("C:\\clips\\a.mp4".to_owned()),
        },
        ToAddon::Invoke {
            job: 7,
            action: action::DELETE_REMOTE.to_owned(),
            clip: Some(clip()),
            choice: Some("also_there".to_owned()),
        },
        ToAddon::Cancel { job: 7 },
        ToAddon::OpenView {
            open: 3,
            view: "settings".to_owned(),
            clip: Some(clip()),
            section: "9f".repeat(16),
        },
        ToAddon::CloseView { open: 3 },
        ToAddon::OpenStream { stream: 2, clip: clip(), near: true },
        ToAddon::CloseStream { stream: 2 },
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
    }
}

/// An entry with everything one can hold, and one that copies a text.
fn actions() -> [Action; 2] {
    let action = Action {
        id: action::UPLOAD_NOW.to_owned(),
        label: "Upload now".to_owned(),
        icon: Some(Icon::Mask { width: 1, height: 1, alpha: vec![255] }),
        disabled: Some("No target is set up.".to_owned()),
        does: Does::Picks {
            choices: vec![Choice {
                id: "a".to_owned(),
                label: "A".to_owned(),
                destructive: true,
                suggested: true,
                detail: Some("1080p60".to_owned()),
            }],
            note: Some("n".to_owned()),
        },
    };
    let copies = Action {
        id: "copy_link".to_owned(),
        label: "Copy link".to_owned(),
        icon: None,
        disabled: None,
        does: Does::CopiesText {
            text: "https://example.invalid/v".to_owned(),
            sentence: Some("The link is copied.".to_owned()),
        },
    };
    [action, copies]
}

/// Every message of the add-on, every optional field filled, so a walk sees every field name.
fn every_from_addon() -> Vec<FromAddon> {
    let clip = a_clip;
    let manifest: Manifest = serde_json::from_str(
        r#"{"id":"cloud-s3","name":"Cloud","version":"1","contract":2,
            "exe":"Backspin S3 Storage.exe","hosts":{"kind":"list","hosts":["h"]},
            "views":[{"id":"settings","kind":"page","title":"Cloud","icon":"cloud"}],
            "capabilities":[{"kind":"target","targets":[{"id":"s3","label":"S3"}]}]}"#,
    )
    .unwrap();
    let slot = ClipSlot {
        clip: clip(),
        badge: Some("Uploading".to_owned()),
        line: Some(SlotLine { text: "48 of 310 MB".to_owned(), tone: Tone::Good }),
        progress: Some(Progress { done: 48, total: 310 }),
        phase: Some(super::slot::Phase::Going),
        rate: Some(3_100_000),
        portrait: None,
        group: None,
        feed: None,
    };
    let [action, copies] = actions();
    let track = Track {
        len: 9,
        identity: "e".to_owned(),
        pipes: vec!["p".to_owned()],
        layout_pipe: Some("l".to_owned()),
    };
    vec![
        FromAddon::Welcome { contract: CONTRACT, manifest: Box::new(manifest) },
        FromAddon::Refused { reason: "This add-on needs contract 2.".to_owned() },
        FromAddon::Status(a_full_status()),
        FromAddon::Slots(vec![slot]),
        FromAddon::Matches(vec![super::slot::Match {
            group: super::slot::Group {
                id: "1".to_owned(),
                at: 1,
                title: "Ahri 5/1/7".to_owned(),
                result: Some(SlotLine { text: "Victory".to_owned(), tone: Tone::Good }),
                details: "Arena, 10 min".to_owned(),
                pictures: Vec::new(),
            },
            game: "League of Legends".to_owned(),
            score: "5/1/7".to_owned(),
            picture: Some("103.png".into()),
            logo: Some("league.png".into()),
        }]),
        FromAddon::Links(Links {
            can_share: true,
            clips: vec![ClipLink { clip: clip(), blocked: true }],
        }),
        FromAddon::Actions {
            ask: 4,
            offers: vec![ClipOffer { clip: clip(), actions: vec![action, copies] }],
        },
        FromAddon::Started { job: 7 },
        FromAddon::Progress {
            job: 7,
            progress: Progress { done: 1, total: 2 },
            step: Some(Step { does: Doing::Encoding, at: 1, of: 3 }),
        },
        FromAddon::Done {
            job: 7,
            outcome: Outcome::Changed,
            sentence: Some("The clip is back on this PC.".to_owned()),
            copies: Some("https://example.com/s/1".to_owned()),
        },
        FromAddon::Failed { job: 7, sentence: "The bucket did not answer.".to_owned() },
        FromAddon::ViewOpened { open: 3 },
        FromAddon::ViewFailed { open: 3, sentence: "The view is not declared.".to_owned() },
        FromAddon::ViewResult { open: 3, done: true },
        FromAddon::Opened { stream: 2, tracks: vec![track] },
        FromAddon::StreamFailed { stream: 2, sentence: "No copy.".to_owned(), retry: false },
        FromAddon::StreamState {
            stream: 2,
            state: StreamState::Lost { sentence: "The bucket did not answer.".to_owned() },
        },
        FromAddon::ClipChanged { clip: clip() },
        FromAddon::undecodable("unknown variant".to_owned()),
    ]
}

/// The shapes other languages write against: one of each side, spelt out.
#[test]
fn the_wire_shape_of_a_message_is_as_documented() {
    let open: Value =
        serde_json::to_value(ToAddon::OpenStream { stream: 2, clip: "07".to_owned(), near: false })
            .unwrap();
    assert_eq!(open, serde_json::json!({"type":"open_stream","body":{"stream":2,"clip":"07"}}));
    // A preview's stream says so; a message without the field is a viewer's.
    let near = ToAddon::OpenStream { stream: 2, clip: "07".to_owned(), near: true };
    let wire =
        serde_json::json!({"type":"open_stream","body":{"stream":2,"clip":"07","near":true}});
    assert_eq!(serde_json::to_value(&near).unwrap(), wire);
    let plain = r#"{"type":"open_stream","body":{"stream":2,"clip":"07"}}"#;
    assert!(matches!(
        serde_json::from_str::<ToAddon>(plain).unwrap(),
        ToAddon::OpenStream { near: false, .. }
    ));
    let progress: Value = serde_json::to_value(FromAddon::Progress {
        job: 7,
        progress: Progress { done: 1, total: 2 },
        step: None,
    })
    .unwrap();
    let expected = serde_json::json!({"type":"progress","body":{"job":7,"done":1,"total":2}});
    assert_eq!(progress, expected);
    let ready: FromAddon =
        serde_json::from_str(r#"{"type":"stream_state","body":{"stream":2,"state":"ready"}}"#)
            .unwrap();
    assert_eq!(ready, FromAddon::StreamState { stream: 2, state: StreamState::Ready });
    let done: FromAddon = serde_json::from_str(r#"{"type":"done","body":{"job":1}}"#).unwrap();
    assert_eq!(
        done,
        FromAddon::Done { job: 1, outcome: Outcome::Nothing, sentence: None, copies: None }
    );
    // A menu's ask names every clip at once, and its answer holds an offer per clip.
    let clips = vec!["07".to_owned(), "08".to_owned()];
    let ask = ToAddon::ClipActions { ask: 3, clips, copies_text: false, video: None };
    let wire = serde_json::json!({"type":"clip_actions","body":{"ask":3,"clips":["07","08"]}});
    assert_eq!(serde_json::to_value(&ask).unwrap(), wire);
    assert_eq!(serde_json::from_value::<ToAddon>(wire).unwrap(), ask, "an older app's ask");
    let answer = r#"{"type":"actions","body":{"ask":3,"offers":[
        {"clip":"07","actions":[{"id":"bring_back","label":"Bring back"}]},
        {"clip":"08","actions":[]}]}}"#;
    let FromAddon::Actions { ask, offers } = serde_json::from_str(answer).unwrap() else {
        panic!("an answer to the ask");
    };
    let clips: Vec<(&str, usize)> =
        offers.iter().map(|offer| (offer.clip.as_str(), offer.actions.len())).collect();
    assert_eq!((ask, clips), (3, vec![("07", 1), ("08", 0)]));
}

/// A message of another contract costs that message, never the connection: it fails to
/// decode, and the unknown fields of a known one are ignored.
#[test]
fn an_unknown_message_is_an_error_and_an_unknown_field_is_ignored() {
    assert!(serde_json::from_str::<ToAddon>(r#"{"type":"teleport","body":{}}"#).is_err());
    let newer = r#"{"type":"watch","body":{"on":false,"since":4}}"#;
    assert_eq!(serde_json::from_str::<ToAddon>(newer).unwrap(), ToAddon::Watch { on: false });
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
    for message in every_to_addon() {
        field_names(&serde_json::to_value(message).unwrap(), &mut names);
    }
    for message in every_from_addon() {
        field_names(&serde_json::to_value(message).unwrap(), &mut names);
    }
    assert!(names.len() > 60, "the walk saw the fields: {}", names.len());
    for name in names {
        for word in ["key", "secret", "password", "token", "credential", "cookie", "signed"] {
            assert!(!name.contains(word), "field {name:?} names a credential");
        }
    }
}
