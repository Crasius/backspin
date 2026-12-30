//! A server and clients in one process on a unique pipe name: the whole transport without a
//! recorder, a GPU or a device.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use bsp_model::ids::ClipId;
use bsp_model::stats::{PipelineStats, RecorderState};
use bsp_model::time::TimeSpan;

use crate::frame::MAX_FRAME;
use crate::{
    ClientEvent, ClientId, Command, DisconnectReason, FromClient, IpcClient, IpcError, IpcServer,
    MAX_CLIENTS, Notice,
};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn unique_name(tag: &str) -> String {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!(r"\\.\pipe\Backspin.test.{tag}.{}.{n}", std::process::id())
}

fn server(name: &str) -> (IpcServer, Receiver<(ClientId, Command)>) {
    let (commands, arrived) = mpsc::channel();
    let server = IpcServer::start(name, move |client, command| {
        // A test that is done with commands may have dropped the receiver.
        let _receiver_gone = commands.send((client, command));
    })
    .unwrap();
    (server, arrived)
}

/// A connected client; it waits for as long as every instance is taken.
fn client(name: &str) -> (IpcClient, Receiver<ClientEvent>) {
    let (events, arrived) = mpsc::channel();
    let client = IpcClient::connect_within(name, Duration::MAX, move |event| {
        let _receiver_gone = events.send(event);
    })
    .unwrap();
    (client, arrived)
}

fn next_notice(events: &Receiver<ClientEvent>) -> Notice {
    match events.recv().unwrap() {
        ClientEvent::Notice(notice) => notice,
        other @ ClientEvent::Disconnected(_) => panic!("expected a notice, got {other:?}"),
    }
}

fn status() -> Notice {
    Notice::Status {
        state: RecorderState::WaitingForGame,
        stats: PipelineStats { frames_captured: 42, ..PipelineStats::default() },
        health: Vec::new(),
        version: "0.1.0".to_owned(),
        running: Vec::new(),
        switched_off: None,
    }
}

/// Sends a status query and returns the id the server saw: once it is back, the server has
/// registered this client.
fn registered(client: &IpcClient, arrived: &Receiver<(ClientId, Command)>) -> ClientId {
    client.send(&Command::QueryStatus).unwrap();
    let (id, command) = arrived.recv().unwrap();
    assert_eq!(command, Command::QueryStatus);
    id
}

#[test]
fn commands_and_notices_cross_the_pipe_in_both_directions() {
    let name = unique_name("loop");
    let (server, arrived) = server(&name);
    let (first, first_events) = client(&name);

    let first_id = registered(&first, &arrived);
    server.send(first_id, &status()).unwrap();
    assert_eq!(next_notice(&first_events), status());
    first.send(&Command::SaveClip { length: Some(TimeSpan::from_secs(30)) }).unwrap();
    assert_eq!(
        arrived.recv().unwrap(),
        (first_id, Command::SaveClip { length: Some(TimeSpan::from_secs(30)) })
    );

    let (second, second_events) = client(&name);
    let second_id = registered(&second, &arrived);
    assert_ne!(first_id, second_id);
    let saved = Notice::ClipSaved {
        id: ClipId::from_u128(7),
        video_path: PathBuf::from(r"C:\clips\a.mp4"),
    };
    server.broadcast(&saved).unwrap();
    assert_eq!(next_notice(&first_events), saved);
    assert_eq!(next_notice(&second_events), saved);
    let mut clients = server.notices().clients();
    clients.sort();
    assert_eq!(clients, [first_id, second_id]);

    first.disconnect();
    assert!(matches!(
        first_events.recv().unwrap(),
        ClientEvent::Disconnected(DisconnectReason::Stopped)
    ));
    drop(server);
    assert!(matches!(
        second_events.recv().unwrap(),
        ClientEvent::Disconnected(DisconnectReason::Closed)
    ));
    assert!(matches!(second.send(&Command::Bookmark), Err(IpcError::Disconnected)));
    assert_eq!(arrived.recv().ok(), None, "the dispatch thread ended with the server");
}

#[test]
fn at_most_four_clients_connect_and_freed_instances_serve_new_ones() {
    let name = unique_name("limit");
    let (_server, arrived) = server(&name);
    let mut clients: Vec<_> = (0..MAX_CLIENTS).map(|_| client(&name)).collect();
    for (connected, _) in &clients {
        registered(connected, &arrived);
    }
    let refused = IpcClient::connect_within(&name, Duration::ZERO, |_| {});
    assert!(matches!(refused, Err(IpcError::Busy)));
    // One at a time, more clients over time than there are instances: each connects right after
    // the disconnect that frees its instance.
    for _ in 0..MAX_CLIENTS + 2 {
        let (gone, _) = clients.remove(0);
        gone.disconnect();
        let fresh = client(&name);
        registered(&fresh.0, &arrived);
        clients.push(fresh);
    }
}

