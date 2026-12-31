//! The match report's I/O against the test's own files and loopback servers, never a real
//! provider (rule `testing`, FFI and I/O): the checks as pure functions, the file step in a
//! temp folder, the HTTPS step against a plain HTTP server on `127.0.0.1` (the test seam of
//! `super::net`), the loopback step against the poll client's TLS test server with a CA made at
//! test time. The provider is "Acme" and declares one host.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use bsp_model::time::TimeSpan;

use super::*;
use crate::poll::{ca, recording_server};

/// What stands in for a credential, a match id and a file's content: no text the machinery
/// makes may hold it.
const MARKER: &str = "s3cr3t-Marker-7781";
const HOST: &str = "data.acme.example";

fn def(loopback_root: Option<&'static str>) -> &'static ReportDef {
    Box::leak(Box::new(ReportDef {
        provider: "Acme",
        hosts: &[HOST],
        file: &[],
        loopback_root,
        on_by_default: true,
        holds: TimeSpan::from_secs(3600),
        anchor_lag: TimeSpan::ZERO,
    }))
}

/// The same provider when it declares `file` as the one it reads.
fn reading(file: &[&'static str], def: &ReportDef) -> &'static ReportDef {
    Box::leak(Box::new(ReportDef { file: Vec::leak(file.to_vec()), ..*def }))
}

/// The I/O of a provider without a loopback step, its HTTPS step dialling `port` on loopback.
fn machinery(port: u16) -> Machinery {
    Machinery::with(def(None), None, Some(Internet::to_loopback(port)))
}

/// A folder of this test below the system's temp folder, removed at the end.
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("bsp-report-{}-{name}", std::process::id()));
        let _stale = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, parts: &[&str], content: &[u8]) {
        let file = parts.iter().fold(self.0.clone(), |file, part| file.join(part));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

/// A plain HTTP server on loopback: each connection gets the next of `responses` after its
/// request's head, which is handed over, and is closed.
fn http_server(responses: Vec<Vec<u8>>) -> (u16, Receiver<String>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (heads, read) = mpsc::channel();
    thread::spawn(move || {
        for response in responses {
            let Ok((mut socket, _)) = listener.accept() else { return };
            let mut request = Vec::new();
            let mut chunk = [0_u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match socket.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&chunk[..n]),
                }
            }
            let _receiver_gone = heads.send(String::from_utf8_lossy(&request).into_owned());
            // The client hangs up on a body past its cap.
            let _client_gone = socket.write_all(&response).and_then(|()| socket.flush());
        }
    });
    (port, read)
}

fn response(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

/// A loopback port that hangs up on its one client, so the client gets no answer. The loopback
/// step refuses port 0, and a closed port refuses only after Windows asked it for two seconds.
fn hanging_up() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || drop(listener.accept()));
    port
}

/// A listener nobody may dial, and whether anybody did.
struct Untouched(TcpListener);

impl Untouched {
    fn new() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        Self(listener)
    }

    fn port(&self) -> u16 {
        self.0.local_addr().unwrap().port()
    }

    fn dialled(&self) -> bool {
        self.0.accept().is_ok()
    }
}

fn failed(result: Result<impl Sized, ReportError>) -> String {
    match result {
        Err(ReportError::Failed(words)) => words,
        Err(other) => panic!("failed otherwise: {other:?}"),
        Ok(_) => panic!("did not fail"),
    }
}

/// The PEM of a certificate's DER.
fn pem(der: &[u8]) -> &'static str {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut base64 = String::new();
    for chunk in der.chunks(3) {
        let bits = chunk.iter().fold(0_u32, |bits, byte| bits << 8 | u32::from(*byte))
            << (8 * (3 - chunk.len()));
        for sextet in 0..4 {
            let index = (bits >> (18 - 6 * sextet)) & 63;
            let filled = sextet <= chunk.len();
            base64.push(if filled { char::from(ALPHABET[index as usize]) } else { '=' });
        }
    }
    let lines: Vec<&str> =
        base64.as_bytes().chunks(64).map(|line| std::str::from_utf8(line).unwrap()).collect();
    let text =
        format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", lines.join("\n"));
    text.leak()
}

