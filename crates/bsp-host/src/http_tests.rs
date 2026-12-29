//! Requests against a server of the test's own on this PC.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};

use backspin_contract::message::Ticket;
use backspin_contract::package::{Package, Permission, Setup, Wish};
use backspin_contract::{decode, encode};
use bsp_cloud::KeyStore;

use super::*;
use crate::library::Library;
use crate::scratch::Scratch;
use crate::seams::Seams;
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
    events: Receiver<Event>,
    _scratch: Scratch,
}

impl Setting {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let video = scratch.paths.local_dir().join("clip.mp4");
        std::fs::write(&video, "the video").unwrap();
        let permission = Permission::Internet("127.0.0.1".into());
        let permissions = vec![Wish { permission, reason: String::new() }];
        let setup = Setup { permissions, ..Setup::default() };
        let package = Package { id: "own".into(), setup, ..Package::default() };
        let keep = Keep::open(&scratch.paths, &package, KeyStore::in_memory());
        keep.set_secret("token", TOKEN.into()).unwrap();
        let own = Own {
            keep: Arc::new(keep),
            hosts: Hosts::of(&package, &[]),
            destinations: BTreeSet::new(),
        };
        let (send, events) = channel();
        let key = Key { addon: "own".into(), run: 1, ticket: Ticket(1) };
        let work = Work::new(key, Arc::new(Cancel::default()), send, Library::with(CLIP, video));
        Self { own, work, events, _scratch: scratch }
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
            let sending = scope.spawn(|| send_as(own, work, request));
            let mut heard = Vec::new();
            // Its last word is progress, or the user's no.
            loop {
                match events.recv().unwrap() {
                    Event::AskToSend { clips, bytes, to, answer: back, .. } => {
                        heard.push(format!("{} clip, {bytes} bytes to {to}?", clips.len()));
                        back.send(answer.clone()).unwrap();
                        if answer.is_err() {
                            break;
                        }
                    }
                    Event::Destination { place, .. } => heard.push(place),
                    Event::Progress { data, .. } => {
                        if decode::<f32>(&data.0).unwrap() >= 1.0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            (sending.join().unwrap(), heard)
        })
    }
}

fn send_as(own: &Own, work: &Work, request: HttpRequest) -> Result<HttpReply, Fault> {
    let media = Seams::default().media;
    let reply = send(request, own, &Lines::default(), &*media, work)?;
    Ok(decode(&reply.0).unwrap())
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
    let mut setting = Setting::new("http-clip");
    let (port, serving) = server(vec![ok("fine"), ok("again")]);
    let url = format!("http://127.0.0.1:{port}/{{token}}/x");
    let yes = Ok(Blob(encode(&())));

    let (reply, heard) = setting.send_asked(form(url.clone()), &yes);

    assert_eq!(reply.unwrap().body, Blob(b"fine".to_vec()));
    let [question, place] = heard.as_slice() else { panic!("{heard:?}") };
    assert_eq!(question, "1 clip, 9 bytes to 127.0.0.1?");
    assert!(place.starts_with(&format!("http://127.0.0.1:{port}#")) && !place.contains(TOKEN));

    setting.own.destinations.insert(place.clone());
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
