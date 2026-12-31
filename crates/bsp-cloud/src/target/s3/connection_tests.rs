//! The connections of a bucket's jobs (`crate::http`, Connections) against a store on loopback:
//! kept over ranges, jobs and answers of every kind, hung up one job at a time, over TLS as the
//! product's are.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use rcgen::{CertificateParams, KeyPair};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ClientConfig, RootCertStore, ServerConfig};

use super::store::{Act, Reply, Store, Ways};
use super::*;
use crate::http::connection::{Dial, Trust};
use crate::http::{Timeouts, agent_over};
use crate::limit::Limits;
use crate::target::Cut;
use crate::transfer::test_support::bytes;
use crate::verify::Md5;

/// A server on this PC with a new certificate, and the certificate.
pub(super) fn server() -> (Arc<ServerConfig>, CertificateDer<'static>) {
    let key = KeyPair::generate().unwrap();
    let own = CertificateParams::new(vec!["127.0.0.1".to_owned()]).unwrap();
    let own = own.self_signed(&key).unwrap().der().clone();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let server = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![own.clone()], key)
        .unwrap();
    (Arc::new(server), own)
}

/// A client that trusts `certificate` alone.
pub(super) fn trusting(certificate: CertificateDer<'static>) -> Arc<ClientConfig> {
    let mut roots = RootCertStore::empty();
    roots.add(certificate).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let client = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(client)
}

/// The lines to a store whose certificate `client` trusts.
pub(super) fn lines_with(client: &Arc<ClientConfig>, most: usize) -> Lines {
    lines_held_to(client, most, &Limits::default())
}

/// The same under the user's `limits`.
pub(super) fn lines_held_to(client: &Arc<ClientConfig>, most: usize, limits: &Limits) -> Lines {
    let dial = Dial::new(Trust::Own(Arc::clone(client)), limits);
    Lines::made(move || agent_over(dial.clone(), false, Timeouts::PRODUCT), most)
}

/// The bucket at `endpoint` for one job over `lines`.
/// One to a place whose connection test found `proof`.
pub(super) fn job_at(endpoint: String, lines: &Lines, proof: Proof) -> S3Target {
    let place = S3Settings {
        endpoint,
        bucket: "bucket".to_owned(),
        prefix: "clips".to_owned(),
        ..S3Settings::default()
    };
    let keys = S3Keys::new("test-access".to_owned(), "test-secret-0001".to_owned()).unwrap();
    let target = S3Target::new(&place, &keys, proof == Proof::Checksum).unwrap();
    target.proving(proof).over(lines)
}

fn job(store: &Store, lines: &Lines) -> S3Target {
    job_at(store.endpoint(), lines, Proof::Ahead)
}

/// A store over TLS with one clip, the lines to it, and the clip.
fn store_with_a_clip() -> (Store, Lines, Vec<u8>, RemoteRef) {
    let (server, certificate) = server();
    let store = Store::over(Ways::Md5, Some(server), None);
    let clip = bytes((3 << 20) | 7);
    let etag = store.put("clips/a.mp4", clip.clone());
    let size = Some(ByteSize::from_bytes(u64::try_from(clip.len()).unwrap()));
    let remote = RemoteRef { etag: Some(etag), size, ..RemoteRef::named("clips/a.mp4".to_owned()) };
    (store, lines_with(&trusting(certificate), LINES), clip, remote)
}

fn read(target: &S3Target, remote: &RemoteRef, start: u64, len: u64) -> Vec<u8> {
    let mut into = vec![0; usize::try_from(len).unwrap()];
    let read = target.read(remote, ByteRange { start, len }, &mut into).unwrap();
    into.truncate(read);
    into
}

