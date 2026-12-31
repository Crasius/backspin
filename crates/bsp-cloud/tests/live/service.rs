//! What no page of Backblaze's says and a move of clips would gain from, tried in the bucket of the live
//! check (`super`). The test ends with a line that says whether it can be switched on; what is only found
//! out is said and not asserted.

use std::ops::Range;

use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{
    ByteRange, ObjectPlan, Piece, PieceDone, Recorded, RemoteRef, RemoteStat, Session, Target as _,
};
use bsp_cloud::verify::{Md5, bare_etag};
use bsp_model::units::ByteSize;

use super::raw::{Copying, Raw};
use super::rig::{Rig, etag_of};
use super::{Live, Watched};

const SOUND: &str = "the test's own files and names are sound";
/// The smallest part a service takes.
const PART: usize = 5 << 20;

fn long(len: usize) -> u64 {
    u64::try_from(len).expect(SOUND)
}

/// Puts `bytes` under the full name `object` with one call, as another PC does.
fn put(live: &Live, target: &S3Target, object: &str, bytes: &[u8]) -> Recorded {
    let len = long(bytes.len());
    let plan = ObjectPlan {
        name: object.to_owned(),
        is_full_name: true,
        size: ByteSize::from_bytes(len),
        part_size: ByteSize::from_bytes(long(PART)),
        checksum: false,
        over: None,
    };
    let session = live.hold("begin", target.begin(&plan, None));
    let (md5, mut body) = (Some(Md5::of(bytes)), bytes);
    let piece = Piece { number: 1, len, md5, crc64nvme: None, body: &mut body, cut: None };
    let sent = live.hold("PutObject", target.send(&session, piece));
    let made = live.hold("finish", target.finish(&session, &[sent], None));
    let (etag, version) = (made.etag.unwrap_or_default(), made.version);
    let stat = RemoteStat { size: ByteSize::from_bytes(len), etag, crc64nvme: None, version };
    Recorded { object: made.object, stat }
}

/// The copies of one small object: of the version that is asked for, of the newest, and under a condition
/// that does not hold. Whether all three went as Amazon S3 documents them.
fn copies_whole(rig: &Rig, target: &S3Target, raw: &Raw) -> bool {
    let live = rig.live;
    let name = |side: &str, file: &str| format!("{}/{side}/cs2/{file}", rig.prefix);
    let from = name("x", "Füße & Co (1).mp4");
    let (first, second) = (vec![b'1'; 300_000], vec![b'2'; 200_000]);
    let old = put(live, target, &from, &first);
    let new = put(live, target, &from, &second);
    let copies = |to: &str, version: Option<&String>, only_if: Option<&str>| {
        let own =
            Copying { from: &from, version: version.map(String::as_str), only_if, range: None };
        let reply = raw.copy(&own, &name("y", to), None);
        let stat = target.stat(&RemoteRef::named(name("y", to)));
        (reply.outcome(), stat.ok().map(|own| bare_etag(&own.etag)))
    };
    let (said_old, is_old) = copies("old.mp4", old.stat.version.as_ref(), None);
    let (said_new, is_new) = copies("new.mp4", None, None);
    let (said_if, made) = copies("if.mp4", None, Some("\"00000000000000000000000000000000\""));
    let takes_version = is_old == Some(Md5::of(&first).to_string());
    let copies_newest = is_new == Some(Md5::of(&second).to_string());
    let there = live.hold("listing the versions", raw.versions(&from));
    let stays = there.len() == 2
        && [&old, &new].iter().all(|own| {
            there.iter().any(|there| Some(&there.id) == own.stat.version.as_ref() && !there.marker)
        });
    rig.say(format!(
        "CopyObject of the version named in the source: {said_old}, it is that version: \
         {takes_version}; of the newest: {said_new}, it is that one: {copies_newest}; with a condition \
         that does not hold (x-amz-copy-source-if-match): {said_if}, nothing was made: {}; the source \
         is as it was: {stays}",
        made.is_none()
    ));
    assert!(stays, "a copy leaves its source alone");
    takes_version && copies_newest
}