#[test]
fn file_paths_url_paths_and_headers_are_checked() {
    let long = "a".repeat(MAX_URL_PATH);
    let nine = ["a"; MAX_PATH_PARTS + 1];
    let paths: [(&[&str], bool); 14] = [
        (&["Acme", "Config", "lockfile"], true),
        (&["Acme Games", "a.b", "file.txt"], true),
        (&[], false),
        (&nine, false),
        (&["Acme", ""], false),
        (&["Acme", ".."], false),
        (&["Acme", "."], false),
        (&["Acme", "a/b"], false),
        (&["Acme", r"a\b"], false),
        (&["C:", "Windows"], false),
        (&["Acme", "file:stream"], false),
        (&["Acme", "file "], false),
        (&["Acme", "*"], false),
        (&["Acme", "a\nb"], false),
    ];
    for (parts, fits) in paths {
        assert_eq!(check_file_path(parts).is_ok(), fits, "{parts:?}");
    }

    let exact = format!("/{}", &long[1..]);
    let urls = [
        ("/match-details/v1/matches/1f0c", true),
        ("/a?b=c&d=%20", true),
        (exact.as_str(), true),
        ("", false),
        ("match", false),
        ("/a b", false),
        ("/a\r\nHost: evil", false),
        ("/\u{e4}", false),
    ];
    for (path, fits) in urls {
        assert_eq!(check_url_path(path).is_ok(), fits, "{path:?}");
    }
    assert!(check_url_path(&format!("/{long}")).is_err(), "one byte past the cap");

    let big = "v".repeat(MAX_HEADER_VALUE);
    let headers = [
        ("Authorization", "Bearer abc.def", true),
        ("X-Acme-Token", big.as_str(), true),
        ("", "v", false),
        ("X Token", "v", false),
        ("X-Token:", "v", false),
        ("X-Token", "a\r\nX-Other: b", false),
        ("X-Token", "a\tb", false),
        ("X-Token", "\u{e4}", false),
    ];
    for (name, value, fits) in headers {
        assert_eq!(check_header(name, value).is_ok(), fits, "{name:?}");
    }
    assert!(check_header("X-Token", &format!("{big}v")).is_err(), "one byte past the cap");
}

#[test]
fn a_host_the_game_does_not_declare_is_refused_before_any_socket() {
    let nobody = Untouched::new();
    let mut io = machinery(nobody.port());
    for host in ["evil.example", "DATA.ACME.EXAMPLE", "data.acme.example.", "127.0.0.1", ""] {
        let words = failed(io.get(host, "/match", &[]));
        assert_eq!(words, "Acme's match data could not be asked for", "{host:?}");
    }
    assert_eq!(io.take_notes(), ["refused a host the game does not declare"; 5]);
    let nine: [_; MAX_HEADERS + 1] = std::array::from_fn(|_| ("X-A", HeaderValue::Plain("v")));
    failed(io.get(HOST, "no-slash", &[]));
    failed(io.get(HOST, "/match", &nine));
    failed(io.get(HOST, "/match", &[("X-A", HeaderValue::Plain("a\nb"))]));
    let secret = Secret::new("v".to_owned());
    failed(io.loopback_get(0, "/entitlements", ("Authorization", &secret)));
    failed(io.loopback_get(nobody.port(), "/entitlements", ("Authorization", &secret)));
    assert_eq!(
        io.take_notes().last().unwrap(),
        "refused a loopback call of a provider without a pinned root"
    );
    assert!(!nobody.dialled(), "every refusal came before a socket");
}

