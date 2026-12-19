use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use bsp_addon::message::status::{Activity, InFlight};
use bsp_addon::message::{Outcome, Status};
use bsp_testkit::Watchdog;

use super::*;
use crate::ClientId;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn unique_name() -> String {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!(r"\\.\pipe\Backspin.test.addon.{}.{n}", std::process::id())
}

fn next_notice(events: &Receiver<AddonEvent>) -> FromAddon {
    match events.recv().unwrap() {
        AddonEvent::Notice(notice) => notice,
        other @ AddonEvent::Disconnected(_) => panic!("expected a notice, got {other:?}"),
    }
}

fn some_commands() -> [ToAddon; 4] {
    [
        ToAddon::Hello { contracts: vec![bsp_addon::CONTRACT], base_version: "0.1.0".to_owned() },
        ToAddon::QueryStatus,
        ToAddon::Invoke {
            job: 7,
            action: bsp_addon::message::action::UPLOAD_NOW.to_owned(),
            clip: Some("000000000000000000000000000000ab".to_owned()),
            choice: None,
        },
        ToAddon::Shutdown,
    ]
}

fn some_notices() -> [FromAddon; 2] {
    let status = Status {
        activity: Activity::Working,
        in_flight: Some(InFlight { clip: "ab".to_owned(), done: 16, total: 300 }),
        ..Status::default()
    };
    [
        FromAddon::Status(status),
        FromAddon::Done { job: 7, outcome: Outcome::Changed, sentence: None },
    ]
}

/// The app's messages reach the add-on's server and its answers reach the app, on a real pipe;
/// a message the server cannot read is answered in the contract's own words.
#[test]
fn the_addon_pipe_carries_the_contracts_messages() {
    let _watchdog = Watchdog::new("add-on pipe", Duration::from_secs(20));
    let name = unique_name();
    let (commands, arrived) = mpsc::channel::<(ClientId, ToAddon)>();
    let server = AddonServer::start(&name, move |client, command| {
        let _receiver_gone = commands.send((client, command));
    })
    .unwrap();
    let (events, notices) = mpsc::channel();
    let app = AddonClient::connect(&name, move |event| {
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
        FromAddon::CommandFailed { what, .. } if what == "Unknown message"
    ));
}

/// Every name carries the add-on's id, and an id the contract does not accept names nothing.
#[test]
fn the_names_are_by_the_add_ons_id() {
    let control = addon_pipe_name("cloud-s3").unwrap();
    assert!(control.starts_with(r"\\.\pipe\Backspin-Addon.cloud-s3."), "{control}");
    let data = addon_data_pipe_name("share", 3, 1).unwrap();
    assert!(data.starts_with(r"\\.\pipe\Backspin-AddonData.share.3.1."), "{data}");
    assert_eq!(addon_instance("cloud-s3").unwrap(), "Addon.cloud-s3");
    for bad in ["", "..", r"a\b", "Cloud", "a.b"] {
        assert!(addon_pipe_name(bad).is_err(), "{bad:?}");
        assert!(addon_data_pipe_name(bad, 0, 0).is_err(), "{bad:?}");
        assert!(addon_instance(bad).is_err(), "{bad:?}");
    }
}
