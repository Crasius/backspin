//! The live check of the S3 target against a Backblaze B2 bucket (what B2 does differently from
//! the local `MinIO` of `s3_local`). It runs only when asked:
//!
//! `BSP_B2_LIVE_KEYS=<key file, or the word stored> BSP_B2_LIVE_BUCKET=<bucket>
//! BSP_B2_LIVE_LEDGER=<a file for the count of the calls> cargo test -p bsp-cloud --test b2_live --
//! --ignored net_b2 --test-threads 1`
//!
//! The tests run in the order of their names and report what B2 answered as lines starting
//! with `b2:` (`live`, Lines); each asserts the behaviour the S3 target relies on. The probes
//! that only printed what B2 answered (latency, checksum headers, throughput) were dropped: a
//! test that cannot fail proves nothing. One is left that says what no page of B2's does and a move of
//! clips waits for (`live::service`).
//!
//! Every test works under `backspin-e2e/<run>/<test>` in the bucket and removes every
//! version it stored; the last test removes what any earlier run left under
//! `backspin-e2e/`. What lies outside is counted and left alone. The keys are read by this process from
//! where `BSP_B2_LIVE_KEYS` says and go nowhere else (`live::keys`).

mod live;

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use bsp_cloud::CloudCopy;
use bsp_cloud::journal::{self, Journal};
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::Addressing;
use bsp_cloud::target::{
    ByteRange, ObjectPlan, Piece, Probe, Problem, Proof, Recorded, RemoteRef, Resume, Session,
    Target, Unfinished, read_whole,
};
use bsp_cloud::transfer::{Bringing, ClipUpload, PART_SIZE, TransferError, abort_leftovers};
use bsp_cloud::verify::{Crc64Nvme, Md5, Verdict, bare_etag};
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::library::of_today;

use live::budget::removing;
use live::rig::{PROBE, Rig, etag_of, ids, target_id};
use live::{ROOT, Watched, live};

/// The smallest part Amazon S3 takes.
const SMALL_PART: u64 = 5 << 20;
const SIDECAR: &str = r#"{"version":3,"id":"7","game":"cs2","game_name":"CS2","kind":"auto",
    "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
    "frame_rate":{"num":60,"den":1},"bitrate":1}}"#;
/// Set for the child of the kill test: the parent's folder, its folder in the bucket, and
/// whether its uploads send checksums.
const CHILD_DIR: &str = "BSP_B2_CHILD_DIR";
const CHILD_PREFIX: &str = "BSP_B2_CHILD_PREFIX";
const CHILD_CHECKSUM: &str = "BSP_B2_CHILD_CHECKSUM";
/// No console window for a child (`CREATE_NO_WINDOW`).
const NO_WINDOW: u32 = 0x0800_0000;

