//! The live check of the S3 target against a Backblaze B2 bucket (what B2 does differently from
//! the local `MinIO` of `s3_local`). It runs only when asked:
//!
//! `BSP_B2_LIVE_KEYS=<key file> cargo test -p bsp-cloud --test b2_live -- --ignored net_b2
//! --test-threads 1`
//!
//! The tests run in the order of their names and report what B2 answered as lines starting
//! with `b2:` (`live`, Lines); each asserts the behaviour the S3 target relies on. The probes
//! that only printed what B2 answered (latency, checksum headers, throughput) were dropped: a
//! test that cannot fail proves nothing.
//!
//! Every test works under `backspin-e2e/<run>/<test>` in the bucket and removes every
//! version it stored; the last test removes what any earlier run left under
//! `backspin-e2e/`. The keys are read by this process from the file `BSP_B2_LIVE_KEYS`
//! names and go nowhere else (`live::keys`).

mod live;

use std::collections::BTreeSet;
use std::fs;
use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;

use bsp_cloud::CloudCopy;
use bsp_cloud::journal::{self, Journal};
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::Addressing;
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{
    ByteRange, ObjectPlan, Probe, Problem, RemoteRef, Resume, Session, Target,
};
use bsp_cloud::transfer::{ClipUpload, PART_SIZE, TransferError, abort_leftovers};
use bsp_cloud::verify::{Crc64Nvme, Verdict, bare_etag};
use bsp_model::ids::ClipId;
use bsp_model::time::Clock as _;
use bsp_model::units::ByteSize;

use live::rig::{PROBE, Rig, etag_of, ids, rate_of, target_id};
use live::{Metered, ROOT, live};

