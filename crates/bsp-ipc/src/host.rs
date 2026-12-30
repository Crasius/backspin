//! The pipe of `Backspin Host.exe`, which runs the add-ons: the app, the recorder and
//! `backspin dev` send [`ToHost`], the host answers with [`FromHost`]
//! (`backspin_contract::link`), as `MessagePack` in the frames of [`crate::frame`].
//!
//! Every notice of it counts: what a view shows comes in order, and none is dropped or put
//! together with another (`crate::server`, Queues). A client that does not read any more is let
//! go; it connects again and has its views shown anew.

use std::io;

use backspin_contract::link::{FromHost, ToHost};
use backspin_contract::message::Level;
use bsp_model::profile::named;

use crate::client::{PipeClient, PipeEvent};
use crate::frame::Body;
use crate::platform;
use crate::protocol::Protocol;
use crate::server::PipeServer;

/// The host's server.
pub type HostServer = PipeServer<HostPipe>;
/// A connection to the host.
pub type HostClient = PipeClient<HostPipe>;
/// What the reader thread of a connection to the host reports.
pub type HostEvent = PipeEvent<FromHost>;

/// The host's pipe: [`ToHost`] in, [`FromHost`] out.
#[derive(Clone, Copy, Debug)]
pub enum HostPipe {}

impl Protocol for HostPipe {
    type Command = ToHost;
    type Notice = FromHost;

    const BODY: Body = Body::Contract;
    /// A page that opens shows each of its views with a message of its own.
    const COMMANDS: usize = 4096;
    const NOTICES: Option<usize> = None;

    fn undecodable(reason: String) -> FromHost {
        let text = format!("the host does not understand a message: {reason}");
        FromHost::Log { addon: String::new(), level: Level::Error, text }
    }
}

/// `\\.\pipe\Backspin-Host.<user name>`: one host per user and profile.
pub fn host_pipe_name() -> io::Result<String> {
    Ok(format!(r"\\.\pipe\{}-Host.{}", named(), platform::current_user_name()?))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use backspin_contract::Blob;
    use backspin_contract::link::Who;
    use backspin_contract::message::ViewId;

    use super::*;

    /// What a client that is slow to read gets of a flood: all of it, in order.
    #[test]
    fn every_view_arrives_in_order_however_many_wait() {
        const COUNT: u64 = 2000;
        let name = format!(r"\\.\pipe\bsp-ipc-host-test.{}", std::process::id());
        let (joined, clients) = mpsc::channel();
        let server = HostServer::start(&name, move |client, command| {
            assert!(matches!(command, ToHost::Hello { who: Who::Tool, .. }));
            joined.send(client).unwrap();
        })
        .unwrap();
        let (go, gate) = mpsc::channel::<()>();
        let (seen, notices) = mpsc::channel();
        let client = HostClient::connect(&name, move |event| {
            if let PipeEvent::Notice(FromHost::Shown { revision, content, .. }) = event {
                if revision == 0 {
                    gate.recv().unwrap();
                }
                seen.send((revision, content.0.len())).unwrap();
            }
        })
        .unwrap();
        client.send(&ToHost::Hello { who: Who::Tool, contract: 3, speaks: 0 }).unwrap();
        let to = clients.recv().unwrap();

        for revision in 0..COUNT {
            let content = Blob(vec![7; 1000]);
            server.send(to, &FromHost::Shown { view: ViewId(1), revision, content }).unwrap();
        }
        go.send(()).unwrap();

        for revision in 0..COUNT {
            assert_eq!(notices.recv().unwrap(), (revision, 1000));
        }
        assert_eq!(server.notices().dropped_notices(), 0);
    }

    /// Both ends send more than the pipe holds before either reads: neither waits for the other.
    #[test]
    fn two_ends_that_send_at_once_do_not_wait_for_each_other() {
        const COUNT: u64 = 300;
        let name = format!(r"\\.\pipe\bsp-ipc-host-both.{}", std::process::id());
        let (heard, commands) = mpsc::channel();
        let server =
            HostServer::start(&name, move |client, command| heard.send((client, command)).unwrap())
                .unwrap();
        let (seen, notices) = mpsc::channel();
        let client = HostClient::connect(&name, move |event| {
            if let PipeEvent::Notice(notice) = event {
                seen.send(notice).unwrap();
            }
        })
        .unwrap();
        client.send(&ToHost::Hello { who: Who::Tool, contract: 3, speaks: 0 }).unwrap();
        let (to, _) = commands.recv().unwrap();

        for view in 0..COUNT {
            let content = Blob(vec![7; 100_000]);
            server.send(to, &FromHost::Shown { view: ViewId(view), revision: 1, content }).unwrap();
            let (path, agreed) = ("x".repeat(100_000), Vec::new());
            client.send(&ToHost::Install { path, agreed }).unwrap();
        }

        for view in 0..COUNT {
            assert!(matches!(commands.recv().unwrap(), (_, ToHost::Install { .. })));
            let FromHost::Shown { view: shown, .. } = notices.recv().unwrap() else { panic!() };
            assert_eq!(shown, ViewId(view));
        }
    }
}
