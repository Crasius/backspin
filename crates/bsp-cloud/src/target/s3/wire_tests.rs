//! The S3 target against a canned HTTP responder on loopback: what goes onto the wire, how
//! each answer is read, and that no key reaches an error, a `Debug` text or a log line.
//!
//! The responder answers each request with the next of its steps, whatever was asked, and
//! keeps what it received. The real protocol is the end-to-end check's (`tests/`).

use std::fmt::Write as _;
use std::io::{Cursor, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::settings::S3Target as S3Settings;
use bsp_model::time::TimeSpan;
use ureq::unversioned::transport::{Buffers, ConnectionDetails, Connector, NextTimeout, Transport};

use super::*;
use crate::http::connection::{self, Dial};
use crate::http::{PER_IO, Timeouts, agent_over};
use crate::pace::Pace;
use crate::transfer::test_support::{Bench, bytes};
use crate::transfer::{FileUpload, Lanes, Transfer, TransferError, Uploaded};
use crate::verify::{Md5, Verdict};

const KEY_ID: &str = "TESTKEYID0001";
const SECRET: &str = "test-secret/abc+0001";

enum Step {
    Answer(String),
    /// Reads the request, says so, and answers nothing until the client hangs up.
    Hold,
    /// Reads the request's head and closes the connection while its body is on its way: a
    /// line cut off in the middle of a part.
    Cut,
}

struct Canned {
    port: u16,
    seen: Arc<Mutex<Vec<String>>>,
    holding: Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl Canned {
    /// The requests received, once every step was used.
    fn requests(mut self) -> Vec<String> {
        self.thread.take().unwrap().join().unwrap();
        std::mem::take(&mut *self.seen.lock().unwrap())
    }
}

fn serve(steps: Vec<Step>) -> Canned {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (held, holding) = mpsc::channel();
    let thread = std::thread::spawn({
        let seen = Arc::clone(&seen);
        move || {
            let mut steps = steps.into_iter().peekable();
            while steps.peek().is_some() {
                let (mut stream, _) = listener.accept().unwrap();
                if matches!(steps.peek(), Some(Step::Cut)) {
                    steps.next();
                    if let Some(head) = read_head(&mut stream) {
                        seen.lock().unwrap().push(head);
                    }
                    // Unread bytes make the close a reset.
                    drop(stream);
                    continue;
                }
                while let Some(request) = read_request(&mut stream) {
                    seen.lock().unwrap().push(request);
                    match steps.next() {
                        Some(Step::Answer(answer)) => stream.write_all(answer.as_bytes()).unwrap(),
                        Some(Step::Cut) => unreachable!("a cut is taken before a request is read"),
                        Some(Step::Hold) => {
                            held.send(()).unwrap();
                            // Ends when the client closes the connection.
                            let _closed = stream.read_to_end(&mut Vec::new());
                            break;
                        }
                        None => break,
                    }
                    if steps.peek().is_none() {
                        break;
                    }
                }
            }
        }
    });
    Canned { port, seen, holding, thread: Some(thread) }
}

/// The head of one request, and whatever of its body came with it.
fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 4096];
    while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(read) if read > 0 => bytes.extend_from_slice(chunk.get(..read)?),
            _ => return None,
        }
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// One request, head and body; `None` when the client closed the connection.
fn read_request(stream: &mut TcpStream) -> Option<String> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 4096];
    let head_end = loop {
        if let Some(at) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break at + 4;
        }
        match stream.read(&mut chunk) {
            Ok(read) if read > 0 => bytes.extend_from_slice(chunk.get(..read)?),
            _ => return None,
        }
    };
    let head = String::from_utf8_lossy(bytes.get(..head_end)?).to_ascii_lowercase();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:")?.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while bytes.len() < head_end + length {
        match stream.read(&mut chunk) {
            Ok(read) if read > 0 => bytes.extend_from_slice(chunk.get(..read)?),
            _ => return None,
        }
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn answer(status: &str, headers: &[(&str, &str)], body: &str) -> Step {
    let mut text = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in headers {
        write!(text, "{name}: {value}\r\n").unwrap();
    }
    if !headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("content-length")) {
        write!(text, "Content-Length: {}\r\n", body.len()).unwrap();
    }
    Step::Answer(format!("{text}\r\n{body}"))
}

fn s3_error(status: &str, code: &str) -> Step {
    // The message echoes the keys and the signed string, as a careless service might.
    let body = format!(
        "<?xml version=\"1.0\"?><Error><Code>{code}</Code><Message>bad {KEY_ID} {SECRET}</Message>\
         <AWSAccessKeyId>{KEY_ID}</AWSAccessKeyId><StringToSign>{SECRET}</StringToSign></Error>"
    );
    answer(status, &[("Content-Type", "application/xml")], &body)
}

fn target_at(endpoint: &str, checksum: bool) -> Result<S3Target, TargetError> {
    dialling(endpoint, checksum, None)
}

