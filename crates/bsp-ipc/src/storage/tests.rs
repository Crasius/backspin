use super::message::status::{Activity, InFlight};
use super::message::{Outcome, Status};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};

use super::*;
use crate::ClientId;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn unique_name() -> String {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!(r"\\.\pipe\Backspin.test.storage.{}.{n}", std::process::id())
}

fn next_notice(events: &Receiver<StorageEvent>) -> FromStorage {
    match events.recv().unwrap() {
        StorageEvent::Notice(notice) => notice,
        other @ StorageEvent::Disconnected(_) => panic!("expected a notice, got {other:?}"),
    }
}

fn some_commands() -> [ToStorage; 3] {
    [
        ToStorage::Hello { version: VERSION, base_version: "0.1.0".to_owned(), language: None },
        ToStorage::QueryStatus,
        ToStorage::Invoke {
            job: 7,
            action: message::action::UPLOAD_NOW.to_owned(),
            clip: Some("000000000000000000000000000000ab".to_owned()),
        },
    ]
}

fn some_notices() -> [FromStorage; 2] {
    let status = Status {
        activity: Activity::Working,
        in_flight: Some(InFlight { clip: "ab".to_owned(), done: 16, total: 300 }),
        ..Status::default()
    };
    [
        FromStorage::Status(status),
        FromStorage::Done { job: 7, outcome: Outcome::Changed, sentence: None },
    ]
}

/// The app's messages reach the storage and its answers reach the app, on a real pipe; a message
/// the server cannot read is answered in words.
#[test]
fn the_storage_pipe_carries_its_messages() {
    let name = unique_name();
    let (commands, arrived) = mpsc::channel::<(ClientId, ToStorage)>();
    let server = StorageServer::start(&name, move |client, command| {
        let _receiver_gone = commands.send((client, command));
    })
    .unwrap();
    let (events, notices) = mpsc::channel();
    let app = StorageClient::connect(&name, move |event| {
        let _receiver_gone = events.send(event);
    })
    .unwrap();
    let mut client = None;
    for command in some_commands() {
        app.send(&command).unwrap();
        let (from, got) = arrived.recv().unwrap();
        assert_eq!(got, command);
        client = Some(from);
    }
    for notice in some_notices() {
        server.send(client.unwrap(), &notice).unwrap();
        assert_eq!(next_notice(&notices), notice);
    }
    let mut garbage = 3_u32.to_le_bytes().to_vec();
    garbage.extend_from_slice(b"{x]");
    app.send_raw(garbage).unwrap();
    assert!(matches!(
        next_notice(&notices),
        FromStorage::CommandFailed { what, .. } if what == "Unknown message"
    ));
}

/// Every name carries the storage's id, and a misspelt id names nothing.
#[test]
fn the_names_are_by_the_storages_id() {
    let control = storage_pipe_name("cloud-s3").unwrap();
    assert!(control.starts_with(r"\\.\pipe\Backspin-Addon.cloud-s3."), "{control}");
    let data = storage_data_pipe_name("share", 3, 1).unwrap();
    assert!(data.starts_with(r"\\.\pipe\Backspin-AddonData.share.3.1."), "{data}");
    assert_eq!(storage_instance("cloud-s3").unwrap(), "Addon.cloud-s3");
    for bad in ["", "..", r"a\b", "Cloud", "a.b"] {
        assert!(storage_pipe_name(bad).is_err(), "{bad:?}");
        assert!(storage_data_pipe_name(bad, 0, 0).is_err(), "{bad:?}");
        assert!(storage_instance(bad).is_err(), "{bad:?}");
    }
}