/// Regression: an app that reconnects right after its disconnect met the instance it left still
/// taken (the slot thread had not listened again) and failed with `Busy`. The server holds the
/// freed slot until the client met it taken; the connect then waits for it instead of failing.
#[test]
fn a_reconnect_right_after_a_disconnect_waits_for_the_freed_instance() {
    let name = unique_name("reconnect");
    let (server, arrived) = server(&name);
    let mut clients: Vec<_> = (0..MAX_CLIENTS).map(|_| client(&name)).collect();
    for (connected, _) in &clients {
        registered(connected, &arrived);
    }
    server.hold_relisten(true);
    let (gone, _) = clients.remove(0);
    gone.disconnect();
    let reconnect = {
        let name = name.clone();
        std::thread::spawn(move || drop(client(&name)))
    };
    crate::client::seam::await_busy(&name);
    server.hold_relisten(false);
    reconnect.join().unwrap();
}

/// A client's leaving reaches the callback once, behind its last command; it is out of the
/// server's list by then, and the others stay.
#[test]
fn a_client_that_leaves_is_told_behind_its_last_command() {
    let name = unique_name("gone");
    let (told, heard) = mpsc::channel();
    let server = IpcServer::serve(&name, move |client, what| {
        let _receiver_gone = told.send((client, what));
    })
    .unwrap();
    let ((leaves, _), (stays, _)) = (client(&name), client(&name));
    stays.send(&Command::QueryStatus).unwrap();
    let (staying, _) = heard.recv().unwrap();
    leaves.send(&Command::Bookmark).unwrap();
    let (leaving, command) = heard.recv().unwrap();
    assert_eq!(command, FromClient::Command(Command::Bookmark));
    leaves.disconnect();
    assert_eq!(heard.recv().unwrap(), (leaving, FromClient::Gone));
    assert_eq!(server.notices().clients(), [staying]);
    assert!(matches!(server.send(leaving, &status()), Err(IpcError::NotConnected(_))));
    stays.send(&Command::Bookmark).unwrap();
    assert_eq!(heard.recv().unwrap(), (staying, FromClient::Command(Command::Bookmark)));
}

#[test]
fn garbage_is_answered_and_an_oversize_frame_ends_the_connection() {
    let name = unique_name("garbage");
    let (_server, arrived) = server(&name);
    let (client, events) = client(&name);
    let mut garbage = 3_u32.to_le_bytes().to_vec();
    garbage.extend_from_slice(b"{x]");
    client.send_raw(garbage).unwrap();
    assert!(
        matches!(next_notice(&events), Notice::CommandFailed { what, .. } if what == "Unknown command")
    );
    registered(&client, &arrived);
    let too_long = u32::try_from(MAX_FRAME + 1).unwrap();
    client.send_raw(too_long.to_le_bytes().to_vec()).unwrap();
    assert!(matches!(events.recv().unwrap(), ClientEvent::Disconnected(DisconnectReason::Closed)));
}

/// A status goes out once a second; without an app nobody writes it. A notice that cannot be
/// encoded tells whether somebody tried.
#[test]
fn a_notice_nobody_hears_is_not_encoded() {
    let name = unique_name("unheard");
    let (server, arrived) = server(&name);
    let reason = "x".repeat(MAX_FRAME + 1);
    let too_long = Notice::CommandFailed { what: String::new(), reason };
    assert!(!server.notices().is_heard());
    server.broadcast(&too_long).unwrap();
    let (client, _events) = client(&name);
    registered(&client, &arrived);
    assert!(server.notices().is_heard());
    assert!(matches!(server.broadcast(&too_long), Err(IpcError::Frame(_))));
}

#[test]
fn a_second_server_on_a_taken_name_is_refused() {
    let name = unique_name("taken");
    let (_first, _) = server(&name);
    let second = IpcServer::start(&name, |_, _| {}).err();
    assert!(matches!(&second, Some(IpcError::NameTaken(taken)) if *taken == name), "{second:?}");
}

#[test]
fn connecting_without_a_server_reports_not_found() {
    let refused = IpcClient::connect(&unique_name("absent"), |_| {});
    assert!(matches!(refused, Err(IpcError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound));
}
