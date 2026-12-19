//! The end-to-end check of the cloud module against a local S3 server on loopback (rule
//! `testing`). Run it with `cargo test -p bsp-cloud -- --ignored net`; where
//! the server comes from is in `server`. The numbers of the last test (throughput and the
//! uploading thread's CPU at a 100 Mbit/s cap) count from a `--release` run of it alone.
//!
//! Every test works under a folder of its own in the test bucket and removes what it stored.

mod server;

use std::collections::BTreeSet;
use std::fs;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bsp_cloud::journal::{self, Journal};
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{
    ByteRange, ObjectPlan, Piece, PieceDone, Probe, Problem, RemoteRef, RemoteStat, Resume,
    Session, Target, TargetError, TargetTraits,
};
use bsp_cloud::transfer::{
    ClipUpload, FileUpload, PART_SIZE, Transfer, TransferError, Uploaded, abort_leftovers,
};
use bsp_cloud::verify::{Crc64Nvme, Md5, Verdict, bare_etag, expected_etag};
use bsp_cloud::wait::StopSignal;
use bsp_cloud::{CloudCopy, TargetId};
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, QpcClock, Timestamp, WallTime};
use bsp_model::units::{Bitrate, ByteSize};

use server::{Server, server};

/// The smallest part every S3 service takes \[docs: Multipart upload\].
const SMALL_PART: u64 = 5 << 20;
const SIDECAR: &str = r#"{"version":3,"id":"7","game":"cs2","game_name":"CS2","kind":"auto",
    "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
    "frame_rate":{"num":60,"den":1},"bitrate":1}}"#;
/// Set for the child of the kill test: the parent's folder and its folder in the bucket.
const CHILD_DIR: &str = "BSP_S3_CHILD_DIR";
const CHILD_PREFIX: &str = "BSP_S3_CHILD_PREFIX";

/// A clock that checks the reading thread in at the CPU meter.
struct Metered(QpcClock);

impl Clock for Metered {
    fn now(&self) -> Timestamp {
        bsp_testkit::cpu::check_in(Some("uploader"));
        self.0.now()
    }
    fn wall_now(&self) -> WallTime {
        self.0.wall_now()
    }
}

/// One test's folder on this PC and in the bucket.
struct Rig {
    server: Arc<Server>,
    dir: PathBuf,
    prefix: String,
    clock: Metered,
    stop: StopSignal,
    progress: Progress,
    owns_dir: bool,
}

impl Rig {
    fn new(name: &str) -> Self {
        let unique = format!("{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join("bsp-cloud-e2e").join(&unique);
        fs::create_dir_all(&dir).expect("the test's own files and names are sound");
        Self::at(dir, format!("e2e/{unique}"), true)
    }

    fn at(dir: PathBuf, prefix: String, owns_dir: bool) -> Self {
        let (clock, stop, progress) = (Metered(QpcClock), StopSignal::new(), Progress::new());
        Self { server: server(), dir, prefix, clock, stop, progress, owns_dir }
    }

    fn target_with(&self, stores_crc64nvme: bool) -> S3Target {
        self.server.target(&self.prefix, stores_crc64nvme)
    }

    /// The target as the app sets it up: with what its connection test found.
    fn target(&self) -> S3Target {
        let probe =
            self.target_with(false).check().expect("the test's own files and names are sound");
        self.target_with(probe.stores_crc64nvme)
    }

    fn target_id() -> TargetId {
        TargetId::new("local").expect("the test's own files and names are sound")
    }

    fn journal(&self, name: &str) -> PathBuf {
        self.dir.join("uploads").join(format!("{name}.json"))
    }

    /// Writes `len` bytes without a short period to `relative`.
    fn file(&self, relative: &str, len: usize) -> PathBuf {
        let path = self.dir.join(relative);
        fs::create_dir_all(path.parent().expect("the test's own files and names are sound"))
            .expect("the test's own files and names are sound");
        let mut state = 0x2545_F491_4F6C_DD1D_u64
            ^ u64::try_from(len).expect("the test's own files and names are sound");
        let mut bytes = Vec::with_capacity(len + 8);
        while bytes.len() < len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            bytes.extend_from_slice(&state.to_le_bytes());
        }
        bytes.truncate(len);
        fs::write(&path, bytes).expect("the test's own files and names are sound");
        path
    }