#[test]
#[ignore = "net: b2 live"]
fn net_b2_1_the_key_the_endpoint_and_the_connection_test() {
    let rig = Rig::new("check");
    let live = rig.live;
    match &live.account {
        Some(account) => rig.say(format!(
            "b2_authorize_account: s3ApiUrl {}; the key is held to the buckets {:?}, the name \
             prefix {:?}; capabilities {:?}; absoluteMinimumPartSize {:?}, recommendedPartSize {:?}",
            account.s3_api_url,
            account.buckets,
            account.name_prefix,
            account.capabilities,
            account.min_part,
            account.recommended_part
        )),
        None => rig.say("the endpoint is the one of BSP_B2_LIVE_ENDPOINT; B2 was not asked"),
    }
    rig.say(format!(
        "endpoint {}, region {:?}, bucket {}",
        live.endpoint, live.region, live.bucket
    ));

    let tries = [
        ("path addressing, the endpoint's region", Addressing::Path, live.region.as_str()),
        (
            "virtual-host addressing, the endpoint's region",
            Addressing::VirtualHost,
            live.region.as_str(),
        ),
        ("path addressing, no region (signed for us-east-1)", Addressing::Path, ""),
    ];
    let mut passed = Vec::new();
    for (name, addressing, region) in tries {
        if addressing == Addressing::VirtualHost && !live::raw::is_far(&live.endpoint) {
            rig.say("the loopback server of a try has no name to put a bucket before");
            continue;
        }
        let place = live.place(&rig.prefix, addressing, region);
        let target = live.target_at(&place, &live.keys, false);
        let probe = live.seen(&format!("connection test, {name}"), Watched::new(&target).check());
        if let Some(probe) = probe {
            rig.say(format!("connection test, {name}: {probe:?}"));
        }
        passed.push(probe.is_some());
    }

    // A key B2 does not know: what it answers, and that the answer's text holds no key.
    let wrong = S3Keys::new(live.keys.access_key_id().to_owned(), "backspin-wrong-key".into())
        .expect("two texts make a pair");
    let place = live.place(&rig.prefix, Addressing::Path, &live.region);
    let target = live.target_at(&place, &wrong, false);
    match Watched::new(&target).check() {
        Ok(probe) => rig.say(format!("a wrong application key: ACCEPTED, {probe:?}")),
        Err(error) => rig.say(format!("a wrong application key: {:?}: {error}", error.problem)),
    }

    // What the connection tests left: B2 keeps versions, and a delete by name hides one.
    let left = live.hold("listing the versions", live.raw().versions(&format!("{}/", rig.prefix)));
    let markers = left.iter().filter(|version| version.marker).count();
    rig.say(format!(
        "after {} passed connection tests the bucket holds {} versions and {markers} delete \
         markers of the test object",
        passed.iter().filter(|passed| **passed).count(),
        left.len() - markers
    ));
    rig.end();
    assert!(passed[0], "the connection test with path addressing and the region must pass");
}

/// A ranged read returns the file's bytes; one at the end is short, one past it empty.
fn ranges_read_back(rig: &Rig, target: &dyn Target, remote: &RemoteRef, bytes: &[u8], name: &str) {
    let (live, len) = (rig.live, bytes.len());
    let mut into = vec![0_u8; 1000];
    let mut read = |start: usize| {
        let range = ByteRange {
            start: u64::try_from(start).expect("the test's own files and names are sound"),
            len: 1000,
        };
        live.hold(
            &format!("a ranged read at {start} of {len}"),
            target.read(remote, range, &mut into),
        )
    };
    let middle = len / 2 - 7;
    assert_eq!(read(middle), 1000);
    assert_eq!(read(len - 10), 10, "{name}: short at the end");
    assert_eq!(read(len), 0, "{name}: empty past the end");
    let mut into = vec![0_u8; 1000];
    let range = ByteRange {
        start: u64::try_from(middle).expect("the test's own files and names are sound"),
        len: 1000,
    };
    live.hold("a ranged read", target.read(remote, range, &mut into));
    assert!(into == bytes[middle..middle + 1000], "{name}: the bytes at {middle}");
}

