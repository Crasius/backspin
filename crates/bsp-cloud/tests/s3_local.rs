//! The end-to-end check of the cloud module against a local S3 server on loopback (rule
//! `testing`). Run it with `cargo test -p bsp-cloud -- --ignored net`; where
//! the server comes from is in `server`.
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
use bsp_cloud::target::names;
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{
    ByteRange, ObjectPlan, Piece, PieceDone, Probe, Problem, Recorded, RemoteRef, RemoteStat,
    Resume, Session, Target, TargetError, TargetTraits, Unfinished,
};
use bsp_cloud::transfer::{
    Bringing, CONNECTIONS, ClipUpload, Downloaded, FileUpload, Lanes, PART_SIZE, Transfer,
    TransferError, Uploaded, abort_leftovers,
};
use bsp_cloud::verify::{Crc64Nvme, Md5, Verdict, bare_etag, expected_etag};
use bsp_cloud::wait::StopSignal;
use bsp_cloud::{CloudCopy, TargetId};
use bsp_model::ids::ClipId;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_model::units::ByteSize;

use server::{Server, server};

/// The smallest part every S3 service takes \[docs: Multipart upload\].
const SMALL_PART: u64 = 5 << 20;
const SIDECAR: &str = r#"{"version":3,"id":"7","game":"cs2","game_name":"CS2","kind":"auto",
    "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
    "frame_rate":{"num":60,"den":1},"bitrate":1}}"#;
/// Set for the child of the kill test: the parent's folder and its folder in the bucket.
const CHILD_DIR: &str = "BSP_S3_CHILD_DIR";
const CHILD_PREFIX: &str = "BSP_S3_CHILD_PREFIX";

/// One test's folder on this PC and in the bucket.
struct Rig {
    server: Arc<Server>,
    dir: PathBuf,
    prefix: String,
    /// Stands still: the transfers stamp their journals with it.
    clock: ManualClock,
    stop: StopSignal,
    progress: Progress,
    /// The parts it sends at the same time.
    lanes: usize,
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
        let wall = WallTime::from_unix_millis(1_794_500_000_000);
        let clock = ManualClock::new(Timestamp::from_hns(1), wall);
        let (stop, progress) = (StopSignal::new(), Progress::new());
        let lanes = CONNECTIONS;
        Self { server: server(), dir, prefix, clock, stop, progress, lanes, owns_dir }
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
        part_size: u64,
        work: impl FnOnce(&Transfer<'_>) -> T,
    ) -> T {
        let pace = Pace::new(&self.clock, &self.stop);
        let lanes = Arc::new(Lanes::new(self.lanes));
        let mut transfer = Transfer::new(target, &pace, &self.progress).sharing(lanes, false);
        transfer.part_size = ByteSize::from_bytes(part_size);
        work(&transfer)
    }

    /// Brings the video of `copy` to `dest`.
    fn back(
        &self,
        target: &S3Target,
        copy: &CloudCopy,
        dest: &Path,
    ) -> Result<Downloaded, TransferError> {
        self.transfer(target, PART_SIZE, |transfer| {
            transfer.download(Bringing { copy, dest, map: None, held: None }, &|_, _| {})
        })
    }

    /// Sends the video `cs2/{name}.mp4` of this PC as a clip, with a picture and its sidecar.
    fn clip(&self, target: &S3Target, name: &str) -> CloudCopy {
        let sound = "the test's own files and names are sound";
        let video = self.dir.join(format!("cs2/{name}.mp4"));
        let picture = self.file(&format!("cs2/{name}.jpg"), 20_000);
        let sidecar = self.dir.join(format!("cs2/{name}.json"));
        fs::write(&sidecar, SIDECAR).expect(sound);
        let (id, journal) = (Self::target_id(), self.journal(name));
        let sent = self.transfer(target, PART_SIZE, |transfer| {
            transfer.upload_clip(&ClipUpload {
                clip: ClipId::from_u128(7),
                target: &id,
                video: &video,
                picture: Some(&picture),
                input: None,
                sidecar: &sidecar,
                recording: false,
                journal: &journal,
                checksum: true,
            })
        });
        journal::remove(&journal).expect(sound);
        sent.expect("the test server takes the clip")
    }