/// A target at `endpoint` over [`Held`] connections with `held`.
fn dialling(
    endpoint: &str,
    checksum: bool,
    held: Option<Receiver<()>>,
) -> Result<S3Target, TargetError> {
    let place = S3Settings {
        endpoint: endpoint.to_owned(),
        bucket: "bucket".to_owned(),
        prefix: "/clips/".to_owned(),
        ..S3Settings::default()
    };
    let keys = S3Keys::new(KEY_ID.to_owned(), SECRET.to_owned()).unwrap();
    let held = Arc::new(Mutex::new(held));
    let agent = move || {
        let dial = Dial::default().chain(Held(Arc::clone(&held)));
        agent_over(dial, false, Timeouts::PRODUCT)
    };
    Ok(S3Target::new(&place, &keys, checksum)?.over(&crate::http::Lines::made(agent, LINES)))
}

/// The product's connections, whose reads and writes no timeout ends: on a loaded machine a real
/// one could. With a receiver, the first connection's wait for an answer runs into its timeout in
/// the moment the responder says that it holds the request ([`Step::Hold`]).
#[derive(Debug)]
struct Held(Arc<Mutex<Option<Receiver<()>>>>);

#[derive(Debug)]
struct Connection {
    inner: connection::Connection,
    held: Mutex<Option<Receiver<()>>>,
}

impl Connector<connection::Connection> for Held {
    type Out = Connection;

    fn connect(
        &self,
        _details: &ConnectionDetails<'_>,
        chained: Option<connection::Connection>,
    ) -> Result<Option<Connection>, ureq::Error> {
        let held = || Mutex::new(self.0.lock().unwrap().take());
        Ok(chained.map(|inner| Connection { inner, held: held() }))
    }
}

/// `timeout` without its bounds.
fn unbounded(timeout: NextTimeout) -> NextTimeout {
    NextTimeout { reason: timeout.reason, ..NextTimeout::default() }
}

impl Transport for Connection {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.inner.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.inner.transmit_output(amount, unbounded(timeout))
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        let Some(held) = self.held.get_mut().ok().and_then(Option::take) else {
            return self.inner.await_input(unbounded(timeout));
        };
        held.recv().map_err(|_responder_gone| ureq::Error::ConnectionFailed)?;
        let read = timeout.for_read();
        assert!(*read.after <= PER_IO, "the product bounds the read: {read:?}");
        Err(ureq::Error::Timeout(read.reason))
    }

    fn is_open(&mut self) -> bool {
        self.inner.is_open()
    }
}

fn target(canned: &Canned, checksum: bool) -> S3Target {
    target_at(&format!("http://127.0.0.1:{}", canned.port), checksum).unwrap()
}

fn session(upload_id: Option<&str>, checksum: bool) -> Session {
    Session {
        object: "clips/cs2/a.mp4".to_owned(),
        upload_id: upload_id.map(str::to_owned),
        held: Vec::new(),
        checksum,
        clip: None,
    }
}

fn send(
    target: &S3Target,
    session: &Session,
    number: u32,
    bytes: &[u8],
) -> Result<PieceDone, TargetError> {
    let mut body = Cursor::new(bytes);
    let piece = Piece {
        number,
        len: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        md5: Some(Md5::of(bytes)),
        crc64nvme: Some(crate::verify::Crc64Nvme::of(bytes)),
        body: &mut body,
    };
    target.send(session, piece)
}

fn remote(etag: Option<&str>) -> RemoteRef {
    RemoteRef { object: "clips/cs2/a.mp4".to_owned(), etag: etag.map(str::to_owned) }
}

fn has_header(request: &str, header: &str) -> bool {
    request.to_ascii_lowercase().lines().any(|line| line == header.to_ascii_lowercase())
}

#[test]
fn a_piece_goes_out_signed_with_its_length_its_md5_and_its_bytes() {
    let canned = serve(vec![
        answer("200 OK", &[("ETag", "\"one\"")], ""),
        answer("200 OK", &[("ETag", "\"two\"")], ""),
    ]);
    let target = target(&canned, true);
    let whole = send(&target, &session(None, false), 1, b"hello").unwrap();
    assert_eq!(
        (whole.etag.as_str(), whole.len, whole.md5),
        ("\"one\"", 5, Some(Md5::of(b"hello")))
    );
    let part = send(&target, &session(Some("up-1"), true), 3, b"part three").unwrap();
    assert_eq!(part.etag, "\"two\"");

    let requests = canned.requests();
    let [put, upload_part] = requests.as_slice() else { panic!("two requests: {requests:?}") };
    assert!(put.starts_with("PUT /bucket/clips/cs2/a.mp4?"), "{put}");
    assert!(put.ends_with("\r\n\r\nhello"), "the body is the piece");
    assert!(has_header(put, "content-length: 5"));
    assert!(has_header(put, &format!("content-md5: {}", Md5::of(b"hello").to_base64())));
    assert!(put.contains("X-Amz-SignedHeaders=content-md5%3Bhost"), "the MD5 is signed: {put}");
    assert!(!put.to_ascii_lowercase().contains("x-amz-checksum"), "no checksum unless asked");
    assert!(upload_part.contains("partNumber=3") && upload_part.contains("uploadId=up-1"));
    assert!(upload_part.to_ascii_lowercase().contains("\r\nx-amz-checksum-crc64nvme: "));
    for request in &requests {
        assert!(
            request.contains("X-Amz-Signature=") && !request.contains(SECRET),
            "signed, no key"
        );
        assert!(!request.to_ascii_lowercase().contains("\r\nauthorization:"));
    }
}

