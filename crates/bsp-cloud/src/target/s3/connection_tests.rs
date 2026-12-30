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
pub(super) fn job_at(endpoint: String, lines: &Lines) -> S3Target {
    let place = S3Settings {
        endpoint,
        bucket: "bucket".to_owned(),
        prefix: "clips".to_owned(),
        ..S3Settings::default()
    };
    let keys = S3Keys::new("test-access".to_owned(), "test-secret-0001".to_owned()).unwrap();
    S3Target::new(&place, &keys, false).unwrap().over(lines)
}

fn job(store: &Store, lines: &Lines) -> S3Target {
    job_at(store.endpoint(), lines)
}

/// A store over TLS with one clip, the lines to it, and the clip.
fn store_with_a_clip() -> (Store, Lines, Vec<u8>, RemoteRef) {
    let (server, certificate) = server();
    let store = Store::over(Ways::Md5, Some(server), None);
    let clip = bytes((3 << 20) | 7);
    let etag = store.put("clips/a.mp4", clip.clone());
    let remote = RemoteRef { object: "clips/a.mp4".to_owned(), etag: Some(etag) };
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
        clip: None,
    };
    let session = target.begin(&plan, None).unwrap();
    let parts = [1_u32, 2].map(|number| {
        let mut body = &clip[..10];
        let piece = Piece { number, len: 10, md5: Md5::of(body), crc64nvme: None, body: &mut body };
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
        clip: None,
    };
    for _ in 0..2 {
        let len = u64::try_from(clip.len()).unwrap();
        let mut body = clip.as_slice();
        let md5 = Md5::of(&clip);
        let piece = Piece { number: 1, len, md5, crc64nvme: None, body: &mut body };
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

/// A service or a proxy that answers a range with other bytes would put them into the clip.
#[test]
fn a_range_with_other_bytes_than_were_asked_for_is_refused() {
    let (store, lines, _, remote) = store_with_a_clip();
    let target = job(&store, &lines);
    let answers = [
        ("206 Partial Content", "bytes 90-99/3145735", 10),
        ("206 Partial Content", "bytes 100-108/3145735", 9),
        ("206 Partial Content", "bytes 100-109/*", 10),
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