    fn upload(
        &self,
        target: &dyn Target,
        video: &Path,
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
        self.transfer(target, part_size, |transfer| {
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
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Unfinished>, TargetError> {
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
    fn delete(&self, own: &Recorded) -> Result<(), TargetError> {
        self.inner.delete(own)
    }
    fn free_name(&self, name: &str) -> Result<String, TargetError> {
        self.inner.free_name(name)
    }
    fn is_once(&self, object: &str) -> bool {
        self.inner.is_once(object)
    }
    fn may_go_on(&self, object: &str) -> bool {
        self.inner.may_go_on(object)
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

/// Puts the small file `path` in the place of whatever `object` is, as a program of somebody else does.
fn replace(target: &S3Target, object: &str, path: &Path) {
    let sound = "the test's own files and names are sound";
    let bytes = fs::read(path).expect(sound);
    let len = u64::try_from(bytes.len()).expect(sound);
    let plan = ObjectPlan {
        name: object.to_owned(),
        is_full_name: true,
        size: ByteSize::from_bytes(len),
        part_size: ByteSize::from_bytes(PART_SIZE),
        checksum: false,
        over: None,
    };
    let session = target.begin(&plan, None).expect(sound);
    let (md5, mut body) = (Some(Md5::of(&bytes)), bytes.as_slice());
    let piece = Piece { number: 1, len, md5, crc64nvme: None, body: &mut body };
    target.send(&session, piece).expect("the test server takes the file");
}

fn remove(target: &S3Target, objects: &[String]) {
    for object in objects {
        let sound = "the test's own files and names are sound";
        let stat = target.stat(&RemoteRef::named(object.clone())).expect(sound);
        target.delete(&Recorded { object: object.clone(), stat }).expect(sound);
    }
}

/// The listing names the objects `stored` and no other, and `copy`'s with its size and `ETag`.
fn lists(target: &S3Target, stored: &[String], copy: &CloudCopy) {
    let listed = target.objects().expect("the test server lists its bucket");
    let mut names: Vec<_> = listed.iter().map(|listed| listed.object.clone()).collect();
    names.sort();
    assert_eq!(names, stored);
    let found =
        listed.iter().find(|listed| listed.object == copy.object).expect("the copy is listed");
    assert_eq!((found.size, bare_etag(&found.etag)), (copy.size, bare_etag(&copy.etag)));
    assert!(found.modified.ends_with('Z'), "{}", found.modified);
}

fn ids(uploads: &[Unfinished]) -> BTreeSet<String> {
    uploads.iter().filter_map(|upload| upload.session.upload_id.clone()).collect()
}

#[test]
#[ignore = "net: local s3 server"]
fn net_a_clip_goes_up_verified_and_reads_back_in_ranges() {
    let rig = Rig::new("clip");
    let probe = rig.target_with(false).check().unwrap();
    println!("connection test: {probe:?}");
    assert!(probe.can_delete, "the test keys may delete");
    let target = rig.target_with(probe.stores_crc64nvme);
    let large = usize::try_from(2 * PART_SIZE).unwrap() + 12_345;
    let mut stored = Vec::new();
    let mut copies = Vec::new();

    for (name, len) in [("small", 300 * 1024), ("large", large)] {
        let video = rig.file(&format!("cs2/{name}.mp4"), len);
        let copy = rig.clip(&target, name);
        let bytes = fs::read(&video).unwrap();

        // Verified: the size and the ETag that follows from the bytes, and the checksum.
        assert!(copy.verified, "{name}");
        assert_eq!(names::bare(&copy.object), format!("{}/cs2/{name}.mp4", rig.prefix));
        assert!(names::is_once(&copy.object), "{}", copy.object);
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
        let downloaded = rig.back(&target, &copy, &back);
        assert!(downloaded.unwrap().proven, "{name}");
        assert!(fs::read(&back).unwrap() == bytes, "{name}: the download is the file");
        let stamp = bsp_cloud::transfer::file_stamp(&back).unwrap();
        assert!(copy.matches_video(stamp.size, stamp.modified));
        stored.push(copy.object.clone());
        copies.push(copy);
    }

    stored.sort();
    lists(&target, &stored, &copies[0]);

    remove(&target, &stored);
    let gone = target.stat(&RemoteRef::named(copies[0].object.clone())).unwrap_err();
    assert_eq!(gone.problem, Problem::Missing);
}

#[test]
#[ignore = "net: local s3 server"]
fn net_a_video_sent_twice_is_two_objects_and_a_replaced_one_is_not_read() {
    let rig = Rig::new("twice");
    let target = rig.target();
    let bytes = fs::read(rig.file("cs2/small.mp4", 300 * 1024)).unwrap();
    let (first, second) = (rig.clip(&target, "small"), rig.clip(&target, "small"));
    assert_ne!(first.object, second.object);
    assert_eq!(names::bare(&first.object), names::bare(&second.object));

    // Somebody replaces the first one in the bucket: a read with the copy's ETag fails.
    replace(&target, &first.object, &rig.file("cs2/other.mp4", 200 * 1024));
    let mut into = vec![0_u8; 1000];
    let range = ByteRange { start: 0, len: 1000 };
    let replaced = target.read(&RemoteRef::of_copy(&first), range, &mut into);
    assert_eq!(replaced.unwrap_err().problem, Problem::Replaced, "If-Match on a replaced object");
    let back = rig.dir.join("back/cs2/replaced.mp4");
    let failed = rig.back(&target, &first, &back);
    assert!(matches!(failed, Err(TransferError::Target(_))) && !back.exists(), "{failed:?}");

    // The other one is what it was.
    assert!(rig.back(&target, &second, &back).unwrap().proven);
    assert!(fs::read(&back).unwrap() == bytes, "the download is the file");
    let beside = |copy: &CloudCopy, extension| copy.sibling(extension).unwrap();
    for copy in [first, second] {
        remove(&target, &[beside(&copy, "jpg"), beside(&copy, "json"), copy.object]);
    }
    assert_eq!(target.objects().unwrap(), [], "nothing is left");
}

#[test]
#[ignore = "net: local s3 server"]
fn net_a_killed_upload_resumes_and_sends_only_the_missing_parts() {
    let rig = Rig::new("kill");
    let target = rig.target();
    let len = usize::try_from(5 * SMALL_PART).unwrap() + 99;
    let video = rig.file("cs2/killed.mp4", len);
    let journal_path = rig.journal("killed");

    // The child uploads the same file, a part at a time, and dies when its third part is due.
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
    let object = journal.object;
    assert!(names::is_once(&object), "{object}");
    let of_video = object.strip_prefix(&format!("{}/", rig.prefix));
    let listed = ids(&target.unfinished(of_video).unwrap());
    assert!(listed.contains(&upload_id), "the upload is unfinished");

    let counting = Counting::new(&target, None);
    let uploaded = rig.upload(&counting, &video, SMALL_PART).unwrap();
    assert_eq!(counting.sends.load(Ordering::SeqCst), 4, "parts 3 to 6 and no other");
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (4, 2));
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(uploaded.remote.object, object, "the name it was given when it began");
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
    let mut rig = Rig::at(PathBuf::from(dir), prefix, false);
    rig.lanes = 1;
    let target = rig.target();
    let dying = Counting::new(&target, Some(3));
    let ended = rig.upload(&dying, &rig.dir.join("cs2/killed.mp4"), SMALL_PART);
    panic!("the upload ended without the kill: {ended:?}");
}

#[test]
#[ignore = "net: local s3 server"]
fn net_unfinished_uploads_no_journal_names_are_aborted() {
    let rig = Rig::new("leftovers");
    let target = rig.target();
    let plan = |name: &str| ObjectPlan {
        name: format!("cs2/{name}.mp4"),
        is_full_name: false,
        size: ByteSize::from_bytes(4 * SMALL_PART),
        part_size: ByteSize::from_bytes(SMALL_PART),
        checksum: false,
        over: None,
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

    // The sweep by object takes only what it is told to.
    let keep = BTreeSet::from([id(&second)]);
    let goes = |upload: &Unfinished| upload.session.upload_id == stray.upload_id;
    assert_eq!(abort_leftovers(&target, of_stray, &goes).unwrap(), 1);
    assert_eq!(ids(&target.unfinished(of_stray).unwrap()), keep);
    let resume = Resume { upload_id: id(&stray) };
    let gone = target.begin(&plan("stray"), Some(&resume)).unwrap_err();
    assert_eq!(gone.problem, Problem::Missing, "an aborted upload cannot be resumed");

    // An upload of a clip of that name has a name of its own and leaves that one alone.
    let video = rig.file("cs2/stray.mp4", usize::try_from(SMALL_PART).unwrap() + 5);
    let uploaded = rig.upload(&target, &video, SMALL_PART).unwrap();
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(ids(&target.unfinished(of_stray).unwrap()), keep);
    target.abort(&second).unwrap();
    assert_eq!(ids(&target.unfinished(of_kept).unwrap()), BTreeSet::from([id(&kept)]));
    target.abort(&kept).unwrap();
    assert_eq!(target.unfinished(of_kept).unwrap(), [], "nothing is left");
    remove(&target, &[uploaded.remote.object]);
}