    fn transfer<T>(
        &self,
        target: &dyn Target,
        rate: Option<Bitrate>,
        part_size: u64,
        work: impl FnOnce(&Transfer<'_>) -> T,
    ) -> T {
        let pace = Pace::new(&self.clock, &self.stop, rate);
        let mut transfer = Transfer::new(target, &pace, &self.progress);
        transfer.part_size = ByteSize::from_bytes(part_size);
        work(&transfer)
    }

    fn upload(
        &self,
        target: &dyn Target,
        video: &Path,
        rate: Option<Bitrate>,
        part_size: u64,
    ) -> Result<Uploaded, TransferError> {
        let stem = video
            .file_stem()
            .expect("the test's own files and names are sound")
            .to_str()
            .expect("the test's own files and names are sound");
        let (id, journal) = (Self::target_id(), self.journal(stem));
        let name = format!(
            "cs2/{}",
            video
                .file_name()
                .expect("the test's own files and names are sound")
                .to_str()
                .expect("the test's own files and names are sound")
        );
        self.transfer(target, rate, part_size, |transfer| {
            transfer.upload_file(&FileUpload {
                clip: ClipId::from_u128(7),
                target: &id,
                path: video,
                name: &name,
                journal: &journal,
                checksum: true,
            })
        })
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if self.owns_dir && !std::thread::panicking() {
            // A folder that stays is in the temp folder; the next run uses a new one.
            let _left_behind = fs::remove_dir_all(&self.dir);
        }
    }
}

/// A target that counts its sends and may end the process when one begins, as a kill between
/// two parts does.
struct Counting<'a> {
    inner: &'a S3Target,
    sends: AtomicU32,
    die_at: Option<u32>,
}

impl<'a> Counting<'a> {
    fn new(inner: &'a S3Target, die_at: Option<u32>) -> Self {
        Self { inner, sends: AtomicU32::new(0), die_at }
    }
}

impl Target for Counting<'_> {
    fn traits(&self) -> TargetTraits {
        self.inner.traits()
    }
    fn check(&self) -> Result<Probe, TargetError> {
        self.inner.check()
    }
    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        self.inner.begin(object, resume)
    }
    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        let send = self.sends.fetch_add(1, Ordering::SeqCst) + 1;
        if self.die_at == Some(send) {
            std::process::abort();
        }
        self.inner.send(session, piece)
    }
    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        self.inner.finish(session, pieces, crc64nvme)
    }
    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        self.inner.abort(session)
    }
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Session>, TargetError> {
        self.inner.unfinished(object)
    }
    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.inner.stat(remote)
    }
    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        self.inner.read(remote, range, into)
    }
    fn delete(&self, remote: &RemoteRef) -> Result<(), TargetError> {
        self.inner.delete(remote)
    }
    fn hang_up(&self) {
        self.inner.hang_up();
    }
}

/// The `ETag` an S3 target must report for `bytes` cut into parts of `part_size`.
fn etag_of(bytes: &[u8], part_size: u64) -> String {
    let part = usize::try_from(part_size).expect("the test's own files and names are sound");
    if bytes.len() <= part {
        return expected_etag(&[Md5::of(bytes)], true);
    }
    let md5s: Vec<Md5> = bytes.chunks(part).map(Md5::of).collect();
    expected_etag(&md5s, false)
}

fn remove(target: &S3Target, objects: &[String]) {
    for object in objects {
        target
            .delete(&RemoteRef::named(object.clone()))
            .expect("the test's own files and names are sound");
    }
}

fn ids(uploads: &[Session]) -> BTreeSet<String> {
    uploads.iter().filter_map(|upload| upload.upload_id.clone()).collect()
}