/// Regression: every range threw its connection away, because its answer was not read to its end.
#[test]
fn the_ranges_of_all_jobs_go_over_one_connection_which_is_resumed_once_it_is_gone() {
    let (store, lines, clip, remote) = store_with_a_clip();
    let first = job(&store, &lines);
    for at in 0..20 {
        let start = at * 100_000;
        let own = usize::try_from(start).unwrap();
        assert_eq!(read(&first, &remote, start, 65_536), clip[own..own + 65_536]);
    }
    // The end of the clip, and what is no range of it.
    let size = u64::try_from(clip.len()).unwrap();
    assert_eq!(read(&first, &remote, size - 10, 100), clip[clip.len() - 10..]);
    assert_eq!(read(&first, &remote, size, 100), [0; 0]);
    let gone = first.stat(&RemoteRef::named("clips/b.mp4".to_owned())).unwrap_err();
    assert_eq!(gone.problem, Problem::Missing);
    // The next job.
    let next = job(&store, &lines);
    drop(first);
    assert_eq!(read(&next, &remote, 0, size), clip);
    assert_eq!(store.connections(), (1, 0));
    lines.let_go();
    assert_eq!(read(&next, &remote, 0, 10), clip[..10]);
    assert_eq!(store.connections(), (2, 1), "a new connection, and no new session");
}

/// Every call of an upload in parts, one after another.
#[test]
fn an_upload_in_parts_begins_sends_and_ends_over_one_connection() {
    let (store, lines, clip, _) = store_with_a_clip();
    let target = job(&store, &lines);
    let plan = ObjectPlan {
        name: "b.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(20),
        part_size: ByteSize::from_bytes(10),
        checksum: false,
        over: None,
    };
    let session = target.begin(&plan, None).unwrap();
    let parts = [1_u32, 2].map(|number| {
        let mut body = &clip[..10];
        let piece = Piece {
            number,
            len: 10,
            md5: Some(Md5::of(body)),
            crc64nvme: None,
            body: &mut body,
            cut: None,
        };
        target.send(&session, piece).unwrap()
    });
    let remote = target.finish(&session, &parts, None).unwrap();
    assert_eq!(*store.object(&remote.object).unwrap(), [&clip[..10], &clip[..10]].concat());
    assert_eq!(store.connections(), (1, 0));
    assert_eq!(store.asked()[0].header("transfer-encoding"), None);
}

#[test]
fn a_body_goes_up_whole_over_tls_and_the_connection_serves_on() {
    let (store, lines, clip, _) = store_with_a_clip();
    let target = job(&store, &lines);
    let session = Session {
        object: "clips/b.mp4".to_owned(),
        upload_id: None,
        held: Vec::new(),
        checksum: false,
        over: None,
    };
    for _ in 0..2 {
        let len = u64::try_from(clip.len()).unwrap();
        let mut body = clip.as_slice();
        let md5 = Md5::of(&clip);
        let piece =
            Piece { number: 1, len, md5: Some(md5), crc64nvme: None, body: &mut body, cut: None };
        assert_eq!(target.send(&session, piece).unwrap().etag, format!("\"{md5}\""));
        assert_eq!(*store.object("clips/b.mp4").unwrap(), clip);
    }
    assert_eq!(store.connections(), (1, 0));
}

