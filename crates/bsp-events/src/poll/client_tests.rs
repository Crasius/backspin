//! The poll client against a loopback TLS server of the test's own, never a real game's API
//! (rule `testing`, FFI and I/O): a CA and a server certificate made at test time with rcgen,
//! the CA pinned in place of a game's root. The server certificate names `rclient`, not
//! `127.0.0.1`, as the verifier checks no name (module `verify`).
//!
//! **A port nobody listens on** is port 0: Windows fails a connect to it at once, where it asks a
//! closed port again for two seconds before it reports the refusal.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::version::{TLS12, TLS13};
use rustls::{ServerConfig, ServerConnection, SupportedProtocolVersion};

use super::*;

const OK_JSON: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 7\r\n\r\n{\"a\":1}";
const OK_LIST: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n[]";

/// A certificate authority made at test time.
pub(crate) struct Ca {
    params: CertificateParams,
    key: KeyPair,
    pub(crate) der: CertificateDer<'static>,
}

pub(crate) fn ca(name: &str) -> Ca {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
    params.distinguished_name.push(DnType::CommonName, name);
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let der = params.self_signed(&key).unwrap().der().clone();
    Ca { params, key, der }
}

/// A server with a certificate `ca` signed, speaking `versions`.
fn server_config(ca: &Ca, versions: &[&'static SupportedProtocolVersion]) -> Arc<ServerConfig> {
    let key = KeyPair::generate().unwrap();
    let params = CertificateParams::new(vec!["rclient".to_owned()]).unwrap();
    let cert = params.signed_by(&key, &Issuer::from_params(&ca.params, &ca.key)).unwrap();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(versions)
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.der().clone()], key)
        .unwrap();
    Arc::new(config)
}

/// A loopback TLS server: on its n-th connection it answers each request with the next response
/// of `connections[n]`, then closes it.
struct Server {
    port: u16,
    accepted: Arc<AtomicUsize>,
    thread: JoinHandle<()>,
}

impl Server {
    fn start(config: Arc<ServerConfig>, connections: Vec<Vec<&'static [u8]>>) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepted = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&accepted);
        let thread = thread::spawn(move || {
            for responses in connections {
                let Ok((socket, _)) = listener.accept() else { return };
                count.fetch_add(1, Ordering::SeqCst);
                let tls = ServerConnection::new(Arc::clone(&config)).unwrap();
                let mut stream = StreamOwned::new(tls, socket);
                for response in responses {
                    let answered = read_request(&mut stream)
                        && stream.write_all(response).and_then(|()| stream.flush()).is_ok();
                    if !answered {
                        break;
                    }
                }
            }
        });
        Self { port, accepted, thread }
    }

    /// The connections it accepted, once it served them all.
    fn finish(self) -> usize {
        self.thread.join().unwrap();
        self.accepted.load(Ordering::SeqCst)
    }
}

/// Reads one request head; false when the connection or its handshake failed first.
fn read_request(stream: &mut impl Read) -> bool {
    let mut request = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return false,
            Ok(n) => request.extend_from_slice(&chunk[..n]),
        }
    }
    true
}

fn client(port: u16, ca: &Ca) -> ApiClient {
    let root = PinnedRoot::from_der(ca.der.as_ref()).unwrap();
    ApiClient::new(port, root, Timeouts::NONE).unwrap()
}

#[test]
fn two_gets_share_one_kept_connection_over_tls_1_3_and_1_2() {
    for versions in [&[&TLS13][..], &[&TLS12][..]] {
        let root = ca("Test Root");
        let server = Server::start(server_config(&root, versions), vec![vec![OK_JSON, OK_LIST]]);
        let mut client = client(server.port, &root);
        assert_eq!(client.fetch("/liveclientdata/eventdata"), Ok(&b"{\"a\":1}"[..]));
        assert_eq!(client.fetch("/liveclientdata/gamestats"), Ok(&b"[]"[..]));
        drop(client);
        assert_eq!(server.finish(), 1, "{versions:?}: one connection for both");
    }
}

#[test]
fn a_kept_connection_the_server_closed_is_replaced_once() {
    let root = ca("Test Root");
    let server = Server::start(server_config(&root, &[&TLS13]), vec![vec![OK_JSON], vec![OK_LIST]]);
    let mut client = client(server.port, &root);
    assert_eq!(client.fetch("/a"), Ok(&b"{\"a\":1}"[..]));
    assert_eq!(client.fetch("/b"), Ok(&b"[]"[..]), "sent again on a new connection");
    drop(client);
    assert_eq!(server.finish(), 2);
}