#[test]
#[ignore = "net: local s3 server"]
fn net_a_clip_goes_up_verified_and_reads_back_in_ranges() {
    let rig = Rig::new("clip");
    let probe = rig.target_with(false).check().unwrap();
    println!("connection test: {probe:?}");
    assert!(probe.can_delete, "the test keys may delete");
    let target = rig.target_with(probe.stores_crc64nvme);
    let id = Rig::target_id();
    let large = usize::try_from(2 * PART_SIZE).unwrap() + 12_345;
    let mut stored = Vec::new();
    let mut copies = Vec::new();

    for (name, len) in [("small", 300 * 1024), ("large", large)] {
        let video = rig.file(&format!("cs2/{name}.mp4"), len);
        let picture = rig.file(&format!("cs2/{name}.jpg"), 20_000);
        let sidecar = rig.dir.join(format!("cs2/{name}.json"));
        fs::write(&sidecar, SIDECAR).unwrap();
        let journal = rig.journal(name);
        let copy: CloudCopy = rig
            .transfer(&target, None, PART_SIZE, |transfer| {
                transfer.upload_clip(&ClipUpload {
                    clip: ClipId::from_u128(7),
                    target: &id,
                    video: &video,
                    picture: Some(&picture),
                    sidecar: &sidecar,
                    recording: false,
                    journal: &journal,
                    checksum: true,
                })
            })
            .unwrap();
        journal::remove(&journal).unwrap();
        let bytes = fs::read(&video).unwrap();

        // Verified: the size and the ETag that follows from the bytes, and the checksum.
        assert!(copy.verified, "{name}");
        assert_eq!(copy.object, format!("{}/cs2/{name}.mp4", rig.prefix));
        assert_eq!(copy.size.as_bytes(), u64::try_from(len).unwrap());
        assert_eq!(bare_etag(&copy.etag), etag_of(&bytes, PART_SIZE), "{name}");
        assert_eq!(copy.crc64nvme, probe.stores_crc64nvme.then(|| Crc64Nvme::of(&bytes)));
        let remote = RemoteRef::of_copy(&copy);
        let stat = target.stat(&remote).unwrap();
        assert_eq!((stat.size, bare_etag(&stat.etag)), (copy.size, bare_etag(&copy.etag)));
        for (extension, size) in [("jpg", 20_000), ("json", SIDECAR.len())] {
            let beside = copy.sibling(extension).unwrap();
            let stat = target.stat(&RemoteRef::named(beside.clone())).unwrap();
            assert_eq!(stat.size.as_bytes(), u64::try_from(size).unwrap(), "{beside}");
            stored.push(beside);
        }

        // A ranged read returns the file's bytes; one at the end is short, one past it empty.
        let mut into = vec![0_u8; 1000];
        let middle = len / 2 - 7;
        let range = ByteRange { start: u64::try_from(middle).unwrap(), len: 1000 };
        assert_eq!(target.read(&remote, range, &mut into).unwrap(), 1000);
        assert_eq!(into, bytes[middle..middle + 1000], "{name}: the bytes at {middle}");
        let tail = ByteRange { start: u64::try_from(len - 10).unwrap(), len: 1000 };
        assert_eq!(target.read(&remote, tail, &mut into).unwrap(), 10);
        assert_eq!(into[..10], bytes[len - 10..], "{name}: the last bytes");
        let past = ByteRange { start: u64::try_from(len).unwrap(), len: 1000 };
        assert_eq!(target.read(&remote, past, &mut into).unwrap(), 0, "{name}: past the end");

        // The whole video comes back as it was, with its time.
        let back = rig.dir.join(format!("back/cs2/{name}.mp4"));
        let downloaded = rig.transfer(&target, None, PART_SIZE, |t| t.download(&copy, &back));
        assert!(downloaded.unwrap().proven, "{name}");
        assert!(fs::read(&back).unwrap() == bytes, "{name}: the download is the file");
        let stamp = bsp_cloud::transfer::file_stamp(&back).unwrap();
        assert!(copy.matches_video(stamp.size, stamp.modified));
        stored.push(copy.object.clone());
        copies.push(copy);
    }

    // The small video is replaced in the bucket: a read with the copy's ETag fails.
    let old = copies.first().unwrap();
    let other = rig.file("cs2/small.mp4", 200 * 1024);
    rig.upload(&target, &other, None, PART_SIZE).unwrap();
    let mut into = vec![0_u8; 1000];
    let replaced =
        target.read(&RemoteRef::of_copy(old), ByteRange { start: 0, len: 1000 }, &mut into);
    assert_eq!(replaced.unwrap_err().problem, Problem::Replaced, "If-Match on a replaced object");
    let back = rig.dir.join("back/cs2/replaced.mp4");
    let failed = rig.transfer(&target, None, PART_SIZE, |t| t.download(old, &back));
    assert!(matches!(failed, Err(TransferError::Target(_))) && !back.exists(), "{failed:?}");

    remove(&target, &stored);
    let gone = target.stat(&RemoteRef::named(old.object.clone())).unwrap_err();
    assert_eq!(gone.problem, Problem::Missing);
}