/// Uploads a clip of `len` bytes with its picture and sidecar, checks the copy, reads ranges of
/// it and brings it back.
fn clip_round_trip(rig: &Rig, target: &dyn Target, name: &str, len: usize) -> CloudCopy {
    let live = rig.live;
    let video = rig.file(&format!("cs2/{name}.mp4"), len);
    rig.file(&format!("cs2/{name}.jpg"), 20_000);
    let sidecar = rig.dir.join(format!("cs2/{name}.json"));
    fs::write(&sidecar, SIDECAR).expect("the test's own files and names are sound");
    let (id, journal) = (target_id(), rig.journal(name));
    let checksum = rig.probe().stores_crc64nvme;
    let copy = rig.transfer(target, PART_SIZE, |transfer| {
        transfer.upload_clip(&ClipUpload {
            clip: ClipId::from_u128(7),
            target: &id,
            video: &video,
            journal: &journal,
            checksum,
            recording: false,
        })
    });
    let copy = live.hold(&format!("upload_clip of {name}"), copy);
    journal::remove(&journal).expect("the test's own files and names are sound");
    let bytes = fs::read(&video).expect("the test's own files and names are sound");
    let as_expected = bare_etag(&copy.etag) == etag_of(&bytes, PART_SIZE);
    rig.say(format!(
        "clip {name} of {len} B with picture and sidecar: verified: {}, the ETag is the expected \
         one: {as_expected}, CRC64NVME recorded: {}",
        copy.verified,
        copy.crc64nvme.is_some()
    ));
    assert!(copy.verified && as_expected, "{name}: the copy is verified by size and ETag");
    assert_eq!(copy.crc64nvme, checksum.then(|| Crc64Nvme::of(&bytes)));
    let remote = RemoteRef::of_copy(&copy);
    let stat = live.hold("HeadObject of the video", target.stat(&remote));
    assert_eq!((stat.size, bare_etag(&stat.etag)), (copy.size, bare_etag(&copy.etag)));
    // The sidecar goes as this version writes it (`of_today`), whatever wrote the one here.
    for (extension, own) in
        [("jpg", fs::read(video.with_extension("jpg"))), ("json", of_today(SIDECAR.as_bytes()))]
    {
        let beside = copy.sibling(extension).expect("the test's own files and names are sound");
        let there = live.hold("a file beside the video", read_whole(target, &beside, 1 << 20));
        assert!(there == own.ok(), "{extension} is as it was sent");
    }

    ranges_read_back(rig, target, &remote, &bytes, name);

    // The whole video comes back as it was.
    let back = rig.dir.join(format!("back/cs2/{name}.mp4"));
    let downloaded = rig.transfer(target, PART_SIZE, |t| {
        t.download(Bringing { copy: &copy, dest: &back, map: None, held: None }, &|_, _| {})
    });
    let downloaded = live.hold(&format!("download of {name}"), downloaded);
    rig.say(format!(
        "clip {name} back: ranged reads with If-Match, proven by the ETag: {}",
        downloaded.proven
    ));
    assert!(
        downloaded.proven
            && fs::read(&back).expect("the test's own files and names are sound") == bytes,
        "{name}: the download"
    );
    copy
}

#[test]
#[ignore = "net: b2 live"]
fn net_b2_6_clips_go_up_verified_and_read_back_in_ranges() {
    let rig = Rig::new("clip");
    let probe = rig.probe();
    rig.say(format!("the connection test: {probe:?}"));
    let s3 = rig.target();
    let target = Watched::new(&s3);
    let large = usize::try_from(2 * PART_SIZE).unwrap() + 12_345;
    let old = clip_round_trip(&rig, &target, "small", 300 * 1024);
    clip_round_trip(&rig, &target, "large", large);

    // Somebody replaces the small video in the bucket: a read with the copy's ETag must fail.
    rig.replace(&target, &old.object, &rig.file("cs2/other.mp4", 200 * 1024));
    let mut into = vec![0_u8; 1000];
    let replaced =
        target.read(&RemoteRef::of_copy(&old), ByteRange { start: 0, len: 1000 }, &mut into);
    match &replaced {
        Ok(read) => rig.say(format!("If-Match on a replaced object: NOT refused, {read} B read")),
        Err(error) => {
            rig.say(format!("If-Match on a replaced object: {:?}: {error}", error.problem));
        }
    }
    let back = rig.dir.join("back/cs2/replaced.mp4");
    let failed = rig.transfer(&target, PART_SIZE, |t| {
        t.download(Bringing { copy: &old, dest: &back, map: None, held: None }, &|_, _| {})
    });
    rig.say(format!(
        "download of the replaced copy: refused: {}, no file left: {}",
        matches!(failed, Err(TransferError::Target(_))),
        !back.exists()
    ));

    // What a delete through the target leaves of an object that was stored twice.
    let raw = rig.live.raw();
    let count = |when: &str| {
        let versions = rig.live.hold("listing the versions", raw.versions(&old.object));
        let markers = versions.iter().filter(|version| version.marker).count();
        let bytes: u64 = versions.iter().map(|version| version.size).sum();
        rig.say(format!(
            "{when}: {} versions ({bytes} B) and {markers} delete markers of the small video",
            versions.len() - markers
        ));
    };
    count("after the replace");
    let named = RemoteRef::named(old.object.clone());
    rig.live.hold("Target::delete", target.delete(&old.video()));
    match target.stat(&named) {
        Ok(stat) => rig.say(format!("after Target::delete the object is still there: {stat:?}")),
        Err(error) => rig.say(format!("after Target::delete, HeadObject: {:?}", error.problem)),
    }
    count("after Target::delete");
    rig.end();
    assert_eq!(replaced.map_err(|error| error.problem), Err(Problem::Replaced));
}