#[test]
fn a_resume_a_stat_and_a_ranged_read_are_read_as_what_they_mean() {
    let list = "<ListPartsResult><IsTruncated>false</IsTruncated>\
        <Part><PartNumber>1</PartNumber><ETag>&quot;p1&quot;</ETag><Size>1000</Size></Part>\
        <Part><PartNumber>2</PartNumber><ETag>&quot;p2&quot;</ETag><Size>500</Size></Part>\
        </ListPartsResult>";
    let crc = crate::verify::crc64_to_base64(77);
    let of_object =
        [("Content-Length", "3500"), ("ETag", "\"abc-4\""), (CHECKSUM_HEADER, crc.as_str())];
    let canned = serve(vec![
        answer("200 OK", &[], list),
        s3_error("404 Not Found", "NoSuchUpload"),
        answer("200 OK", &of_object, ""),
        answer("206 Partial Content", &[("Content-Range", "bytes 100-109/3500")], "0123456789"),
        s3_error("412 Precondition Failed", "PreconditionFailed"),
        s3_error("416 Requested Range Not Satisfiable", "InvalidRange"),
        answer("200 OK", &[], "the whole object"),
    ]);
    let target = target(&canned, true);
    let plan = ObjectPlan {
        name: "cs2/a.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(3500),
        part_size: ByteSize::from_bytes(1000),
        checksum: true,
        clip: None,
    };
    let resume = Resume { upload_id: "up-1".to_owned() };

    let resumed = target.begin(&plan, Some(&resume)).unwrap();
    let parts: Vec<(u32, u64, &str)> =
        resumed.held.iter().map(|piece| (piece.number, piece.len, piece.etag.as_str())).collect();
    assert_eq!(parts, [(1, 1000, "\"p1\""), (2, 500, "\"p2\"")]);
    assert_eq!(resumed.object, "clips/cs2/a.mp4", "the prefix without its slashes");
    assert_eq!(target.begin(&plan, Some(&resume)).unwrap_err().problem, Problem::Missing);

    let stat = target.stat(&remote(None)).unwrap();
    let reported = (stat.size.as_bytes(), stat.etag.as_str(), stat.crc64nvme);
    assert_eq!(reported, (3500, "\"abc-4\"", Some(77)));

    let mut into = [0_u8; 10];
    let range = ByteRange { start: 100, len: 10 };
    assert_eq!(target.read(&remote(Some("\"abc-4\"")), range, &mut into).unwrap(), 10);
    assert_eq!(&into, b"0123456789");
    let replaced = target.read(&remote(Some("\"abc-4\"")), range, &mut into).unwrap_err();
    assert_eq!(replaced.problem, Problem::Replaced);
    assert_eq!(target.read(&remote(None), range, &mut into).unwrap(), 0, "past the end");
    let no_ranges = target.read(&remote(None), range, &mut into).unwrap_err();
    assert_eq!(no_ranges.problem, Problem::Unsupported, "200 to a ranged read");

    let requests = canned.requests();
    assert_eq!(requests.len(), 7, "one request per call");
    let request = |at: usize| &requests[at];
    assert!(request(0).starts_with("GET /bucket/clips/cs2/a.mp4?"), "{}", request(0));
    assert!(request(0).contains("uploadId=up-1"));
    assert!(request(2).starts_with("HEAD "), "{}", request(2));
    assert!(has_header(request(2), "x-amz-checksum-mode: enabled"));
    assert!(has_header(request(3), "range: bytes=100-109"));
    assert!(has_header(request(3), "if-match: \"abc-4\""));
    assert!(!request(5).to_ascii_lowercase().contains("if-match"), "no ETag, no condition");
}