#[test]
#[ignore = "net: local s3 server"]
fn net_a_killed_upload_resumes_and_sends_only_the_missing_parts() {
    let rig = Rig::new("kill");
    let target = rig.target();
    let len = usize::try_from(5 * SMALL_PART).unwrap() + 99;
    let video = rig.file("cs2/killed.mp4", len);
    let journal_path = rig.journal("killed");

    // The child uploads the same file and dies when its third part is due.
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "net_child_upload_that_dies", "--nocapture"])
        .env(CHILD_DIR, &rig.dir)
        .env(CHILD_PREFIX, &rig.prefix)
        .env(server::ENDPOINT, &rig.server.endpoint)
        .env(server::ACCESS_KEY, &rig.server.access_key)
        .env(server::SECRET_KEY, &rig.server.secret_key)
        .env(server::BUCKET, &rig.server.bucket)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(server::NO_WINDOW)
        .spawn()
        .unwrap();
    assert!(!child.wait().unwrap().success(), "the child died in its upload");

    let journal = Journal::load(&journal_path).expect("the journal outlives the process");
    assert_eq!(journal.parts.len(), 2, "written after each part");
    let upload_id = journal.upload_id.unwrap();
    let of_video = Some("cs2/killed.mp4");
    let listed = ids(&target.unfinished(of_video).unwrap());
    assert!(listed.contains(&upload_id), "the upload is unfinished");

    let counting = Counting::new(&target, None);
    let uploaded = rig.upload(&counting, &video, None, SMALL_PART).unwrap();
    assert_eq!(counting.sends.load(Ordering::SeqCst), 4, "parts 3 to 6 and no other");
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (4, 2));
    assert_eq!(uploaded.verdict, Verdict::Verified);
    let bytes = fs::read(&video).unwrap();
    let etag = uploaded.remote.etag.clone().unwrap();
    assert_eq!(bare_etag(&etag), etag_of(&bytes, SMALL_PART));
    assert!(target.unfinished(of_video).unwrap().is_empty(), "finished");
    remove(&target, &[uploaded.remote.object]);
}

/// The child of the kill test; without its parent's variables it does nothing.
#[test]
#[ignore = "net: local s3 server"]
fn net_child_upload_that_dies() {
    let (Some(dir), Ok(prefix)) = (std::env::var_os(CHILD_DIR), std::env::var(CHILD_PREFIX)) else {
        println!("run by net_a_killed_upload_resumes_and_sends_only_the_missing_parts only");
        return;
    };
    let rig = Rig::at(PathBuf::from(dir), prefix, false);
    let target = rig.target();
    let dying = Counting::new(&target, Some(3));
    let ended = rig.upload(&dying, &rig.dir.join("cs2/killed.mp4"), None, SMALL_PART);
    panic!("the upload ended without the kill: {ended:?}");
}

#[test]
#[ignore = "net: local s3 server"]
fn net_unfinished_uploads_no_journal_names_are_aborted() {
    let rig = Rig::new("leftovers");
    let target = rig.target();
    let plan = |name: &str| ObjectPlan {
        name: format!("cs2/{name}.mp4"),
        size: ByteSize::from_bytes(4 * SMALL_PART),
        part_size: ByteSize::from_bytes(SMALL_PART),
        checksum: false,
    };
    let kept = target.begin(&plan("kept"), None).unwrap();
    let stray = target.begin(&plan("stray"), None).unwrap();
    let second = target.begin(&plan("stray"), None).unwrap();
    let id = |session: &Session| session.upload_id.clone().unwrap();
    let all = BTreeSet::from([id(&kept), id(&stray), id(&second)]);
    let (of_kept, of_stray) = (Some("cs2/kept.mp4"), Some("cs2/stray.mp4"));
    let strays = BTreeSet::from([id(&stray), id(&second)]);
    assert_eq!(ids(&target.unfinished(of_stray).unwrap()), strays);
    assert_eq!(ids(&target.unfinished(of_kept).unwrap()), BTreeSet::from([id(&kept)]));
    // MinIO lists nothing for a folder; the services that do list all three.
    let under_root = ids(&target.unfinished(None).unwrap());
    println!("unfinished uploads listed under the prefix: {} of 3", under_root.len());
    assert!(under_root.is_empty() || under_root == all, "{under_root:?}");

    // The sweep by object keeps what a journal names.
    let keep = BTreeSet::from([id(&second)]);
    assert_eq!(abort_leftovers(&target, of_stray, &keep).unwrap(), 1);
    assert_eq!(ids(&target.unfinished(of_stray).unwrap()), keep);
    let resume = Resume { upload_id: id(&stray) };
    let gone = target.begin(&plan("stray"), Some(&resume)).unwrap_err();
    assert_eq!(gone.problem, Problem::Missing, "an aborted upload cannot be resumed");

    // An upload that starts fresh aborts what is unfinished of its object, and only that.
    let video = rig.file("cs2/stray.mp4", usize::try_from(SMALL_PART).unwrap() + 5);
    let uploaded = rig.upload(&target, &video, None, SMALL_PART).unwrap();
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert!(target.unfinished(of_stray).unwrap().is_empty(), "the leftover is gone");
    assert_eq!(ids(&target.unfinished(of_kept).unwrap()), BTreeSet::from([id(&kept)]));
    target.abort(&kept).unwrap();
    assert_eq!(target.unfinished(of_kept).unwrap(), [], "nothing is left");
    remove(&target, &[uploaded.remote.object]);
}

