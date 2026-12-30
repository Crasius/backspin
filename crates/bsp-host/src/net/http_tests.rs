//! Requests against a server of the test's own on this PC.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};

use backspin_contract::clip::Span;
use backspin_contract::message::Ticket;
use backspin_contract::op::{MediaOp, SignIn};
use backspin_contract::package::{Package, Permission, Setup, Wish};
use backspin_contract::{decode, encode};
use bsp_cloud::KeyStore;

use super::*;
use crate::library::Library;
use crate::net::sign_in::Token;
use crate::scratch::Scratch;
use crate::work::{Cancel, Key};

const CLIP: ClipId = ClipId(7);
/// The secret of the tests.
const TOKEN: &str = "s3cret";

/// Answers one connection after another with these texts, and gives what each asked. An empty
/// text hangs up instead.
fn server(answers: Vec<String>) -> (u16, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let serving = thread::spawn(move || {
        let one = |answer: String| {
            let (mut line, _) = listener.accept().unwrap();
            let asked = asked(&line);
            line.write_all(answer.as_bytes()).unwrap();
            asked
        };
        answers.into_iter().map(one).collect()
    });
    (port, serving)
}

/// A whole request: its head and as much body as the head says.
fn asked(line: &TcpStream) -> String {
    let mut line = BufReader::new(line);
    let (mut text, mut length) = (String::new(), 0);
    loop {
        let start = text.len();
        line.read_line(&mut text).unwrap();
        let own = text[start..].trim().to_ascii_lowercase();
        if let Some(own) = own.strip_prefix("content-length:") {
            length = own.trim().parse().unwrap();
        }
        if own.is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    line.read_exact(&mut body).unwrap();
    text + &String::from_utf8_lossy(&body)
}

fn ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

fn to(location: &str, status: u16) -> String {
    format!(
        "HTTP/1.1 {status} There\r\nLocation: {location}\r\nContent-Length: 0\r\n\
         Connection: close\r\n\r\n"
    )
}

/// An add-on that may reach this PC, with a clip and a secret.
struct Setting {
    own: Own,
    work: Work,
    cancel: Arc<Cancel>,
    events: Receiver<Event>,
    _scratch: Scratch,
}

impl Setting {
    fn new(name: &str) -> Self {
        Self::with(name, Permission::Internet("127.0.0.1".into()))
    }

    fn with(name: &str, permission: Permission) -> Self {
        let scratch = Scratch::new(name);
        let video = scratch.paths.local_dir().join("clip.mp4");
        std::fs::write(&video, "the video").unwrap();
        let permissions = vec![Wish { permission, reason: String::new() }];
        let setup = Setup { permissions, ..Setup::default() };
        let package = Package { id: "own".into(), setup, ..Package::default() };
        let keep = Keep::open((&scratch.paths, &World::default()), &package, KeyStore::in_memory());
        keep.set_secret("token", TOKEN.into()).unwrap();
        let own = Own {
            keep: Arc::new(keep),
            hosts: Hosts::of(&package, &[]),
            places: Arc::default(),
            is_waited_for: true,
        };
        let (send, events) = channel();
        let key = Key { addon: "own".into(), run: 1, ticket: Ticket(1) };
        let cancel = Arc::new(Cancel::default());
        let work = Work::new(key, Arc::clone(&cancel), send, Library::with(CLIP, video));
        Self { own, work, cancel, events, _scratch: scratch }
    }

    fn send(&self, request: HttpRequest) -> Result<HttpReply, Fault> {
        send_as(&self.own, &self.work, request)
    }

    /// Sends while the user answers every question with `answer`; what was asked and allowed.
    fn send_asked(
        &self,
        request: HttpRequest,
        answer: &Result<Blob, Fault>,
    ) -> (Result<HttpReply, Fault>, Vec<String>) {
        let Self { own, work, events, .. } = self;
        thread::scope(|scope| {
            // The end of the work is an event too, as in the host.
            let sending = scope.spawn(|| {
                let reply = send_as(own, work, request);
                work.send(Event::Stop);
                reply
            });
            let mut heard = Vec::new();
            loop {
                match events.recv().unwrap() {
                    Event::AskToSend { clips, bytes, to, answer: back, .. } => {
                        heard.push(format!("{clips:?}, {bytes} bytes to {to}?"));
                        back.send(answer.clone()).unwrap();
                    }
                    Event::Destination { place, .. } => heard.push(place),
                    Event::Stop => break,
                    _ => {}
                }
            }
            (sending.join().unwrap(), heard)
        })
    }
}

/// Has made one copy of the clip, `1.mp4`.
struct Copied(PathBuf);

impl MediaWork for Copied {
    fn run(&self, _: MediaOp, _: &Work) -> Result<Blob, Fault> {
        Err(Fault::default())
    }
    fn temp_file(&self, _: &str, name: &str) -> Option<(PathBuf, Vec<ClipId>)> {
        (name == "1.mp4").then(|| (self.0.clone(), vec![CLIP]))
    }
    fn forget(&self, _: &str) {}
}

fn send_as(own: &Own, work: &Work, request: HttpRequest) -> Result<HttpReply, Fault> {
    send_over(&Lines::new(World::default()), own, work, request)
}

fn send_over(
    lines: &Lines,
    own: &Own,
    work: &Work,
    request: HttpRequest,
) -> Result<HttpReply, Fault> {
    let copied = Copied(work.library.get(CLIP).unwrap().video.clone());
    let reply = send(request, own, lines, &copied, work)?;
    decode(&reply.0).map_err(|error| fault(FaultKind::Failed, error.to_string()))
}

fn get(url: String) -> HttpRequest {
    HttpRequest { method: "GET".into(), url, ..HttpRequest::default() }
}

fn form(url: String) -> HttpRequest {
    HttpRequest {
        method: "POST".into(),
        url,
        headers: vec![("Authorization".into(), "Bearer {token}".into())],
        body: Body::Form {
            fields: vec![("content".into(), "Ace".into())],
            files: vec![FormFile {
                field: "file".into(),
                name: "clip.mp4".into(),
                file: Media::Clip(CLIP),
            }],
        },
        secrets: vec!["token".into()],
        ..HttpRequest::default()
    }
}

#[test]
fn a_clip_goes_out_with_the_secret_in_place_after_the_user_said_yes_to_the_place_once() {
    let setting = Setting::new("http-clip");
    let (port, serving) = server(vec![ok("fine"), ok("again")]);
    let url = format!("http://127.0.0.1:{port}/{{token}}/x");
    let yes = Ok(Blob(encode(&())));

    let (reply, heard) = setting.send_asked(form(url.clone()), &yes);

    assert_eq!(reply.unwrap().body, Blob(b"fine".to_vec()));
    let [question, place] = heard.as_slice() else { panic!("{heard:?}") };
    assert_eq!(*question, format!("{:?}, 9 bytes to 127.0.0.1?", [CLIP]));
    assert!(place.starts_with(&format!("http://127.0.0.1:{port}#")) && !place.contains(TOKEN));

    let (reply, heard) = setting.send_asked(form(url), &yes);
    assert_eq!((reply.unwrap().body, heard.len()), (Blob(b"again".to_vec()), 0));

    let asked = serving.join().unwrap();
    let first = &asked[0];
    assert!(first.starts_with("POST /s3cret/x HTTP/1.1"), "{first}");
    assert!(first.to_lowercase().contains("authorization: bearer s3cret"), "{first}");
    assert!(first.contains("name=\"content\"\r\n\r\nAce\r\n"), "{first}");
    assert!(
        first.contains("filename=\"clip.mp4\"\r\nContent-Type: video/mp4\r\n\r\nthe video\r\n")
    );
}

/// Regression: another webhook of the same site passed for the one the user knew, as long as the
/// request named the same secret without using it; and a copy of a clip was "0 clips".
#[test]
fn another_path_or_secret_is_another_place_and_a_copy_is_the_clip_it_shows() {
    let setting = Setting::new("http-place");
    let answers = std::iter::repeat_with(|| ok("fine")).take(5).collect();
    let (port, serving) = server(answers);
    let yes = Ok(Blob(encode(&())));
    let asks = |url: &str, header: &str, file: Media| {
        let mut request = form(format!("http://127.0.0.1:{port}{url}"));
        request.headers = vec![("Authorization".into(), header.into())];
        request.body = Body::File(file);
        let (reply, heard) = setting.send_asked(request, &yes);
        assert_eq!(reply.unwrap().status, 200);
        heard.first().cloned()
    };
    let question = Some(format!("{:?}, 9 bytes to 127.0.0.1?", [CLIP]));
    let copy = || Media::Temp("1.mp4".into());

    assert_eq!(asks("/mine", "{token}", Media::Clip(CLIP)), question);
    assert_eq!(asks("/mine?wait=true", "{token}", copy()), None, "the same place");
    assert_eq!(asks("/theirs", "{token}", copy()), question, "another path");
    assert_eq!(asks("/mine", "none", Media::Clip(CLIP)), question, "a secret named and not used");
    assert_eq!(asks("/mine", "none", copy()), None);
    serving.join().unwrap();
}

/// Regression: the token of a sign-in is another one every hour, and the user was asked each time.
#[test]
fn a_place_with_a_sign_in_stays_the_same_when_its_token_changes() {
    let setting = Setting::new("http-sign-in");
    let (port, serving) = server(vec![ok("one"), ok("two")]);
    let mut asked = Vec::new();
    for token in ["one", "two"] {
        let tokens = format!(
            r#"{{"access_token":"{token}","refresh_token":"r","token_type":"bearer","expires_in":3600}}"#
        );
        let service = SignIn {
            secret: "account".into(),
            tokens: "https://a.net/token".into(),
            ..SignIn::default()
        };
        setting.own.keep.signed_in(service, &serde_json::from_str(&tokens).unwrap()).unwrap();
        let mut request = form(format!("http://127.0.0.1:{port}/x"));
        request.headers = vec![("Authorization".into(), "Bearer {account}".into())];
        request.secrets = vec!["account".into()];
        let (reply, heard) = setting.send_asked(request, &Ok(Blob::default()));
        assert_eq!(reply.unwrap().body, Blob(token.into()));
        asked.push(heard.len());
    }
    // The question and the place the first time, nothing the second.
    assert_eq!(asked, [2, 0]);
    assert!(serving.join().unwrap()[1].contains("Bearer two"));
}

/// Regression: a sign-out told the service, and a renewal asked it, after the user had taken the
/// permission to reach it back.
#[test]
fn a_sign_in_says_nothing_to_a_service_the_add_on_may_not_reach_any_more() {
    let mut setting = Setting::new("http-revoked");
    let service = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let at = format!("http://{}", service.local_addr().unwrap());
    let sign_in = SignIn {
        secret: "account".into(),
        tokens: format!("{at}/token"),
        ends: format!("{at}/revoke"),
        ..SignIn::default()
    };
    let tokens = r#"{"access_token":"a","refresh_token":"r","token_type":"bearer","expires_in":0}"#;
    setting.own.keep.signed_in(sign_in, &serde_json::from_str(tokens).unwrap()).unwrap();
    setting.own.hosts = Hosts::default();

    let request =
        HttpRequest { secrets: vec!["account".into()], ..get(format!("{at}/{{account}}")) };
    assert_eq!(setting.send(request).unwrap_err().kind, FaultKind::NotAllowed);
    let own = &setting.own;
    own.keep.sign_out("account", &|url| own.may_dial(url));

    assert!(!own.keep.has_secret("account"));
    service.set_nonblocking(true).unwrap();
    assert_eq!(service.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

/// Regression: until the service answered a sign-out, a request still went out in the name of the
/// user who had left.
#[test]
fn a_sign_out_holds_from_the_moment_it_is_asked_for() {
    let setting = Setting::new("http-leaves");
    let sign_in = SignIn { secret: "account".into(), ..SignIn::default() };
    let tokens =
        r#"{"access_token":"a","refresh_token":"r","token_type":"bearer","expires_in":900}"#;
    setting.own.keep.signed_in(sign_in, &serde_json::from_str(tokens).unwrap()).unwrap();
    let may = |_: &str| Ok(());
    let token = || setting.own.keep.sign_ins().token("account", &may);
    assert!(matches!(token(), Ok(Token::Is(_))));

    setting.own.keep.sign_ins().leaves("account");

    let refused = token().err().map(|fault| fault.kind);
    assert_eq!(refused, Some(FaultKind::NotAllowed));
}

#[test]
fn an_add_on_that_knows_the_user_asks_for_every_place_it_talks_to() {
    let setting = Setting::new("http-knows");
    let (port, serving) = server(vec![ok("before"), ok("after")]);
    let question = || get(format!("http://127.0.0.1:{port}/x?said=hello"));
    let (reply, heard) = setting.send_asked(question(), &Ok(Blob::default()));
    assert_eq!((reply.unwrap().status, heard.len()), (200, 0));

    setting.own.keep.learns_of_user().unwrap();

    let no = Err(fault(FaultKind::Declined, "no"));
    let (reply, heard) = setting.send_asked(question(), &no);
    assert_eq!(reply.unwrap_err().kind, FaultKind::Declined);
    assert_eq!(heard, ["[], 0 bytes to 127.0.0.1?"]);
    // So does a question to a program on this PC that signs its own certificate.
    let root = Some("a root".into());
    let url = format!("https://127.0.0.1:{port}/x?said=hello");
    let (_, heard) = setting.send_asked(HttpRequest { root, ..get(url) }, &no);
    assert_eq!(heard.len(), 1);

    let (reply, _) = setting.send_asked(question(), &Ok(Blob::default()));
    assert_eq!(reply.unwrap().body, Blob(b"after".to_vec()));
    serving.join().unwrap();
}

#[test]
fn a_no_sends_nothing() {
    let setting = Setting::new("http-no");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/x", listener.local_addr().unwrap());

    let no = Err(fault(FaultKind::Declined, "no"));
    let (reply, _) = setting.send_asked(form(url), &no);

    assert_eq!(reply.unwrap_err().kind, FaultKind::Declined);
    listener.set_nonblocking(true).unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn a_request_goes_on_only_where_the_add_on_may_go_and_without_its_secret() {
    let setting = Setting::new("http-on");
    let (there, other) = server(vec![ok("there")]);
    let (port, serving) = server(vec![
        to(&format!("http://127.0.0.1:{there}/new"), 307),
        to("https://example.com/new", 302),
    ]);
    let headers = vec![("X-Key".into(), "{token}".into()), ("X-Own".into(), "1".into())];
    let url = format!("http://127.0.0.1:{port}/");
    let request = HttpRequest { headers, secrets: vec!["token".into()], ..get(url) };

    assert_eq!(setting.send(request.clone()).unwrap().body, Blob(b"there".to_vec()));
    assert_eq!(setting.send(request).unwrap_err().kind, FaultKind::NotAllowed);

    assert!(serving.join().unwrap()[0].contains(TOKEN));
    let there = other.join().unwrap().remove(0).to_lowercase();
    assert!(there.contains("x-own: 1") && !there.contains(TOKEN), "{there}");
}

/// The user's own server, whose address stands in a secret; `127.0.0.1` stands for one at home.
#[test]
fn a_request_goes_to_the_address_the_user_entered_and_nowhere_a_server_sends_it() {
    let setting = Setting::with("http-entered", Permission::Entered("lamp".into()));
    let elsewhere = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let other = format!("http://{}/new", elsewhere.local_addr().unwrap());
    let (port, serving) = server(vec![to("/moved", 307), ok("on"), to(&other, 307)]);
    let request = || HttpRequest { secrets: vec!["lamp".into()], ..get("{lamp}/on".into()) };

    let own = format!("http://127.0.0.1:{port}");
    setting.own.keep.set_secret("lamp", own).unwrap();
    assert_eq!(setting.send(request()).unwrap().body, Blob(b"on".to_vec()));

    let sent_on = setting.send(request()).unwrap_err();
    assert_eq!(sent_on.kind, FaultKind::NotAllowed);
    assert_eq!(sent_on.text, "127.0.0.1 sends the request on to 127.0.0.1, where it may not go");
    // The address itself, written out by the add-on: the user entered that one and no other.
    assert_eq!(setting.send(get(other)).unwrap_err().kind, FaultKind::NotAllowed);
    serving.join().unwrap();
    elsewhere.set_nonblocking(true).unwrap();
    assert_eq!(elsewhere.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

/// Whoever is on the way of plain `http` could write the redirect.
#[test]
fn a_server_at_home_without_https_sends_nothing_on() {
    let setting = Setting::with("http-plain", Permission::Internet("a.net".into()));
    let goes_on = |from: &str, to: &str| {
        let read = |url: &str| Address::read(url).unwrap();
        setting.own.goes_on(&read(from), &read(to)).is_ok()
    };
    assert!(goes_on("https://a.net/x", "https://a.net:8443/x"));
    assert!(goes_on("http://127.0.0.1:2999/x", "https://a.net/x"));
    assert!(!goes_on("http://lamp.local/x", "https://a.net/x"));
    assert!(!goes_on("https://a.net/x", "https://b.net/x"));
}

/// Neither address is dialled: the one is link-local, the other is none of a home (it is reserved
/// for documents).
#[test]
fn an_entered_address_is_shut_where_a_cloud_keeps_its_keys_and_over_http_outside() {
    let setting = Setting::with("http-shut", Permission::Entered("lamp".into()));
    for lamp in ["http://169.254.169.254", "https://169.254.169.254", "http://203.0.113.7"] {
        setting.own.keep.set_secret("lamp", lamp.into()).unwrap();
        let request = HttpRequest { secrets: vec!["lamp".into()], ..get("{lamp}/x".into()) };
        let shut = setting.send(request).unwrap_err();
        assert_eq!(shut.kind, FaultKind::NotAllowed, "{lamp}: {shut}");
        assert!(shut.text.contains("is no address an add-on may reach"), "{shut}");
    }
}

#[test]
fn what_may_have_arrived_is_called_lost_and_a_question_is_not() {
    let setting = Setting::new("http-lost");
    let (port, serving) = server(vec![String::new(), String::new()]);
    let url = format!("http://127.0.0.1:{port}/{{token}}");
    let secrets = vec!["token".to_owned()];
    let order = HttpRequest { method: "POST".into(), secrets: secrets.clone(), ..get(url.clone()) };

    let lost = setting.send(order).unwrap_err();
    let broken = setting.send(HttpRequest { secrets, ..get(url) }).unwrap_err();
    serving.join().unwrap();
    // Bound and not listening: nobody else can take the port, and nobody answers there.
    let closed = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let nobody = format!("http://127.0.0.1:{}/", closed.local_addr().unwrap().port());
    let refused = setting.send(HttpRequest { method: "POST".into(), ..get(nobody) }).unwrap_err();

    let kinds = [&lost, &broken, &refused].map(|fault| fault.kind);
    assert_eq!(kinds, [FaultKind::Lost, FaultKind::Unreachable, FaultKind::Unreachable]);
    assert!(!lost.text.contains(TOKEN) && !broken.text.contains(TOKEN));
}

/// A service that is asked and told in turn (sign in, begin, complete) hears it all on one
/// connection.
#[test]
fn a_request_that_changes_something_goes_over_the_connection_the_last_one_left_open() {
    let setting = Setting::new("http-kept");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let serving = thread::spawn(move || {
        let (mut line, _) = listener.accept().unwrap();
        ["GET", "POST", "DELETE", "POST"].map(|method| {
            let asked = asked(&line);
            line.write_all(ok(method).replace("Connection: close\r\n", "").as_bytes()).unwrap();
            asked.starts_with(method) && !asked.to_ascii_lowercase().contains("transfer-encoding")
        })
    });
    let lines = Lines::new(World::default());
    for method in ["GET", "POST", "DELETE", "POST"] {
        let request = HttpRequest { method: method.into(), ..get(url.clone()) };
        let reply = send_over(&lines, &setting.own, &setting.work, request).unwrap();
        assert_eq!(reply.body.0, method.as_bytes());
    }
    assert_eq!(serving.join().unwrap(), [true; 4]);
}

/// The connection is taken and nobody ever says a word on it. Regression: a cancelled request that
/// waited already ran on for its whole time; those here have a day, so with the fault the test does not
/// end.
#[test]
fn a_request_nobody_answers_ends_with_its_time_and_with_its_add_on() {
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = silent.local_addr().unwrap();
    let root = include_str!("../../../game-league/src/riotgames.pem").to_owned();
    let pinned = HttpRequest { root: Some(root), ..get(format!("https://{address}/")) };
    for request in [get(format!("http://{address}/")), pinned] {
        let setting = Setting::new("http-late");
        let short = HttpRequest { timeout: Some(Span(1)), ..request.clone() };
        let late = setting.send(short).unwrap_err();
        assert_eq!(late.kind, FaultKind::Unreachable);
        assert!(late.text.contains("did not answer in time"), "{late}");
        drop(silent.accept().unwrap());

        let Setting { own, work, cancel, .. } = &setting;
        let long = HttpRequest { timeout: Some(Span(24 * 60 * 60 * 1000)), ..request };
        let ended = thread::scope(|scope| {
            // Several, so that some wait already when they are cancelled.
            let sending = [(); 8].map(|()| scope.spawn(|| send_as(own, work, long.clone())));
            let open = [(); 8].map(|()| silent.accept().unwrap().0);
            for mut line in &open {
                line.read_exact(&mut [0]).unwrap();
            }
            cancel.set();
            sending.map(|sending| sending.join().unwrap().unwrap_err().kind)
        });
        assert_eq!(ended, [FaultKind::Declined; 8]);
    }
}
