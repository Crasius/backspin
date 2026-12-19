//! The GSI listener over real loopback sockets: it binds port 0 on 127.0.0.1 (RS-TEST-06) and
//! the tests post to it like CS2 and Dota 2 do, as two games of the tests' own (module
//! `games` below), so the listener's tests depend on no real game's payload. Every test waits on
//! a channel or a socket, with a watchdog as the hang guard.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use bsp_events::gsi::{GsiError, GsiListener};
use bsp_integration::GsiPayload;
use bsp_testkit::Watchdog;

use games::{FIRST, Health, Kills, SECOND};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const DEADLINE: Duration = Duration::from_secs(30);

/// Two push games: `FIRST` posts with app id 730 and a health, `SECOND` with 570 and kills.
mod games {
    use std::marker::PhantomData;
    use std::vec::Drain;

    use bsp_integration::{Game, GsiDef, GsiTracker, GsiTrackerDef};
    use bsp_model::event::Event;
    use bsp_model::time::Timestamp;
    use serde::Deserialize;

    #[derive(Debug, Deserialize)]
    pub struct Health {
        pub health: Option<i64>,
    }

    #[derive(Debug, Deserialize)]
    pub struct Kills {
        pub kills: Option<i64>,
    }

    /// A tracker that emits nothing: the listener's tests look at the payloads only.
    #[derive(Debug)]
    pub struct Quiet<T>(Vec<Event>, PhantomData<fn() -> T>);

    impl<T> Default for Quiet<T> {
        fn default() -> Self {
            Self(Vec::new(), PhantomData)
        }
    }

    impl<T: for<'de> Deserialize<'de> + std::fmt::Debug + Send + 'static> GsiTracker for Quiet<T> {
        type Payload = T;

        fn feed(&mut self, _payload: &T, _at: Timestamp) -> Drain<'_, Event> {
            self.0.drain(..)
        }
    }

    const fn game(id: &'static str, app: u32, tracker: GsiTrackerDef) -> Game {
        Game {
            gsi: Some(GsiDef {
                install_dir: id,
                config_dir: &["cfg"],
                config_dir_may_be_missing: false,
                launch_option: None,
                components: &["provider"],
                tracker,
            }),
            ..Game::listed(id, id, &[], Some(app))
        }
    }

    pub static FIRST: Game = game("first", 730, GsiTrackerDef::of::<Quiet<Health>>());
    pub static SECOND: Game = game("second", 570, GsiTrackerDef::of::<Quiet<Kills>>());
}