#[test]
fn the_unfinished_uploads_are_listed_page_by_page_under_the_prefix_or_by_object() {
    let uploads = |truncated: &str, extra: &str| {
        format!(
            "<ListMultipartUploadsResult><IsTruncated>{truncated}</IsTruncated>{extra}\
             <Upload><Key>clips/cs2/a.mp4</Key><UploadId>id-{truncated}</UploadId></Upload>\
             <Upload><Key>clips/cs2/a.mp4.bak</Key><UploadId>other</UploadId></Upload>\
             </ListMultipartUploadsResult>"
        )
    };
    let markers = "<NextKeyMarker>clips/cs2/a.mp4</NextKeyMarker>\
        <NextUploadIdMarker>id-true</NextUploadIdMarker>";
    let canned = serve(vec![
        answer("200 OK", &[], &uploads("true", markers)),
        answer("200 OK", &[], &uploads("false", "")),
        answer("200 OK", &[], &uploads("false", "")),
    ]);
    let target = target(&canned, false);
    let ids = |uploads: &[Unfinished]| -> Vec<String> {
        uploads.iter().filter_map(|upload| upload.session.upload_id.clone()).collect()
    };
    let under_root = target.unfinished(None).unwrap();
    assert_eq!(ids(&under_root), ["id-true", "other", "id-false", "other"], "both pages");
    // A prefix matches longer names too; an object's uploads are the ones of its own name.
    let of_object = target.unfinished(Some("cs2/a.mp4")).unwrap();
    assert_eq!(ids(&of_object), ["id-false"]);

    let requests = canned.requests();
    let request = |at: usize| &requests[at];
    let bucket = request(0).starts_with("GET /bucket/?") || request(0).starts_with("GET /bucket?");
    assert!(bucket, "{}", request(0));
    assert!(request(0).contains("uploads=") && request(0).contains("prefix=clips%2F&"));
    assert!(request(1).contains("key-marker=clips%2Fcs2%2Fa.mp4"));
    assert!(request(1).contains("upload-id-marker=id-true"));
    assert!(request(2).contains("prefix=clips%2Fcs2%2Fa.mp4&"), "{}", request(2));
}

/// Every page under the target's folder; names come with their entities resolved, and an answer
/// that is no listing is told.
#[test]
fn the_objects_are_listed_page_by_page_under_the_prefix() {
    let page = |name: &str, rest: &str| {
        let body = format!(
            "<ListBucketResult><Contents><Key>clips/cs2/{name}</Key>\
             <LastModified>2026-11-06T21:30:15.000Z</LastModified>\
             <ETag>&quot;abc-4&quot;</ETag><Size>3500</Size></Contents>{rest}</ListBucketResult>"
        );
        answer("200 OK", &[], &body)
    };
    let more = "<IsTruncated>true</IsTruncated>\
        <NextContinuationToken>a+b/c=</NextContinuationToken>";
    let canned = serve(vec![
        page("a &amp; b.mp4", more),
        page("c.mp4", "<IsTruncated>false</IsTruncated>"),
        answer("200 OK", &[], "<html></html>"),
    ]);
    let target = target(&canned, false);
    let listed = target.objects().unwrap();
    let names: Vec<_> = listed.iter().map(|listed| &*listed.object).collect();
    assert_eq!(names, ["clips/cs2/a & b.mp4", "clips/cs2/c.mp4"]);
    assert_eq!((listed[0].size.as_bytes(), &*listed[0].etag), (3500, "\"abc-4\""));
    assert_eq!(target.objects().unwrap_err().problem, Problem::Unsupported);

    let requests = canned.requests();
    assert!(requests[0].contains("list-type=2") && requests[0].contains("prefix=clips%2F"));
    assert!(requests[1].contains("continuation-token=a%2Bb%2Fc%3D"), "{}", requests[1]);
}

#[test]
fn a_finish_and_every_failure_are_read_as_what_they_mean() {
    let done = "<CompleteMultipartUploadResult><ETag>&quot;abc-2&quot;</ETag>\
        </CompleteMultipartUploadResult>";
    let canned = serve(vec![
        answer("200 OK", &[], done),
        answer("200 OK", &[], "<Error><Code>InternalError</Code></Error>"),
        answer("503 Slow Down", &[("Retry-After", "7")], ""),
        answer("301 Moved Permanently", &[("Location", "http://127.0.0.1:9/elsewhere")], ""),
        answer("204 No Content", &[], ""),
    ]);
    let target = target(&canned, true);
    let pieces = [1, 2].map(|number| PieceDone {
        number,
        len: 1000,
        md5: Some(Md5::of(b"x")),
        etag: format!("\"p{number}\""),
        crc64nvme: Some(u64::from(number)),
    });
    let session = session(Some("up-1"), true);
    let finished = target.finish(&session, &pieces, Some(77)).unwrap();
    assert_eq!(finished.etag.as_deref(), Some("\"abc-2\""));
    let late = target.finish(&session, &pieces, Some(77)).unwrap_err();
    assert_eq!(late.problem, Problem::Busy, "200 with an error in the body");

    let busy = target.stat(&remote(None)).unwrap_err();
    assert_eq!((busy.problem, busy.retry_after), (Problem::Busy, Some(TimeSpan::from_secs(7))));
    let moved = target.stat(&remote(None)).unwrap_err();
    assert_eq!(moved.problem, Problem::NoBucket, "a redirect is an answer, not a place to go");
    target.abort(&session).unwrap();

    let requests = canned.requests();
    assert_eq!(requests.len(), 5, "one request per call, none after the redirect");
    let request = |at: usize| &requests[at];
    assert!(request(0).starts_with("POST "), "{}", request(0));
    let part = "<Part><PartNumber>2</PartNumber><ETag>&quot;p2&quot;</ETag>\
        <ChecksumCRC64NVME>AAAAAAAAAAI=</ChecksumCRC64NVME></Part>";
    assert!(request(0).contains(part), "{}", request(0));
    let whole = crate::verify::crc64_to_base64(77);
    assert!(has_header(request(0), &format!("{CHECKSUM_HEADER}: {whole}")));
    assert!(request(4).starts_with("DELETE ") && request(4).contains("uploadId=up-1"));
}