/// Regression: a job's stop closed the connections of everything that shared its target, so no
/// connection could be shared.
#[test]
fn a_job_that_is_hung_up_leaves_the_call_of_the_job_beside_it_alone() {
    let (store, lines, clip, remote) = store_with_a_clip();
    let (go, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    store.meets(move |asked| {
        // The one that is told to stop asks for the clip's beginning.
        if asked.header("range").is_some_and(|own| own.starts_with("bytes=0-")) {
            return Act::Hold;
        }
        gate.lock().unwrap().recv().unwrap();
        Act::Serve
    });
    let (stopped, goes_on) = (job(&store, &lines), job(&store, &lines));
    std::thread::scope(|scope| {
        let beside = scope.spawn(|| read(&goes_on, &remote, 100, 50));
        let held = scope.spawn(|| {
            let range = ByteRange { start: 0, len: 10 };
            stopped.read(&remote, range, &mut [0; 10]).unwrap_err()
        });
        store.until_held(1);
        stopped.hang_up();
        assert_eq!(held.join().unwrap().class(), crate::target::ErrorClass::Later);
        go.send(()).unwrap();
        assert_eq!(beside.join().unwrap(), clip[100..150]);
    });
}

/// What a server may answer to a range beside the plain case, and what is read of it.
#[test]
fn every_answer_that_holds_the_bytes_from_the_asked_place_on_is_read() {
    let (store, lines, clip, remote) = store_with_a_clip();
    let target = job(&store, &lines);
    let (end, whole) = (clip.len() as u64, clip.len());
    let answers = [
        ("a total it does not say", "206 Partial Content", "bytes 100-109/*", 100, 100..110, 10),
        ("fewer bytes at once", "206 Partial Content", "bytes 100-103/3145735", 100, 100..104, 4),
        ("the whole object", "200 OK", "", 0, 0..whole, 10),
    ];
    for (name, status, range, start, held, count) in answers {
        let (etag, bytes) = (remote.etag.clone().unwrap(), clip[held].to_vec());
        store.meets(move |_| {
            let reply = Reply::new(status).header("etag", etag.clone()).with(bytes.clone());
            Act::Answer(if range.is_empty() { reply } else { reply.header("content-range", range) })
        });
        let mut into = [0; 10];
        let read = target.read(&remote, ByteRange { start, len: 10 }, &mut into);
        assert_eq!(read.unwrap(), count, "{name}");
        let start = usize::try_from(start).unwrap();
        assert_eq!(into[..count], clip[start..start + count], "{name}");
    }
    store.meets(|_| Act::Serve);
    // The server's own answers at the object's end.
    let mut into = [0; 10];
    let read = target.read(&remote, ByteRange { start: end - 4, len: 10 }, &mut into);
    assert_eq!((read.unwrap(), &into[..4]), (4, &clip[whole - 4..]));
    assert_eq!(target.read(&remote, ByteRange { start: end, len: 10 }, &mut into).unwrap(), 0);
}

/// What a range brings as it comes, in rooms of 700 bytes.
#[derive(Default)]
struct Gathered {
    room: Vec<u8>,
    all: Vec<u8>,
    cut: Option<Cut>,
}

impl Sink for Gathered {
    fn cut(&self) -> Option<&Cut> {
        self.cut.as_ref()
    }

    fn room(&mut self) -> &mut [u8] {
        self.room.resize(700, 0);
        &mut self.room
    }

    fn came(&mut self, count: usize) -> std::io::Result<()> {
        self.all.extend_from_slice(&self.room[..count]);
        Ok(())
    }
}

/// A range that is handed on as it comes goes by the same rules as one that is read at once: what the
/// answer holds from the asked place on, no byte of another place, and no quiet end in the middle.
#[test]
fn a_range_handed_on_as_it_comes_holds_only_the_bytes_that_were_asked_for() {
    let (store, lines, clip, remote) = store_with_a_clip();
    let target = job(&store, &lines);
    let range = ByteRange { start: 100, len: 1_000_000 };
    let fetch = || {
        let mut into = Gathered::default();
        (target.fetch(&remote, range, &mut into), into.all)
    };
    for _ in 0..3 {
        assert_eq!(fetch(), (Ok(1_000_000), clip[100..1_000_100].to_vec()));
    }
    assert_eq!(store.connections(), (1, 0), "each answer was read to its end");

    let part = "206 Partial Content";
    let other = Err(Problem::Unsupported);
    let cases = [
        ("fewer at once", part, "bytes 100-1099/*", 100..1100, Ok(1000), 1000),
        ("more than asked", part, "bytes 100-3145734/*", 100..clip.len(), Ok(1_000_000), 1_000_000),
        ("an end before", part, "bytes 100-1099/*", 100..600, Err(Problem::Unreachable), 500),
        ("another place", part, "bytes 0-999999/*", 0..1_000_000, other, 0),
        ("no place", part, "", 0..1_000_000, other, 0),
        ("the whole object", "200 OK", "", 0..clip.len(), other, 0),
    ];
    for (name, status, held, bytes, ends, count) in cases {
        let (etag, bytes) = (remote.etag.clone().unwrap(), clip[bytes].to_vec());
        store.meets(move |_| {
            let reply = Reply::new(status).header("etag", etag.clone()).with(bytes.clone());
            Act::Answer(if held.is_empty() { reply } else { reply.header("content-range", held) })
        });
        let (ended, came) = fetch();
        assert_eq!(ended.map_err(|error| error.problem), ends, "{name}");
        assert!(came == clip[100..100 + count], "{name}: {} bytes", came.len());
    }
}

/// Regression: a `200` with the text of an error in the place of the object was read as its first bytes. An
/// answer that does not say itself that it is of the object is a fault of the storage, however it is read, and
/// none of its bytes are handed on.
#[test]
fn an_answer_that_does_not_prove_itself_hands_nothing_on() {
    let (store, lines, clip, remote) = store_with_a_clip();
    let target = job(&store, &lines);
    let text = b"<Error><Code>InternalError</Code></Error>".to_vec();
    let whole = || Reply::new("200 OK").with(clip.clone());
    let etag = || remote.etag.clone().unwrap();
    let part = Reply::new("206 Partial Content").header("content-range", "bytes 0-9/3145735");
    let by_size = RemoteRef { etag: None, ..remote.clone() };
    let by_name = RemoteRef::named(remote.object.clone());
    let chunked = [format!("{:x}\r\n", text.len()).as_bytes(), &text, b"\r\n0\r\n\r\n"].concat();
    let chunked = Reply::new("200 OK").header("transfer-encoding", "chunked").with(chunked);
    let cases = [
        ("the text of an error", &remote, Reply::new("200 OK").with(text.clone())),
        (
            "the same, of an object known by its length",
            &by_size,
            Reply::new("200 OK").with(text.clone()),
        ),
        ("the same, of one known by its name", &by_name, Reply::new("200 OK").with(text.clone())),
        (
            "the same under the ETag",
            &remote,
            Reply::new("200 OK").header("etag", etag()).with(text),
        ),
        ("no length", &remote, chunked.header("etag", etag())),
        ("the whole object without its ETag", &remote, whole()),
        ("a part without the ETag", &remote, part.with(clip[..10].to_vec())),
    ];
    for (name, remote, reply) in cases {
        store.meets(move |_| Act::Answer(reply.clone()));
        let range = ByteRange { start: 0, len: 10 };
        let (mut read, mut fetched) = ([0; 10], Gathered::default());
        let refused = [
            target.read(remote, range, &mut read).unwrap_err(),
            target.fetch(remote, range, &mut fetched).unwrap_err(),
            target.open(remote, range).map(drop).unwrap_err(),
        ];
        assert!(refused.iter().all(|error| error.is(Problem::Busy)), "{name}: {refused:?}");
        assert_eq!((read, fetched.all.len()), ([0; 10], 0), "{name}");
    }
    store.meets(|_| Act::Serve);
    assert_eq!(read(&target, &remote, 0, 10), clip[..10]);
}

/// Another connection brought the range: the call ends in the middle, and the next one is whole.
#[test]
fn a_range_that_is_over_ends_in_the_middle() {
    let (store, lines, clip, remote) = store_with_a_clip();
    let target = job(&store, &lines);
    let range = ByteRange { start: 0, len: u64::try_from(clip.len()).unwrap() };
    let over = Cut::default();
    over.end();
    let mut into = Gathered { cut: Some(over), ..Gathered::default() };
    target.fetch(&remote, range, &mut into).unwrap_err();
    assert!(into.all.len() < clip.len() && clip.starts_with(&into.all));
    let mut into = Gathered { cut: Some(Cut::default()), ..Gathered::default() };
    assert_eq!(target.fetch(&remote, range, &mut into), Ok(range.len));
    assert_eq!(into.all.len(), clip.len());
}

/// A service or a proxy that answers a range with other bytes would put them into the clip.
#[test]
fn a_range_with_other_bytes_than_were_asked_for_is_refused() {
    let (store, lines, _, remote) = store_with_a_clip();
    let target = job(&store, &lines);
    let answers = [
        ("206 Partial Content", "bytes 90-99/3145735", 10),
        ("206 Partial Content", "", 10),
        ("200 OK", "", 10),
    ];
    for (status, range, len) in answers {
        let etag = remote.etag.clone().unwrap();
        store.meets(move |_| {
            let reply = Reply::new(status).header("etag", etag.clone()).with(vec![7; len]);
            Act::Answer(if range.is_empty() { reply } else { reply.header("content-range", range) })
        });
        let mut into = [0; 10];
        let refused = target.read(&remote, ByteRange { start: 100, len: 10 }, &mut into);
        assert_eq!(refused.unwrap_err().problem, Problem::Unsupported, "{status} {range}");
        assert_eq!(into, [0; 10], "nothing of it is handed on");
    }
}