/// A body of `FIRST` with our token and `health`.
fn first(health: i64) -> Vec<u8> {
    format!(r#"{{"provider":{{"appid":730}},"health":{health},"auth":{{"token":"{TOKEN}"}}}}"#)
        .into_bytes()
}

/// A body of `SECOND` with our token and `kills`.
fn second(kills: &str) -> Vec<u8> {
    format!(r#"{{"provider":{{"appid":570}},"kills":{kills},"auth":{{"token":"{TOKEN}"}}}}"#)
        .into_bytes()
}

fn start() -> (GsiListener, Receiver<GsiPayload>) {
    let (sender, receiver) = mpsc::channel();
    let listener = GsiListener::start(0, TOKEN, vec![&FIRST, &SECOND], move |payload| {
        // The test may have stopped listening; then the payload has no reader.
        let _no_reader = sender.send(payload);
    })
    .expect("a free port on 127.0.0.1");
    (listener, receiver)
}

fn connect(listener: &GsiListener) -> TcpStream {
    TcpStream::connect((Ipv4Addr::LOCALHOST, listener.port())).expect("the listener accepts")
}

fn send_head(stream: &mut TcpStream, length: usize, extra: &str) {
    let head = format!(
        "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
         Content-Length: {length}\r\n{extra}\r\n"
    );
    stream.write_all(head.as_bytes()).expect("the head is sent");
}

fn post(stream: &mut TcpStream, body: &[u8]) -> String {
    send_head(stream, body.len(), "");
    stream.write_all(body).expect("the body is sent");
    response(stream)
}

/// One response head (all responses have empty bodies), read byte by byte so the next one stays.
fn response(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        let read = stream.read(&mut byte).expect("the response arrives");
        assert_eq!(read, 1, "the connection closed after {:?}", String::from_utf8_lossy(&head));
        head.push(byte[0]);
    }
    String::from_utf8(head).expect("the response is text")
}

fn closed(stream: &mut TcpStream) -> bool {
    let mut byte = [0_u8; 1];
    matches!(stream.read(&mut byte), Ok(0) | Err(_))
}

#[test]
fn posts_with_our_token_reach_the_sink_over_one_kept_alive_connection() {
    let _watchdog = Watchdog::new("gsi posts", DEADLINE);
    let (listener, payloads) = start();
    let mut stream = connect(&listener);
    assert!(post(&mut stream, &first(74)).starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(post(&mut stream, &first(0)).starts_with("HTTP/1.1 200 OK\r\n"));
    let (one, two) = (payloads.recv().unwrap(), payloads.recv().unwrap());
    let health = |p: &GsiPayload| p.get::<Health>().and_then(|body| body.health);
    assert_eq!((health(&one), health(&two)), (Some(74), Some(0)));
    let stats = listener.stats();
    assert_eq!((stats.connections, stats.requests, stats.payloads), (1, 2, 2));
}

#[test]
fn a_wrong_token_is_answered_401_and_never_reaches_the_sink() {
    let _watchdog = Watchdog::new("gsi token", DEADLINE);
    let (listener, payloads) = start();
    let mut stream = connect(&listener);
    let forged = String::from_utf8(first(74)).unwrap().replace(TOKEN, "not-ours");
    assert!(post(&mut stream, forged.as_bytes()).starts_with("HTTP/1.1 401 "));
    // The sink runs before the answer, so nothing can still be on its way.
    assert!(payloads.try_recv().is_err());
    let no_auth = br#"{"provider":{"steamid":"76561198000000001"}}"#;
    assert!(post(&mut stream, no_auth).starts_with("HTTP/1.1 401 "));
    assert!(post(&mut stream, &first(74)).starts_with("HTTP/1.1 200 "));
    assert!(payloads.recv().is_ok());
    assert_eq!(listener.stats().wrong_token, 2);
}

#[test]
fn a_body_that_is_not_a_payload_is_answered_400() {
    let _watchdog = Watchdog::new("gsi malformed", DEADLINE);
    let (listener, payloads) = start();
    let mut stream = connect(&listener);
    let wrong_type =
        String::from_utf8(first(1)).unwrap().replace("\"health\":1", "\"health\":\"full\"");
    assert!(post(&mut stream, wrong_type.as_bytes()).starts_with("HTTP/1.1 400 "));
    assert!(post(&mut stream, b"{\"provider\": ").starts_with("HTTP/1.1 400 "));
    assert!(payloads.try_recv().is_err());
    assert_eq!(listener.stats().malformed, 2);
}

#[test]
fn each_game_reaches_the_sink_as_its_own_payload_and_others_are_refused() {
    let _watchdog = Watchdog::new("gsi games", DEADLINE);
    let (listener, payloads) = start();
    let mut stream = connect(&listener);
    assert!(post(&mut stream, &second("3")).starts_with("HTTP/1.1 200 "));
    assert!(post(&mut stream, &first(74)).starts_with("HTTP/1.1 200 "));
    let got: Vec<GsiPayload> = payloads.iter().take(2).collect();
    let games: Vec<&str> = got.iter().map(|payload| payload.game().as_str()).collect();
    assert_eq!(games, ["second", "first"]);
    let kills = got.first().and_then(|payload| payload.get::<Kills>()).and_then(|body| body.kills);
    assert_eq!(kills, Some(3), "parsed as the second game's own payload");
    // Our token, but a game we never configured, or no app id at all.
    let other = format!(r#"{{"provider":{{"appid":440}},"auth":{{"token":"{TOKEN}"}}}}"#);
    assert!(post(&mut stream, other.as_bytes()).starts_with("HTTP/1.1 400 "));
    let none = format!(r#"{{"auth":{{"token":"{TOKEN}"}}}}"#);
    assert!(post(&mut stream, none.as_bytes()).starts_with("HTTP/1.1 400 "));
    // A body of the second game's wrong shape is malformed like one of the first.
    assert!(post(&mut stream, &second("[1]")).starts_with("HTTP/1.1 400 "));
    assert!(payloads.try_recv().is_err());
    let stats = listener.stats();
    assert_eq!((stats.payloads, stats.unknown_game, stats.malformed), (2, 2, 1));
}

#[test]
fn expect_100_continue_gets_the_interim_answer_before_the_body() {
    let _watchdog = Watchdog::new("gsi continue", DEADLINE);
    let (listener, payloads) = start();
    let mut stream = connect(&listener);
    let body = first(74);
    send_head(&mut stream, body.len(), "Expect: 100-continue\r\n");
    assert_eq!(response(&mut stream), "HTTP/1.1 100 Continue\r\n\r\n");
    stream.write_all(&body).unwrap();
    assert!(response(&mut stream).starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(payloads.recv().is_ok());
}

#[test]
fn oversized_unframed_and_other_requests_are_refused_and_closed() {
    let _watchdog = Watchdog::new("gsi refused", DEADLINE);
    let (listener, payloads) = start();
    let cases = [
        ("POST / HTTP/1.1\r\nContent-Length: 2000000\r\n\r\n", "HTTP/1.1 413 "),
        ("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n", "HTTP/1.1 501 "),
        ("POST / HTTP/1.1\r\n\r\n", "HTTP/1.1 411 "),
        ("GET / HTTP/1.1\r\n\r\n", "HTTP/1.1 405 "),
        ("NONSENSE\r\n\r\n", "HTTP/1.1 400 "),
    ];
    for (request, status) in cases {
        let mut stream = connect(&listener);
        stream.write_all(request.as_bytes()).unwrap();
        let answer = response(&mut stream);
        assert!(answer.starts_with(status), "{request:?}: {answer:?}");
        assert!(answer.contains("Connection: close\r\n"), "{answer:?}");
        assert!(closed(&mut stream), "{request:?}");
    }
    assert!(payloads.try_recv().is_err());
    assert_eq!(listener.stats().refused, 5);
}

#[test]
fn a_taken_port_is_a_typed_error() {
    let blocker = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = blocker.local_addr().unwrap().port();
    let result = GsiListener::start(port, TOKEN, vec![&FIRST], |_| {});
    assert!(
        matches!(result, Err(GsiError::PortInUse { port: p }) if p == port),
        "{:?}",
        result.err()
    );
}

#[test]
fn a_new_connection_replaces_a_silent_one() {
    let _watchdog = Watchdog::new("gsi replace", DEADLINE);
    let (listener, payloads) = start();
    let mut first_stream = connect(&listener);
    assert!(post(&mut first_stream, &first(74)).starts_with("HTTP/1.1 200 "));
    // The game gave up on its kept-alive connection and posts over a new one.
    let mut second_stream = connect(&listener);
    assert!(post(&mut second_stream, &first(0)).starts_with("HTTP/1.1 200 "));
    assert!(closed(&mut first_stream));
    assert_eq!(payloads.iter().take(2).count(), 2);
    assert_eq!(listener.stats().connections, 2);
}

/// Regression: `stop` waited for the client to close, because on Windows shutting the socket
/// down from another thread does not wake the listener's blocking read.
#[test]
fn stop_ends_the_listener_while_a_connection_is_open() {
    let _watchdog = Watchdog::new("gsi stop", DEADLINE);
    let (listener, payloads) = start();
    let mut stream = connect(&listener);
    assert!(post(&mut stream, &first(74)).starts_with("HTTP/1.1 200 "));
    assert!(payloads.recv().is_ok());
    // The listener now waits on the kept-alive connection; stop must not wait for it.
    listener.stop();
    assert!(closed(&mut stream));
}