/// Collects what the tracing macros write while it is the thread's subscriber.
#[derive(Clone, Default)]
struct LogLines(Arc<Mutex<Vec<u8>>>);

impl Write for LogLines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn no_key_reaches_an_error_a_debug_text_or_a_log_line() {
    let lines = LogLines::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer({
            let lines = lines.clone();
            move || lines.clone()
        })
        .finish();
    let mut texts = Vec::new();
    tracing::subscriber::with_default(subscriber, || {
        let canned = serve(vec![
            s3_error("404 Not Found", "NoSuchKey"),
            s3_error("403 Forbidden", "SignatureDoesNotMatch"),
            s3_error("403 Forbidden", "InvalidAccessKeyId"),
            s3_error("400 Bad Request", KEY_ID),
            answer("500 Oops", &[], &format!("{SECRET} {KEY_ID}")),
        ]);
        let target = target(&canned, true);
        texts.push(format!("{target:?}"));
        // A log call's interest is decided once, on the thread that reaches it first, and a
        // test beside this one has no subscriber. One failure makes sure the call is known,
        // then the interest is decided again on this thread.
        let warm_up = target.stat(&remote(None)).unwrap_err();
        assert_eq!(warm_up.problem, Problem::Missing);
        tracing::callsite::rebuild_interest_cache();
        let failures = [
            send(&target, &session(None, true), 1, b"hello").unwrap_err(),
            target.stat(&remote(None)).unwrap_err(),
            target.unfinished(Some("cs2/a.mp4")).unwrap_err(),
            target.abort(&session(Some("up-1"), false)).unwrap_err(),
        ];
        assert_eq!(failures.first().unwrap().problem, Problem::KeysRefused);
        texts.extend(failures.iter().flat_map(|error| [format!("{error}"), format!("{error:?}")]));
        drop(canned.requests());

        // A failure before any answer. Port 0 is no port a server can have, so the system fails
        // the connect at once; a closed port is asked again for two seconds before Windows
        // reports the refusal, and a freed one can be taken by the connect's own end.
        let nowhere = target_at("http://127.0.0.1:0", true).unwrap();
        let unreachable = nowhere.stat(&remote(None)).unwrap_err();
        assert_eq!(unreachable.problem, Problem::Unreachable);
        texts.push(format!("{unreachable} {unreachable:?}"));
        // The text a service's code would put into an error is scrubbed of both keys.
        texts.push(target.wire.scrubbed(format!("code {KEY_ID} and {SECRET}").into()).source());
        assert_eq!(texts.last().unwrap(), "code [key] and [key]");
    });
    let logged = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
    assert!(logged.contains("failed"), "the failures were logged: {logged}");
    texts.push(logged);
    for text in &texts {
        assert!(!text.contains(SECRET) && !text.contains(KEY_ID), "a key in: {text}");
        assert!(!text.contains("X-Amz-Signature") && !text.contains("X-Amz-Credential"), "{text}");
    }
}

#[test]
fn only_https_and_loopback_http_are_places_to_connect_to() {
    for refused in [
        "http://example.com",
        "http://localhost:9000",
        "http://192.168.1.10:9000",
        "ftp://example.com",
        "example.com",
        "https://user:pass@example.com",
        "https://example.com/?key=1",
        "",
    ] {
        let error = target_at(refused, false).unwrap_err();
        assert_eq!(error.problem, Problem::BadSetup, "{refused}");
    }
    for taken in ["https://s3.example.com", "http://127.0.0.1:9000", "http://[::1]:9000"] {
        assert!(target_at(taken, false).is_ok(), "{taken}");
    }
    // An https target refuses a plain URL even on the wire.
    let target = target_at("https://s3.example.com", false).unwrap();
    assert!(format!("{target:?}").contains("bucket"), "Debug names the bucket");
}

#[test]
fn hanging_up_fails_a_call_in_flight_at_once_and_later_calls_connect_anew() {
    let canned = serve(vec![
        Step::Hold,
        answer("200 OK", &[("ETag", "\"x\""), ("Content-Length", "5")], ""),
    ]);
    let target = Arc::new(target(&canned, false));
    let blocked = std::thread::spawn({
        let target = Arc::clone(&target);
        move || target.stat(&remote(None))
    });
    canned.holding.recv().unwrap();
    target.hang_up();
    let failed = blocked.join().unwrap().unwrap_err();
    assert_eq!(failed.class(), crate::target::ErrorClass::Later, "{failed}");
    let stat = target.stat(&remote(None)).unwrap();
    assert_eq!(stat.size.as_bytes(), 5);
    assert_eq!(canned.requests().len(), 2);
}