#[test]
fn the_declared_file_is_read_whole_a_long_or_missing_one_fails_and_no_other_is_opened() {
    let dir = TempDir::new("files");
    dir.write(&["Acme", "Config", "lockfile"], b"name:1:2:pw:https");
    dir.write(&["Acme", "long"], &vec![b'a'; usize::try_from(MAX_FILE).unwrap() + 1]);
    dir.write(&["Acme", "full"], &vec![b'a'; usize::try_from(MAX_FILE).unwrap()]);
    dir.write(&["Acme", "binary"], &[0xff, 0xfe, 0x00]);
    let root = ReportRoot::LocalAppData;
    let declares = |file: &[&'static str]| {
        Machinery::with(reading(file, def(None)), Some(dir.0.clone()), None)
    };
    let mut io = declares(&["Acme", "Config", "lockfile"]);
    assert_eq!(io.read_file(root, &["Acme", "Config", "lockfile"]).unwrap(), "name:1:2:pw:https");
    let full = declares(&["Acme", "full"]).read_file(root, &["Acme", "full"]).unwrap();
    assert_eq!(full.len() as u64, MAX_FILE);
    let unread = [
        ("long", "a file is too long"),
        ("binary", "a file is no UTF-8 text"),
        ("missing", "a file did not open or read ("),
    ];
    for (name, note) in unread {
        let mut io = declares(&["Acme", name]);
        assert_eq!(failed(io.read_file(root, &["Acme", name])), "A file of Acme did not read");
        assert!(io.take_notes()[0].starts_with(note), "{name}");
    }
    let refused = [
        (&["Acme", "full"][..], "refused a file the game does not declare"),
        (&["Acme", "Config"], "refused a file the game does not declare"),
        (&["..", "Acme"], "refused a file path that is not plain names"),
    ];
    for (path, note) in refused {
        let words = failed(io.read_file(root, path));
        assert_eq!(words, "Acme's match data could not be asked for");
        assert_eq!(io.take_notes(), [note]);
    }

    let mut rootless = Machinery::with(reading(&["Acme"], def(None)), None, None);
    assert_eq!(failed(rootless.read_file(root, &["Acme"])), "A file of Acme did not read");
}

#[test]
fn the_https_step_returns_the_status_the_wait_and_the_body_and_follows_no_redirect() {
    let elsewhere = Untouched::new();
    let moved = format!("Location: http://127.0.0.1:{}/elsewhere\r\n", elsewhere.port());
    let (port, heads) = http_server(vec![
        response("200 OK", "", b"{\"kills\":[]}"),
        response("429 Too Many Requests", "Retry-After: 7\r\n", b"slow down"),
        response("404 Not Found", "Retry-After: soon\r\n", b""),
        response("302 Found", &moved, b""),
    ]);
    let mut io = machinery(port);
    let secret = Secret::new("abc.def".to_owned());
    let headers = [
        ("X-Acme-Token", HeaderValue::Secret(&secret)),
        ("X-Acme-Platform", HeaderValue::Plain("pc")),
    ];
    let found = io.get(HOST, "/matches/1f0c", &headers).unwrap();
    assert_eq!((found.status, found.retry_after), (200, None));
    assert_eq!(found.body, b"{\"kills\":[]}");
    let head = heads.recv().unwrap().to_ascii_lowercase();
    assert!(head.starts_with("get /matches/1f0c http/1.1\r\n"), "{head}");
    assert!(head.contains("\r\nx-acme-token: abc.def\r\n"), "{head}");
    assert!(head.contains("\r\nx-acme-platform: pc\r\n"), "{head}");
    assert!(head.contains("\r\nuser-agent: backspin\r\n"), "{head}");

    let busy = io.get(HOST, "/matches/1f0c", &[]).unwrap();
    assert_eq!(
        (busy.status, busy.retry_after, busy.body.as_slice()),
        (429, Some(7), &b"slow down"[..])
    );
    let missing = io.get(HOST, "/matches/1f0c", &[]).unwrap();
    assert_eq!((missing.status, missing.retry_after), (404, None), "a wait that is no number");
    let redirect = io.get(HOST, "/matches/1f0c", &[]).unwrap();
    assert_eq!(redirect.status, 302, "the redirect is the answer");
    assert!(!elsewhere.dialled(), "and nobody follows it");
    assert_eq!(io.take_notes(), Vec::<String>::new());
}