/// An object of several parts, made of ranges of another one: each part's `ETag` is held against the sum of
/// the bytes it stands for, and the whole is read back.
fn copies_in_parts(rig: &Rig, target: &S3Target, raw: &Raw) -> bool {
    let live = rig.live;
    let len = 2 * PART + 99;
    let video = rig.file("cs2/large.mp4", len);
    let bytes = std::fs::read(&video).expect(SOUND);
    let metered = Watched::new(target);
    let source = live.hold("the source", rig.upload(&metered, &video, long(PART))).remote;
    let plan = ObjectPlan {
        name: format!("{}/y/cs2/large.mp4", rig.prefix),
        is_full_name: true,
        size: ByteSize::from_bytes(long(len)),
        part_size: ByteSize::from_bytes(long(PART)),
        checksum: false,
        over: None,
    };
    let session = live.hold("CreateMultipartUpload", metered.begin(&plan, None));
    let upload = session.upload_id.clone().expect("an object of several parts");
    let mut parts = Vec::new();
    for (at, start) in (0..len).step_by(PART).enumerate() {
        let range = start..len.min(start + PART);
        let number = u16::try_from(at + 1).expect(SOUND);
        let own = Copying {
            from: &source.object,
            version: source.version.as_deref(),
            only_if: None,
            range: Some(range.clone()),
        };
        let reply = raw.copy(&own, &session.object, Some((&upload, number)));
        let (etag, md5) = (reply.etag(), Md5::of(&bytes[range.clone()]));
        let is_it = etag.as_deref().map(bare_etag) == Some(md5.to_string());
        rig.say(format!(
            "UploadPartCopy of the bytes {range:?} (x-amz-copy-source-range): {}, its ETag is the sum \
             of these bytes: {is_it}",
            reply.outcome()
        ));
        parts.extend(etag.filter(|_| is_it).map(|etag| done(number, &range, md5, etag)));
    }
    let is_all = parts.len() == len.div_ceil(PART);
    is_all && ends_whole(rig, &metered, (&session, &parts), &bytes) || {
        // Nothing to give up once it was finished.
        let _finished = metered.abort(&session);
        false
    }
}

fn done(number: u16, range: &Range<usize>, md5: Md5, etag: String) -> PieceDone {
    let (number, len) = (u32::from(number), long(range.len()));
    PieceDone { number, len, md5: Some(md5), etag, crc64nvme: None, version: None }
}

/// Finishes the object of copied parts; whether it is `bytes`.
fn ends_whole(
    rig: &Rig,
    target: &Watched<'_>,
    (session, parts): (&Session, &[PieceDone]),
    bytes: &[u8],
) -> bool {
    let live = rig.live;
    let Some(made) = live.seen("CompleteMultipartUpload", target.finish(session, parts, None))
    else {
        return false;
    };
    let as_sent = made.etag.as_deref().map(bare_etag) == Some(etag_of(bytes, long(PART)));
    let mut back = vec![0; bytes.len()];
    let mut at = 0;
    while at < back.len() {
        let range = ByteRange { start: long(at), len: long(back.len() - at) };
        match live.seen("reading the copy back", target.read(&made, range, &mut back[at..])) {
            Some(read) if read > 0 => at += read,
            _ => return false,
        }
    }
    let is_same = back == bytes;
    rig.say(format!(
        "the object of {} copied parts: its ETag is the one an upload of them has: {as_sent}; its \
         {} bytes are the source's: {is_same}",
        parts.len(),
        bytes.len()
    ));
    as_sent && is_same
}

/// Whether clips can go from folder to folder of one store without passing this PC.
#[test]
#[ignore = "net: b2 live"]
fn net_b2_4_a_copy_within_the_store() {
    let rig = Rig::new("copy");
    let (target, raw) = (rig.target(), rig.live.raw());
    let whole = copies_whole(&rig, &target, &raw);
    let parts = copies_in_parts(&rig, &target, &raw);
    rig.say(format!(
        "VERDICT CopyObject of a named version can be switched on: {whole}; UploadPartCopy of ranges \
         can be switched on: {parts}"
    ));
    rig.end();
}