/// What a game's round sees (`LoopbackGet`): the body of a 200; a status other than 200 and no
/// answer as the quiet `NotAnswering`; a certificate of another root as a failure with its reason.
#[test]
fn a_round_sees_bodies_quiet_absences_and_failures() {
    let root = ca("Test Root");
    let missing: &[u8] = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
    let server = Server::start(server_config(&root, &[&TLS13]), vec![vec![OK_JSON, missing]]);
    let mut answering = client(server.port, &root);
    let api: &mut dyn LoopbackGet = &mut answering;
    assert_eq!(api.get("/a"), Ok(&b"{\"a\":1}"[..]));
    assert_eq!(api.get("/b"), Err(RoundError::NotAnswering), "a 404");
    drop(answering);
    assert_eq!(server.finish(), 1);

    let other = ca("Test Root");
    let server = Server::start(server_config(&other, &[&TLS13]), vec![vec![OK_JSON]]);
    let mut pinned = client(server.port, &root);
    let failed = LoopbackGet::get(&mut pinned, "/a");
    assert!(
        matches!(&failed, Err(RoundError::Failed(reason)) if reason.contains("TLS")),
        "{failed:?}"
    );
    drop(pinned);
    assert_eq!(server.finish(), 1);

    let mut nobody = client(0, &root);
    assert_eq!(LoopbackGet::get(&mut nobody, "/a"), Err(RoundError::NotAnswering));
}

/// A loopback TLS server that answers the requests of one connection with `responses`, one
/// each, and hands each request's head over; the match report's loopback step tests against it
/// too (`crate::report`).
pub(crate) fn recording_server(
    root: &Ca,
    responses: Vec<&'static [u8]>,
) -> (u16, std::sync::mpsc::Receiver<String>) {
    let config = server_config(root, &[&TLS13]);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (heads, read) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let Ok((socket, _)) = listener.accept() else { return };
        let mut stream = StreamOwned::new(ServerConnection::new(config).unwrap(), socket);
        for response in responses {
            let mut request = Vec::new();
            let mut chunk = [0_u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => request.extend_from_slice(&chunk[..n]),
                }
            }
            heads.send(String::from_utf8(request).unwrap()).unwrap();
            if stream.write_all(response).and_then(|()| stream.flush()).is_err() {
                return;
            }
        }
    });
    (port, read)
}

/// A match report's loopback step (`crate::report`): the one header goes out with its request
/// and with no other, and the client keeps no request text.
#[test]
fn a_get_sends_its_one_header_and_a_get_without_one_sends_none() {
    let root = ca("Test Root");
    let (port, heads) = recording_server(&root, vec![OK_JSON, OK_JSON]);
    let mut client = client(port, &root);
    let header = [("Authorization", "Basic c2VjcmV0")];
    assert_eq!(client.fetch_with("/entitlements", &header), Ok(&b"{\"a\":1}"[..]));
    assert!(client.request.is_empty(), "no credential stays in the client");
    assert_eq!(client.fetch("/plain"), Ok(&b"{\"a\":1}"[..]));
    let with = heads.recv().unwrap();
    let expected = format!(
        "GET /entitlements HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\n\
         Authorization: Basic c2VjcmV0\r\n\r\n"
    );
    assert_eq!(with, expected);
    let without = heads.recv().unwrap();
    assert!(without.starts_with("GET /plain ") && !without.contains("Authorization"), "{without}");
}

/// The host's request to a program that takes the connection and never says a word: it waits as
/// long as it may, or until the add-on it is for is gone.
#[test]
fn a_get_of_the_host_ends_with_its_time_and_with_its_socket() {
    let root = ca("Test Root");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let ends = |wait: Timeouts, connected: fn(TcpStream)| {
        let pinned = PinnedRoot::from_der(root.der.as_ref()).unwrap();
        ApiClient::new(port, pinned, wait).unwrap().fetch_once("/a", &[], connected)
    };
    assert_eq!(ends(Timeouts::waiting(Duration::from_millis(1)), drop), Err(GetError::Late));
    let hang_up = |socket: TcpStream| socket.shutdown(std::net::Shutdown::Both).unwrap();
    assert_eq!(ends(Timeouts::NONE, hang_up), Err(GetError::Unreachable));
}