fn versions(truncated: bool, entries: &[(&str, &str, &str)]) -> Step {
    let mut body = format!("<ListVersionsResult><IsTruncated>{truncated}</IsTruncated>");
    if truncated {
        body.push_str("<NextKeyMarker>clips/cs2/a.mp4</NextKeyMarker>");
        body.push_str("<NextVersionIdMarker>v1</NextVersionIdMarker>");
    }
    for (tag, key, id) in entries {
        write!(body, "<{tag}><Key>{key}</Key><VersionId>{id}</VersionId></{tag}>").unwrap();
    }
    body.push_str("</ListVersionsResult>");
    answer("200 OK", &[], &body)
}

#[test]
fn a_delete_removes_every_version_and_marker_of_the_name_and_no_other() {
    let canned = serve(vec![
        versions(
            true,
            &[("Version", "clips/cs2/a.mp4", "v1"), ("Version", "clips/cs2/a.mp4.bak", "other")],
        ),
        versions(false, &[("DeleteMarker", "clips/cs2/a.mp4", "v2")]),
        answer("204 No Content", &[], ""),
        answer("204 No Content", &[], ""),
    ]);
    target(&canned, false).delete(&remote(None)).unwrap();

    let requests = canned.requests();
    let request = |at: usize| &requests[at];
    assert_eq!(requests.len(), 4, "two pages, then one delete per version of the name");
    assert!(request(0).starts_with("GET /bucket"), "{}", request(0));
    assert!(request(0).contains("versions=") && request(0).contains("prefix=clips%2Fcs2%2Fa.mp4&"));
    assert!(request(1).contains("key-marker=clips%2Fcs2%2Fa.mp4&"), "{}", request(1));
    assert!(request(1).contains("version-id-marker=v1&"), "{}", request(1));
    for (at, id) in [(2, "versionId=v1&"), (3, "versionId=v2&")] {
        assert!(request(at).starts_with("DELETE /bucket/clips/cs2/a.mp4?"), "{}", request(at));
        assert!(request(at).contains(id), "{}", request(at));
    }
}

/// Two PCs on one bucket: what the other one put under the name after our object stays.
#[test]
fn a_delete_leaves_what_another_pc_put_in_the_objects_place() {
    let listed = |entries: &[(&str, &str)]| {
        let mut body = "<ListVersionsResult><IsTruncated>false</IsTruncated>".to_owned();
        for (id, etag) in entries {
            write!(
                body,
                "<Version><Key>clips/cs2/a.mp4</Key><VersionId>{id}</VersionId>\
                 <ETag>&quot;{etag}&quot;</ETag></Version>"
            )
            .unwrap();
        }
        body.push_str("<DeleteMarker><Key>clips/cs2/a.mp4</Key><VersionId>m</VersionId>");
        body.push_str("</DeleteMarker></ListVersionsResult>");
        answer("200 OK", &[], &body)
    };
    let gone = || answer("204 No Content", &[], "");
    let canned = serve(vec![
        // Ours is the newest: it goes with what it replaced and the marker.
        listed(&[("v3", "ours"), ("v2", "before")]),
        gone(),
        gone(),
        gone(),
        // Another PC wrote after us.
        listed(&[("v5", "theirs"), ("v4", "ours"), ("v2", "before")]),
        gone(),
        gone(),
        // Ours is no longer there.
        listed(&[("v5", "theirs")]),
        // A target that lists no versions.
        s3_error("501 Not Implemented", "NotImplemented"),
        answer("200 OK", &[("Content-Length", "10"), ("ETag", "\"theirs\"")], ""),
    ]);
    let target = target(&canned, false);
    let ours = remote(Some("\"ours\""));
    target.delete(&ours).unwrap();
    for _case in 0..3 {
        assert_eq!(target.delete(&ours).unwrap_err().problem, Problem::Replaced);
    }
    let requests = canned.requests();
    let deleted: Vec<_> = requests
        .iter()
        .filter(|request| request.starts_with("DELETE "))
        .filter_map(|request| request.split("versionId=").nth(1)?.split('&').next())
        .map(str::to_owned)
        .collect();
    assert_eq!(deleted, ["v3", "v2", "m", "v4", "v2"]);
    assert_eq!(requests.len(), 10);
}