#[test]
fn a_body_past_the_cap_a_broken_answer_and_no_server_fail_the_step() {
    let long = vec![b'a'; usize::try_from(net::MAX_BODY).unwrap() + 1];
    let (port, _heads) =
        http_server(vec![response("200 OK", "", &long), b"not http at all\r\n\r\n".to_vec()]);
    let mut io = machinery(port);
    assert_eq!(failed(io.get(HOST, "/match", &[])), "Acme's answer did not read");
    assert_eq!(failed(io.get(HOST, "/match", &[])), "Acme's answer did not read");
    assert_eq!(io.take_notes(), ["https: an answer outside our limits"; 2]);

    // No server. Port 0 is no port a server can have, so the system fails the connect at once; a
    // closed port is asked again for two seconds before Windows reports the refusal.
    let mut io = machinery(0);
    assert_eq!(failed(io.get(HOST, "/match", &[])), "No connection to Acme");
    assert_eq!(io.take_notes(), ["https: no connection"]);
}

#[test]
fn the_loopback_step_sends_its_header_to_the_pinned_api_and_names_what_failed() {
    const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n{\"t\":\"x\"}";
    const DENIED: &[u8] = b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n";
    const BROKEN: &[u8] = b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n";
    let root = ca("Acme Root");
    let mut io = Machinery::with(def(Some(pem(root.der.as_ref()))), None, None);
    let secret = Secret::new("Basic cmlvdDpwdw==".to_owned());
    let header = ("Authorization", &secret);

    let (port, heads) = recording_server(&root, vec![OK]);
    assert_eq!(io.loopback_get(port, "/entitlements/v1/token", header).unwrap(), b"{\"t\":\"x\"}");
    let head = heads.recv().unwrap();
    assert!(head.starts_with("GET /entitlements/v1/token HTTP/1.1\r\n"), "{head}");
    assert!(head.contains("\r\nAuthorization: Basic cmlvdDpwdw==\r\n"), "{head}");

    let (port, _heads) = recording_server(&root, vec![DENIED]);
    assert_eq!(io.loopback_get(port, "/entitlements/v1/token", header), Err(ReportError::Denied));
    let (port, _heads) = recording_server(&root, vec![BROKEN]);
    let words = failed(io.loopback_get(port, "/entitlements/v1/token", header));
    assert_eq!(words, "Acme's local API did not answer the request");

    // An API whose certificate another root signed: observed, named, and its reason noted.
    let (port, _heads) = recording_server(&ca("Another Root"), vec![OK]);
    let words = failed(io.loopback_get(port, "/entitlements/v1/token", header));
    assert_eq!(words, "The local API's certificate is not the pinned one");
    let words = failed(io.loopback_get(hanging_up(), "/entitlements/v1/token", header));
    assert_eq!(words, "Acme's local API does not answer");
    let notes = io.take_notes();
    assert_eq!(notes[0], "loopback: status 500");
    assert!(
        notes[1].starts_with("loopback: TLS: ") && notes[1].contains("UnknownIssuer"),
        "{}",
        notes[1]
    );
    assert_eq!(notes[2], "loopback: no answer");
}

/// Regression-prone (module `io`, Texts): the marker stands in every place a secret, an id or a
/// file's content can be, and every failure the machinery can produce is searched for it.
#[test]
fn no_text_the_machinery_makes_holds_the_marker_over_every_failure_path() {
    const MARKED: &[u8] =
        b"HTTP/1.1 500 s3cr3t-Marker-7781\r\nContent-Length: 18\r\n\r\ns3cr3t-Marker-7781";
    const TORN: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\ns3cr3t-Marker-7781";
    let root = ca("Acme Root");
    let dir = TempDir::new("marker");
    dir.write(&[MARKER], &[0xff, b's', b'3']);
    dir.write(&["long"], MARKER.repeat(8 << 10).as_bytes());
    let secret = Secret::new(MARKER.to_owned());
    let broken = Secret::new(format!("{MARKER}\r\nX-Other: {MARKER}"));
    let path = format!("/matches/{MARKER}");
    let marked_host = format!("{MARKER}.example");
    let body = MARKER.repeat(64).into_bytes();
    let long = MARKER.as_bytes().repeat(usize::try_from(net::MAX_BODY).unwrap() / MARKER.len() + 1);
    let moved = format!("Location: http://127.0.0.1:1/{MARKER}\r\n");
    let garbage = format!("{MARKER} is no HTTP\r\n\r\n").into_bytes();
    let (http, _heads) = http_server(vec![response("200 OK", "", &long), garbage]);
    let pinned = pem(root.der.as_ref());
    let mut io =
        Machinery::with(def(Some(pinned)), Some(dir.0.clone()), Some(Internet::to_loopback(http)));
    let local = ReportRoot::LocalAppData;
    let header = ("Authorization", &secret);
    let headers = [("X-Acme-Token", HeaderValue::Secret(&secret))];
    let mut texts = Vec::new();
    let mut keep = |result: Result<(), ReportError>| {
        let error = result.expect_err("every step here fails");
        texts.push(format!("{error:?}"));
    };

    // The file step: not UTF-8, too long, missing, a refused path, one nobody declared.
    let mut notes = Vec::new();
    for file in [&[MARKER][..], &["long"], &["missing", MARKER], &["..", MARKER]] {
        let mut io = Machinery::with(reading(file, def(None)), Some(dir.0.clone()), None);
        keep(io.read_file(local, file).map(drop));
        notes.extend(io.take_notes());
    }
    keep(io.read_file(local, &[MARKER]).map(drop));
    // The loopback step: a refused header and path, a status, a torn body, another root, nobody.
    keep(io.loopback_get(1, &path, ("Authorization", &broken)).map(drop));
    keep(io.loopback_get(1, &format!("{path} x"), header).map(drop));
    let (port, _heads) = recording_server(&root, vec![MARKED]);
    keep(io.loopback_get(port, &path, header).map(drop));
    let (port, _heads) = recording_server(&root, vec![TORN]);
    keep(io.loopback_get(port, &path, header).map(drop));
    let (port, _heads) = recording_server(&ca(MARKER), vec![MARKED]);
    keep(io.loopback_get(port, &path, header).map(drop));
    keep(io.loopback_get(hanging_up(), &path, header).map(drop));
    // The HTTPS step: a host, a path and a header refused, a body past the cap, no HTTP, nobody.
    keep(io.get(&marked_host, &path, &headers).map(drop));
    keep(io.get(HOST, &format!("{path} x"), &headers).map(drop));
    keep(io.get(HOST, &path, &[("X-Acme-Token", HeaderValue::Secret(&broken))]).map(drop));
    keep(io.get(HOST, &path, &headers).map(drop));
    keep(io.get(HOST, &path, &headers).map(drop));
    // Port 0: a connect that fails at once (`a_body_past_the_cap_...`).
    let nobodys = reading(&[MARKER], def(None));
    let mut nobody = Machinery::with(nobodys, None, Some(Internet::to_loopback(0)));
    keep(nobody.get(HOST, &path, &headers).map(drop));
    keep(nobody.loopback_get(1, &path, header).map(drop));
    keep(nobody.read_file(local, &[MARKER]).map(drop));

    // An answer is no failure, and its `Debug` shows neither its body nor a header's value.
    let (port, _heads) = http_server(vec![response("403 Forbidden", &moved, &body)]);
    let mut answering = machinery(port);
    let answer = answering.get(HOST, &path, &headers).expect("a status is an answer");
    assert_eq!((answer.status, answer.body.len()), (403, body.len()));
    texts.push(format!("{answer:?}"));
    texts.extend(notes);
    texts.extend(io.take_notes());
    texts.extend(nobody.take_notes());
    texts.extend(answering.take_notes());

    assert_eq!(texts.len(), 19 + 19 + 1, "each failure, its note, and the answer");
    for text in &texts {
        assert!(!text.contains(MARKER) && !text.contains("s3cr3t"), "{text}");
    }
}