#[test]
#[ignore = "net: b2 live"]
fn net_b2_7_a_killed_upload_resumes_and_sends_only_the_missing_parts() {
    let rig = Rig::new("kill");
    let s3 = rig.target();
    let len = usize::try_from(5 * SMALL_PART).unwrap() + 99;
    let video = rig.file("cs2/killed.mp4", len);
    let journal_path = rig.journal("killed");

    // The child uploads the same file, a part at a time, and dies when its third part is due. It
    // reads the keys itself, from where the variable it inherits says.
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "net_b2_child_upload_that_dies", "--nocapture"])
        .env(CHILD_DIR, &rig.dir)
        .env(CHILD_PREFIX, &rig.prefix)
        .env(CHILD_CHECKSUM, rig.probe().stores_crc64nvme.to_string())
        .env(live::ENDPOINT, &rig.live.endpoint)
        .env(live::BUCKET, &rig.live.bucket)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .unwrap();
    assert!(!child.wait().unwrap().success(), "the child died in its upload");

    let journal = Journal::load(&journal_path).expect("the journal outlives the process");
    assert_eq!(journal.parts.len(), 2, "written after each part");
    let upload_id = journal.upload_id.unwrap();
    let of_video = journal.object.strip_prefix(&format!("{}/", rig.prefix));
    let target = Watched::new(&s3);
    let listed = ids(&rig.live.hold("ListMultipartUploads", target.unfinished(of_video)));
    rig.say(format!(
        "after the kill: the journal names 2 parts; ListMultipartUploads by the object's name \
         lists the upload: {}",
        listed.contains(&upload_id)
    ));

    let uploaded = rig.live.hold("the resumed upload", rig.upload(&target, &video, SMALL_PART));
    let sends = target.sends.load(Ordering::SeqCst);
    let bytes = fs::read(&video).unwrap();
    let etag = bare_etag(&uploaded.remote.etag.clone().unwrap());
    let left = rig.live.hold("ListMultipartUploads", target.unfinished(of_video));
    rig.say(format!(
        "resume (ListParts agrees with the journal): {sends} parts sent, {} kept, {:?}, the ETag \
         is the expected one: {}; unfinished uploads of the object after: {}",
        uploaded.parts_kept,
        uploaded.verdict,
        etag == etag_of(&bytes, SMALL_PART),
        left.len()
    ));
    rig.end();
    assert_eq!((sends, uploaded.parts_sent, uploaded.parts_kept), (4, 4, 2));
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert!(etag == etag_of(&bytes, SMALL_PART) && left.is_empty());
}

/// The child of the kill test; without its parent's variables it does nothing.
#[test]
#[ignore = "net: b2 live"]
fn net_b2_child_upload_that_dies() {
    let (Some(dir), Ok(prefix)) = (std::env::var_os(CHILD_DIR), std::env::var(CHILD_PREFIX)) else {
        println!("run by net_b2_7_a_killed_upload_resumes_and_sends_only_the_missing_parts only");
        return;
    };
    let checksum = std::env::var(CHILD_CHECKSUM).is_ok_and(|value| value == "true");
    assert!(
        PROBE
            .set(Probe { can_delete: true, stores_crc64nvme: checksum, proof: Proof::Ahead })
            .is_ok()
    );
    let mut rig = Rig::at(PathBuf::from(dir), prefix, false);
    rig.lanes = 1;
    let s3 = rig.target();
    let dying = Watched::dying_at(&s3, 3, &rig.clock);
    let ended = rig.upload(&dying, &rig.dir.join("cs2/killed.mp4"), SMALL_PART);
    panic!("the upload ended without the kill: {}", ended.is_ok());
}