#[test]
fn a_target_that_lists_no_versions_deletes_the_version_the_object_names_or_by_name() {
    let canned = serve(vec![
        // No such listing: the object names its version.
        s3_error("501 Not Implemented", "NotImplemented"),
        answer("200 OK", &[("Content-Length", "10"), ("x-amz-version-id", "v9")], ""),
        answer("204 No Content", &[], ""),
        // A bucket without versioning lists the id `null`: a delete by name.
        versions(false, &[("Version", "clips/cs2/a.mp4", "null")]),
        answer("204 No Content", &[], ""),
        // The key may not list, and the object is gone already: deleted.
        s3_error("403 Forbidden", "AccessDenied"),
        answer("404 Not Found", &[], ""),
        s3_error("404 Not Found", "NoSuchKey"),
        // Something that may pass is the delete's failure.
        s3_error("503 Service Unavailable", "SlowDown"),
    ]);
    let target = target(&canned, false);
    for _delete in 0..3 {
        target.delete(&remote(None)).unwrap();
    }
    assert_eq!(target.delete(&remote(None)).unwrap_err().problem, Problem::Busy);

    let requests = canned.requests();
    let request = |at: usize| &requests[at];
    assert!(request(1).starts_with("HEAD /bucket/clips/cs2/a.mp4?"), "{}", request(1));
    assert!(request(2).starts_with("DELETE ") && request(2).contains("versionId=v9&"));
    for by_name in [4, 7] {
        assert!(request(by_name).starts_with("DELETE /bucket/clips/cs2/a.mp4?"));
        assert!(!request(by_name).contains("versionId"), "{}", request(by_name));
    }
}

#[test]
fn the_connection_test_deletes_every_version_of_its_object() {
    let bytes = check::PROBE_BYTES;
    let etag = format!("\"{}\"", Md5::of(bytes));
    let crc = crate::verify::crc64_to_base64(crate::verify::Crc64Nvme::of(bytes));
    let range = std::str::from_utf8(&bytes[9..25]).unwrap();
    let len = bytes.len().to_string();
    let held = format!("bytes 9-24/{len}");
    let object = "clips/.backspin-connection-test";
    let begun = "<InitiateMultipartUploadResult><UploadId>up-1</UploadId>\
        </InitiateMultipartUploadResult>";
    let ended = "<CompleteMultipartUploadResult><ETag>&quot;e-1&quot;</ETag>\
        </CompleteMultipartUploadResult>";
    let written = || {
        let of_object =
            [("Content-Length", len.as_str()), ("ETag", &etag), (CHECKSUM_HEADER, &crc)];
        vec![
            answer("200 OK", &[("ETag", etag.as_str())], ""),
            answer(
                "206 Partial Content",
                &[("ETag", etag.as_str()), ("Content-Range", held.as_str())],
                range,
            ),
            answer("200 OK", &of_object, ""),
            // The same as an upload in parts, without a sum.
            answer("200 OK", &[], begun),
            answer("200 OK", &[("ETag", etag.as_str())], ""),
            answer("200 OK", &[], ended),
            answer("200 OK", &of_object, ""),
        ]
    };
    let mut steps = written();
    // This test's version and the marker an earlier delete by name left.
    steps.push(versions(false, &[("Version", object, "v2"), ("DeleteMarker", object, "v1")]));
    steps.extend([answer("204 No Content", &[], ""), answer("204 No Content", &[], "")]);
    // A key that may not delete a version.
    steps.extend(written());
    steps.push(versions(false, &[("Version", object, "v3")]));
    steps.push(s3_error("403 Forbidden", "AccessDenied"));
    let canned = serve(steps);
    let target = target(&canned, false);

    let proof = Proof::Checksum;
    assert_eq!(target.check().unwrap(), Probe { can_delete: true, stores_crc64nvme: true, proof });
    assert_eq!(target.check().unwrap(), Probe { can_delete: false, stores_crc64nvme: true, proof });
    let requests = canned.requests();
    assert_eq!(requests.len(), 19);
    for of_parts in &requests[3..7] {
        let is_asked = of_parts.to_ascii_lowercase().contains("x-amz-checksum-mode");
        assert_eq!(is_asked, of_parts.starts_with("HEAD "), "{of_parts}");
        assert!(!of_parts.to_ascii_lowercase().contains("content-md5"), "{of_parts}");
    }
    assert!(requests[8].contains("versionId=v2&") && requests[9].contains("versionId=v1&"));
    assert!(requests[18].starts_with("DELETE ") && requests[18].contains("versionId=v3&"));
}

#[test]
fn a_read_answered_with_another_etag_is_a_replaced_object() {
    let of_ten = |etag| {
        let held = [("ETag", etag), ("Content-Range", "bytes 100-109/3500")];
        answer("206 Partial Content", &held, "0123456789")
    };
    let canned = serve(vec![of_ten("\"new-4\""), of_ten("ABC-4"), of_ten("\"new-4\"")]);
    let target = target(&canned, false);
    let mut into = [0_u8; 10];
    let range = ByteRange { start: 100, len: 10 };
    // The service ignored `If-Match` and sent the bytes of what is there now.
    let replaced = target.read(&remote(Some("\"abc-4\"")), range, &mut into).unwrap_err();
    assert_eq!(replaced.problem, Problem::Replaced);
    assert_eq!(into, [0_u8; 10], "none of its bytes were handed out");
    assert_eq!(target.read(&remote(Some("\"abc-4\"")), range, &mut into).unwrap(), 10);
    assert_eq!(target.read(&remote(None), range, &mut into).unwrap(), 10, "no ETag, no check");
    assert_eq!(canned.requests().len(), 3);
}