#[test]
#[ignore = "net: local s3 server"]
fn net_the_rate_limit_is_not_overrun_over_30_s() {
    let rig = Rig::new("rate");
    let target = rig.target();
    // 4 Mbit/s is 500,000 bytes a second: 30 s of it, in three parts. The time counts from
    // the upload's begin to its verified end, so reading and hashing the parts is in it.
    let rate = Bitrate::from_mbps(4);
    let len = 15_000_000;
    let video = rig.file("cs2/paced.mp4", len);
    let began = rig.clock.now();
    let uploaded = rig.upload(&target, &video, Some(rate), SMALL_PART).unwrap();
    let seconds = rig.clock.now().since(began).as_secs_f64();
    let measured = f64::from(u32::try_from(len).unwrap()) / seconds;
    println!("rate limit 500,000 B/s: {len} bytes in {seconds:.2} s = {measured:.0} B/s");
    assert_eq!(uploaded.verdict, Verdict::Verified);
    // Only the cap is the claim: a machine slower than it (hashing, a loaded host) comes in
    // below it, and the pace itself is proven on a manual clock (`pace_tests`).
    assert!(measured <= 1.05 * 5e5, "{measured:.0} B/s is more than 5 % over the cap");
    journal::remove(&rig.journal("paced")).unwrap();
    remove(&target, &[uploaded.remote.object]);
}

#[test]
#[ignore = "net: local s3 server"]
fn net_throughput_and_uploader_cpu_at_a_100_mbit_cap() {
    let rig = Rig::new("cpu");
    let target = rig.target();
    // 100 Mbit/s is 12.5 MB a second: 10 s of it, in eight parts.
    let len = 125_000_000;
    let video = rig.file("cs2/capped.mp4", len);
    let megabytes = f64::from(u32::try_from(len).unwrap()) / 1e6;
    for (name, rate) in
        [("capped at 100 Mbit/s", Some(Bitrate::from_mbps(100))), ("uncapped", None)]
    {
        let from = bsp_testkit::cpu::mark().unwrap();
        let began = rig.clock.now();
        let uploaded = rig.upload(&target, &video, rate, PART_SIZE).unwrap();
        let seconds = rig.clock.now().since(began).as_secs_f64();
        let to = bsp_testkit::cpu::mark().unwrap();
        // The uploading thread is this one; it samples itself at this reading.
        let _sampled = rig.clock.now();
        println!("{name}: {megabytes:.0} MB in {seconds:.2} s = {:.1} MB/s", megabytes / seconds);
        print!("{name}: {}", bsp_testkit::cpu::report(&from, &to));
        assert_eq!(uploaded.verdict, Verdict::Verified);
        // Only the cap is the claim: a build or a host slower than it comes in below it.
        if rate.is_some() {
            let rate = megabytes / seconds;
            assert!(rate <= 1.05 * 12.5, "{rate:.2} MB/s is more than 5 % over the cap");
        }
        journal::remove(&rig.journal("capped")).unwrap();
        remove(&target, &[uploaded.remote.object]);
    }
}