#[test]
#[ignore = "net: b2 live"]
fn net_b2_8_unfinished_uploads_are_listed_and_aborted() {
    let rig = Rig::new("leftovers");
    let (live, s3) = (rig.live, rig.target());
    let target = Watched::new(&s3);
    let plan = |name: &str| ObjectPlan {
        name: format!("cs2/{name}.mp4"),
        is_full_name: false,
        size: ByteSize::from_bytes(4 * SMALL_PART),
        part_size: ByteSize::from_bytes(SMALL_PART),
        checksum: false,
        over: None,
    };
    let begin = |name: &str| live.hold("CreateMultipartUpload", target.begin(&plan(name), None));
    let (kept, stray, second) = (begin("kept"), begin("stray"), begin("stray"));
    let id = |session: &Session| session.upload_id.clone().unwrap();
    let all = BTreeSet::from([id(&kept), id(&stray), id(&second)]);
    let listed = |object| ids(&live.hold("ListMultipartUploads", target.unfinished(object)));
    let stray_name = "cs2/stray.mp4";
    let (of_kept, of_stray) = (Some("cs2/kept.mp4"), Some(stray_name));
    let by_name = listed(of_stray) == BTreeSet::from([id(&stray), id(&second)])
        && listed(of_kept) == BTreeSet::from([id(&kept)]);
    let under_root = listed(None);
    rig.say(format!(
        "ListMultipartUploads: by an object's whole name it lists exactly that object's uploads: \
         {by_name}; with the folder as the prefix it lists {} of 3 (all three: {})",
        under_root.len(),
        under_root == all
    ));

    // The sweep by object takes what it is told to; an aborted upload cannot be resumed.
    let keep = BTreeSet::from([id(&second)]);
    let goes = |upload: &Unfinished| upload.session.upload_id == stray.upload_id;
    let aborted = live.hold("abort_leftovers", abort_leftovers(&target, stray_name, &goes));
    let after = listed(of_stray);
    let resume = Resume { upload_id: id(&stray) };
    let gone = target.begin(&plan("stray"), Some(&resume)).map(|session| session.held.len());
    rig.say(format!(
        "abort_leftovers: {aborted} aborted, the other one is kept: {}; ListParts of the \
         aborted upload: {:?}",
        after == keep,
        gone.as_ref().map_err(|error| error.problem)
    ));

    // An upload of a clip of that name has a name of its own and leaves that one alone.
    let video = rig.file("cs2/stray.mp4", usize::try_from(SMALL_PART).unwrap() + 5);
    let uploaded = live.hold("the fresh upload", rig.upload(&target, &video, SMALL_PART));
    let (strays, others) = (listed(of_stray), listed(of_kept));
    live.hold("AbortMultipartUpload", target.abort(&kept));
    live.hold("AbortMultipartUpload", target.abort(&second));
    let last = listed(of_kept);
    rig.say(format!(
        "an upload of a clip of that name: {:?}; the young one beside it stays: {}, the other object's \
         upload stays: {}; after AbortMultipartUpload nothing is listed: {}",
        uploaded.verdict,
        strays == keep,
        others == BTreeSet::from([id(&kept)]),
        last.is_empty()
    ));
    rig.end();
    assert!(by_name && after == keep && strays == keep && last.is_empty());
    assert_eq!(gone.map_err(|error| error.problem), Err(Problem::Missing));
}

/// The lines a call of ours writes into the log.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut own = self.0.lock().map_err(|_| io::Error::other("a writer panicked"))?;
        own.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Objects that go with one call.
const MANY: usize = 8;