#[test]
fn an_upload_in_parts_refused_with_its_checksum_begins_without_and_stays_without() {
    let begun = "<InitiateMultipartUploadResult><UploadId>up-2</UploadId>\
        </InitiateMultipartUploadResult>";
    let canned = serve(vec![
        s3_error("400 Bad Request", "InvalidArgument"),
        answer("200 OK", &[], begun),
        answer("200 OK", &[("ETag", "\"p1\"")], ""),
        answer("200 OK", &[("Content-Length", "3500"), ("ETag", "\"abc-4\"")], ""),
        answer("200 OK", &[], begun),
        s3_error("403 Forbidden", "AccessDenied"),
    ]);
    let target = target(&canned, true);
    let plan = ObjectPlan {
        name: "cs2/a.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(3500),
        part_size: ByteSize::from_bytes(1000),
        checksum: true,
        clip: None,
    };
    let session = target.begin(&plan, None).unwrap();
    assert_eq!((session.upload_id.as_deref(), session.checksum), (Some("up-2"), false));
    assert_eq!(send(&target, &session, 1, b"part").unwrap().crc64nvme, None);
    assert_eq!(target.stat(&remote(None)).unwrap().crc64nvme, None);
    assert!(!target.begin(&plan, None).unwrap().checksum, "the next upload asks without");
    // Refused keys are no "I do not know this header": the failure is the begin's.
    assert_eq!(target.begin(&plan, None).unwrap_err().problem, Problem::KeysRefused);

    let requests = canned.requests();
    assert_eq!(requests.len(), 6);
    assert!(has_header(&requests[0], "x-amz-checksum-algorithm: crc64nvme"));
    for (at, request) in requests.iter().enumerate().skip(1) {
        assert!(!request.to_ascii_lowercase().contains("x-amz-checksum"), "request {at}");
    }
}

/// Uploads `len` bench bytes as one piece through `target`, on the transfer bench's clock: its
/// back-off waits move the clock, not the test. The outcome and how many back-off waits there
/// were.
fn upload_through(target: &S3Target, len: usize) -> (Result<Uploaded, TransferError>, usize) {
    let bench = Bench::new("s3-wire");
    let video = bench.file("cs2/a.mp4", len);
    let pace = Pace::new(&bench.clock, &bench.wait);
    let transfer = Transfer {
        target,
        pace: &pace,
        progress: &bench.progress,
        part_size: ByteSize::from_bytes(u64::try_from(len).unwrap()),
        lanes: Arc::new(Lanes::new(1)),
        first: false,
    };
    let (id, journal) = (Bench::target_id(), bench.journal());
    let uploaded = transfer.upload_file(&FileUpload {
        clip: Bench::CLIP,
        target: &id,
        path: &video,
        name: "cs2/a.mp4",
        journal: &journal,
        checksum: false,
    });
    (uploaded, bench.wait.waits().len())
}

/// What the target answers for a piece of `len` bench bytes that arrived whole, and for the
/// `HEAD` that follows it.
fn piece_taken(len: usize) -> [Step; 2] {
    let etag = format!("\"{}\"", Md5::of(&bytes(len)));
    let size = len.to_string();
    [
        answer("200 OK", &[("ETag", etag.as_str())], ""),
        answer("200 OK", &[("ETag", etag.as_str()), ("Content-Length", size.as_str())], ""),
    ]
}

/// A part cut off while its bytes are on their way fails as a failure that may pass, goes
/// again after the back-off, and the upload completes (the "connection aborted" seen with B2).
#[test]
fn a_part_cut_off_on_its_way_goes_again_and_the_upload_completes() {
    // Larger than a socket's buffers, so the cut comes while the body is still being written.
    const LEN: usize = 8 << 20;
    let [taken, head] = piece_taken(LEN);
    let canned = serve(vec![Step::Cut, taken, head]);
    let (uploaded, waits) = upload_through(&target(&canned, false), LEN);
    assert_eq!(uploaded.unwrap().verdict, Verdict::Verified);
    assert_eq!(waits, 1, "one back-off after the cut");
    let requests = canned.requests();
    assert_eq!(requests.len(), 3, "the cut PUT, the PUT again and the HEAD");
    assert!(requests[0].starts_with("PUT ") && requests[1].starts_with("PUT "));
}

/// A part whose answer never comes times out instead of holding its lane forever, goes again,
/// and the upload completes.
#[test]
fn a_part_the_target_never_answers_times_out_goes_again_and_the_upload_completes() {
    const LEN: usize = 4000;
    let [taken, head] = piece_taken(LEN);
    let mut canned = serve(vec![Step::Hold, taken, head]);
    let holds = std::mem::replace(&mut canned.holding, mpsc::channel().1);
    let endpoint = format!("http://127.0.0.1:{}", canned.port);
    let target = dialling(&endpoint, false, Some(holds)).unwrap();
    let (uploaded, waits) = upload_through(&target, LEN);
    assert_eq!(uploaded.unwrap().verdict, Verdict::Verified);
    assert_eq!(waits, 1, "one back-off after the timeout");
    assert_eq!(canned.requests().len(), 3);
}