/// The smallest part Amazon S3 takes; what B2 takes is one of the things this check reports.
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
        let place = live.place(&rig.prefix, addressing, region);
        let target = live.hold("setting up the target", S3Target::new(&place, &live.keys, false));
        let began = rig.clock.now();
        let probe = live.seen(&format!("connection test, {name}"), Metered::new(&target).check());
        if let Some(probe) = probe {
            rig.say(format!("connection test, {name}: {probe:?} in {:.2} s", rig.since(began)));
        }
        passed.push(probe.is_some());
    }

    // A key B2 does not know: what it answers, and that the answer's text holds no key.
    let wrong = S3Keys::new(live.keys.access_key_id().to_owned(), "backspin-wrong-key".into())
        .expect("two texts make a pair");
    let place = live.place(&rig.prefix, Addressing::Path, &live.region);
    let target = live.hold("setting up the target", S3Target::new(&place, &wrong, false));
    match Metered::new(&target).check() {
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

#[test]
#[ignore = "net: b2 live"]
fn net_b2_5_the_part_sizes_b2_takes() {
    let rig = Rig::new("part-size");
    let s3 = rig.live.target(&rig.prefix, false);
    let target = Metered::new(&s3);
    // Below Amazon's 5 MiB, and B2's own documented minimum of 5,000,000 bytes.
    for part_size in [1 << 20, 5_000_000] {
        let name = format!("parts-{part_size}.mp4");
        let bytes = rig.hand_bytes(&name, part_size);
        match rig.by_hand(&target, &name, &bytes, part_size, false) {
            Ok(stat) => rig.say(format!(
                "multipart upload with parts of {part_size} B: taken, {} stored, the ETag is the \
                 expected one: {}",
                stat.size,
                bare_etag(&stat.etag) == etag_of(&bytes, part_size)
            )),
            Err(failed) => {
                rig.say(format!(
                    "multipart upload with parts of {part_size} B: FAILED at {failed}"
                ));
            }
        }
    }
    rig.end();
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
    let picture = rig.file(&format!("cs2/{name}.jpg"), 20_000);
    let sidecar = rig.dir.join(format!("cs2/{name}.json"));
    fs::write(&sidecar, SIDECAR).expect("the test's own files and names are sound");
    let (id, journal) = (target_id(), rig.journal(name));
    let checksum = rig.probe().stores_crc64nvme;
    let began = rig.clock.now();
    let copy = rig.transfer(target, None, PART_SIZE, |transfer| {
        transfer.upload_clip(&ClipUpload {
            clip: ClipId::from_u128(7),
            target: &id,
            video: &video,
            picture: Some(&picture),
            sidecar: &sidecar,
            journal: &journal,
            checksum,
            recording: false,
        })
    });
    let copy = live.hold(&format!("upload_clip of {name}"), copy);
    let seconds = rig.since(began);
    journal::remove(&journal).expect("the test's own files and names are sound");
    let bytes = fs::read(&video).expect("the test's own files and names are sound");
    let as_expected = bare_etag(&copy.etag) == etag_of(&bytes, PART_SIZE);
    rig.say(format!(
        "clip {name} with picture and sidecar: {}; verified: {}, the ETag is the expected one: \
         {as_expected}, CRC64NVME recorded: {}",
        rate_of(len, seconds),
        copy.verified,
        copy.crc64nvme.is_some()
    ));
    assert!(copy.verified && as_expected, "{name}: the copy is verified by size and ETag");
    assert_eq!(copy.crc64nvme, checksum.then(|| Crc64Nvme::of(&bytes)));
    let remote = RemoteRef::of_copy(&copy);
    let stat = live.hold("HeadObject of the video", target.stat(&remote));
    assert_eq!((stat.size, bare_etag(&stat.etag)), (copy.size, bare_etag(&copy.etag)));
    for (extension, size) in [("jpg", 20_000), ("json", SIDECAR.len())] {
        let beside = RemoteRef::named(
            copy.sibling(extension).expect("the test's own files and names are sound"),
        );
        let stat = live.hold("HeadObject of a file beside the video", target.stat(&beside));
        assert_eq!(
            stat.size.as_bytes(),
            u64::try_from(size).expect("the test's own files and names are sound"),
            "{extension}"
        );
    }

    ranges_read_back(rig, target, &remote, &bytes, name);

    // The whole video comes back as it was.
    let back = rig.dir.join(format!("back/cs2/{name}.mp4"));
    let began = rig.clock.now();
    let downloaded = rig.transfer(target, None, PART_SIZE, |t| t.download(&copy, &back));
    let downloaded = live.hold(&format!("download of {name}"), downloaded);
    rig.say(format!(
        "clip {name} back: {}; ranged reads with If-Match, proven by the ETag: {}",
        rate_of(len, rig.since(began)),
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
    let target = Metered::new(&s3);
    let large = usize::try_from(2 * PART_SIZE).unwrap() + 12_345;
    let old = clip_round_trip(&rig, &target, "small", 300 * 1024);
    clip_round_trip(&rig, &target, "large", large);

    // The small video is replaced in the bucket: a read with the copy's ETag must fail.
    let other = rig.file("cs2/small.mp4", 200 * 1024);
    rig.live.hold("replacing the small video", rig.upload(&target, &other, None, PART_SIZE));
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
    let failed = rig.transfer(&target, None, PART_SIZE, |t| t.download(&old, &back));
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
    rig.live.hold("Target::delete", target.delete(&named));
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

    // The child uploads the same file and dies when its third part is due. It reads the keys
    // itself, from the file the variable it inherits names.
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
    live::spend(2 * SMALL_PART, 0, 4);

    let journal = Journal::load(&journal_path).expect("the journal outlives the process");
    assert_eq!(journal.parts.len(), 2, "written after each part");
    let upload_id = journal.upload_id.unwrap();
    let of_video = Some("cs2/killed.mp4");
    let target = Metered::new(&s3);
    let listed = ids(&rig.live.hold("ListMultipartUploads", target.unfinished(of_video)));
    rig.say(format!(
        "after the kill: the journal names 2 parts; ListMultipartUploads by the object's name \
         lists the upload: {}",
        listed.contains(&upload_id)
    ));

    let began = rig.clock.now();
    let uploaded =
        rig.live.hold("the resumed upload", rig.upload(&target, &video, None, SMALL_PART));
    let sends = target.sends.load(Ordering::SeqCst);
    let bytes = fs::read(&video).unwrap();
    let etag = bare_etag(&uploaded.remote.etag.clone().unwrap());
    let left = rig.live.hold("ListMultipartUploads", target.unfinished(of_video));
    rig.say(format!(
        "resume (ListParts agrees with the journal): {sends} parts sent, {} kept, {:?}, the ETag \
         is the expected one: {}, in {:.2} s; unfinished uploads of the object after: {}",
        uploaded.parts_kept,
        uploaded.verdict,
        etag == etag_of(&bytes, SMALL_PART),
        rig.since(began),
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
    assert!(PROBE.set(Probe { can_delete: true, stores_crc64nvme: checksum }).is_ok());
    let rig = Rig::at(PathBuf::from(dir), prefix, false);
    let s3 = rig.target();
    let dying = Metered::dying_at(&s3, 3);
    let ended = rig.upload(&dying, &rig.dir.join("cs2/killed.mp4"), None, SMALL_PART);
    panic!("the upload ended without the kill: {}", ended.is_ok());
}

#[test]
#[ignore = "net: b2 live"]
fn net_b2_8_unfinished_uploads_are_listed_and_aborted() {
    let rig = Rig::new("leftovers");
    let (live, s3) = (rig.live, rig.target());
    let target = Metered::new(&s3);
    let plan = |name: &str| ObjectPlan {
        name: format!("cs2/{name}.mp4"),
        size: ByteSize::from_bytes(4 * SMALL_PART),
        part_size: ByteSize::from_bytes(SMALL_PART),
        checksum: false,
    };
    let begin = |name: &str| live.hold("CreateMultipartUpload", target.begin(&plan(name), None));
    let (kept, stray, second) = (begin("kept"), begin("stray"), begin("stray"));
    let id = |session: &Session| session.upload_id.clone().unwrap();
    let all = BTreeSet::from([id(&kept), id(&stray), id(&second)]);
    let listed = |object| ids(&live.hold("ListMultipartUploads", target.unfinished(object)));
    let (of_kept, of_stray) = (Some("cs2/kept.mp4"), Some("cs2/stray.mp4"));
    let by_name = listed(of_stray) == BTreeSet::from([id(&stray), id(&second)])
        && listed(of_kept) == BTreeSet::from([id(&kept)]);
    let under_root = listed(None);
    rig.say(format!(
        "ListMultipartUploads: by an object's whole name it lists exactly that object's uploads: \
         {by_name}; with the folder as the prefix it lists {} of 3 (all three: {})",
        under_root.len(),
        under_root == all
    ));

    // The sweep by object keeps what a journal names; an aborted upload cannot be resumed.
    let keep = BTreeSet::from([id(&second)]);
    let aborted = live.hold("abort_leftovers", abort_leftovers(&target, of_stray, &keep));
    let after = listed(of_stray);
    let resume = Resume { upload_id: id(&stray) };
    let gone = target.begin(&plan("stray"), Some(&resume)).map(|session| session.held.len());
    rig.say(format!(
        "abort_leftovers: {aborted} aborted, the journal's one is kept: {}; ListParts of the \
         aborted upload: {:?}",
        after == keep,
        gone.as_ref().map_err(|error| error.problem)
    ));

    // An upload that starts fresh aborts what is unfinished of its object, and only that.
    let video = rig.file("cs2/stray.mp4", usize::try_from(SMALL_PART).unwrap() + 5);
    let uploaded = live.hold("the fresh upload", rig.upload(&target, &video, None, SMALL_PART));
    let (strays, others) = (listed(of_stray), listed(of_kept));
    live.hold("AbortMultipartUpload", target.abort(&kept));
    let last = listed(of_kept);
    rig.say(format!(
        "a fresh upload of the object: {:?}; its leftover is gone: {}, the other object's \
         upload stays: {}; after AbortMultipartUpload nothing is listed: {}",
        uploaded.verdict,
        strays.is_empty(),
        others == BTreeSet::from([id(&kept)]),
        last.is_empty()
    ));
    rig.end();
    assert!(by_name && after == keep && strays.is_empty() && last.is_empty());
    assert_eq!(gone.map_err(|error| error.problem), Err(Problem::Missing));
}

#[test]
#[ignore = "net: b2 live"]
fn net_b2_z_nothing_of_any_run_stays_in_the_bucket() {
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
    live.secret_check();
    assert!(swept.stays.is_empty() && after.is_empty(), "something stays in the bucket");
}