/// Whether B2's word about many deletes holds (`bsp_cloud`'s `target::s3::versions`, Many at once): what
/// it says is gone is gone, what came under the same name since stays, and one that is no version of
/// the bucket costs no other one.
#[test]
#[ignore = "net: b2 live"]
fn net_b2_9_many_versions_go_with_one_call_and_nothing_else_does() {
    let rig = Rig::new("many");
    let (live, s3) = (rig.live, rig.target().deleting_many());
    let put = |name: &str, len: usize| {
        let bytes = vec![b'b'; len];
        let len = u64::try_from(len).unwrap();
        let plan = ObjectPlan {
            name: name.to_owned(),
            is_full_name: false,
            size: ByteSize::from_bytes(len),
            part_size: ByteSize::from_bytes(SMALL_PART),
            checksum: false,
            over: None,
        };
        let session = live.hold("begin", s3.begin(&plan, None));
        let (md5, mut body) = (Some(Md5::of(&bytes)), bytes.as_slice());
        let piece = Piece { number: 1, len, md5, crc64nvme: None, body: &mut body, cut: None };
        let sent = live.hold("PutObject", s3.send(&session, piece));
        let made = live.hold("finish", s3.finish(&session, &[sent], None));
        let stat = live.hold("HeadObject", s3.stat(&made));
        Recorded { object: made.object, stat }
    };
    let mut own: Vec<Recorded> =
        (0..MANY).map(|at| put(&format!("cs2/Füße & Co <{at}>.jpg"), 1000 + at)).collect();
    let newer = put("cs2/Füße & Co <0>.jpg", 77);
    let theirs = put("cs2/theirs.jpg", 78);
    // One that is gone already, and one whose version is another object's.
    let raw = live.raw();
    let gone = own[1].stat.version.clone().expect("B2 names the version");
    assert!(raw.delete_version(&own[1].object, &gone).ok());
    let mut wrong = own[2].clone();
    wrong.stat.version.clone_from(&theirs.stat.version);
    own.push(wrong);

    let log = Log::default();
    let writes = log.clone();
    let hears = tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::DEBUG)
        .with_writer(move || writes.clone())
        .finish();
    let said = tracing::subscriber::with_default(hears, || s3.delete_many(&own));
    let is_one_call = !String::from_utf8_lossy(&log.0.lock().unwrap()).contains("one by one");
    let folder = format!("{}/", rig.prefix);
    let left = live.hold("listing the versions", raw.versions(&folder));
    let is_left = |own: &Recorded| {
        left.iter()
            .any(|left| left.key == own.object && own.stat.version.as_ref() == Some(&left.id))
    };
    let count = said.iter().filter(|own| own.is_ok()).count();
    rig.say(format!(
        "DeleteObjects of {} versions: taken as one call: {is_one_call}; said to be gone: {count}; \
         one that was gone already: {:?}; one with another object's version: {:?}; left there: {} \
         versions and {} markers",
        own.len(),
        said[1].as_ref().map_err(|error| error.problem),
        said[MANY].as_ref().map_err(|error| error.problem),
        left.iter().filter(|own| !own.marker).count(),
        left.iter().filter(|own| own.marker).count(),
    ));
    let lied = own.iter().zip(&said).any(|(own, said)| said.is_ok() && is_left(own));
    let (first, others) = (is_left(&newer), is_left(&theirs));
    let whole = left.len() == 2 && said[..1].iter().chain(&said[2..MANY]).all(Result::is_ok);
    let is_right = is_one_call && !lied && first && others && whole;
    rig.say(format!("VERDICT DeleteObjects can be switched on: {is_right}"));
    rig.end();
    assert!(is_one_call, "B2 took the call");
    assert!(!lied, "what it said is gone is gone");
    assert!(first && others, "what is not named stays");
    assert!(whole, "and all that is named goes");
}

#[test]
#[ignore = "net: b2 live"]
fn net_b2_z_nothing_of_any_run_stays_in_the_bucket() {
    removing(nothing_stays);
}

fn nothing_stays() {
    let live = live();
    let swept = live.sweep(ROOT);
    live.say(format!(
        "left under {ROOT}/ by the runs so far (the kill test's child, a failed test): {} versions \
         ({} B), {} markers, {} unfinished uploads; all removed now; stays: {:?}",
        swept.versions, swept.bytes, swept.markers, swept.uploads, swept.stays
    ));
    let after = live.hold("listing the versions", live.raw().versions(&format!("{ROOT}/")));
    let names: Vec<&str> = after.iter().map(|version| version.key.as_str()).collect();
    live.say(format!("versions under {ROOT}/ after the cleanup: {} {names:?}", after.len()));
    live.counts_outside();
    live.secret_check();
    assert!(swept.stays.is_empty() && after.is_empty(), "something stays in the bucket");
}
