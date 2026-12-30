//! The share target against a temp folder of the test's own as the "share": the copy
//! through the transfer, the resume after a cut, ranged reads, a proof that finds other bytes, a
//! folder that cannot be reached, the rename at the end and the hang-up.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_model::time::Clock;
use bsp_model::units::{Bitrate, ByteSize};

use super::*;
use crate::limit::Limit;
use crate::transfer::TransferError;
use crate::transfer::test_support::{Bench, PART, bytes};
use crate::verify::{Crc64Nvme, Md5, Mismatch, Sent, Verdict, judge};
use crate::wait::StepClock;

/// The bench's share folder and a target on it that cuts as the bench does.
fn share(bench: &Bench) -> (PathBuf, ShareTarget) {
    let folder = bench.path("share");
    fs::create_dir_all(&folder).unwrap();
    let target = ShareTarget::new(&folder.to_string_lossy(), None).unwrap().with_part_size(PART);
    (folder, target)
}

/// Every file under `folder`, by its path under it with `/`.
fn files_under(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else {
                let relative = path.strip_prefix(folder).unwrap().to_string_lossy();
                found.push(relative.replace('\\', "/"));
            }
        }
    }
    found.sort();
    found
}

/// A copy in four parts goes through the transfer, is proven by reading it back (size, the
/// parts' `ETag`, CRC64NVME), lies under its final name with no temp file beside it and reads
/// in any range.
#[test]
fn a_clip_is_copied_proven_by_reading_it_back_and_read_in_ranges() {
    let bench = Bench::new("share-copy");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 3500);
    let uploaded = bench.upload(&target, &video, true).unwrap();
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (4, 0));
    assert_eq!(files_under(&folder), ["cs2/clip.mp4"], "no temp file stays");
    let held = fs::read(folder.join("cs2").join("clip.mp4")).unwrap();
    assert_eq!(held, bytes(3500));
    assert_eq!(uploaded.crc64nvme, Some(Crc64Nvme::of(&held)));

    let remote = uploaded.remote;
    let mut into = vec![0_u8; 600];
    let read = target.read(&remote, ByteRange { start: 1200, len: 500 }, &mut into).unwrap();
    assert_eq!(into.get(..read), bytes(3500).get(1200..1700), "500 bytes from 1200");
    let tail = target.read(&remote, ByteRange { start: 3300, len: 900 }, &mut into).unwrap();
    assert_eq!(tail, 200, "fewer at the end");
    let past = target.read(&remote, ByteRange { start: 3500, len: 1 }, &mut into).unwrap_err();
    assert_eq!(past.problem, Problem::PastEnd);
}

/// A copy cut after its second part keeps its temp file and its journal; the next run reads the
/// two parts back from the temp file, agrees with the journal and sends only the other two.
#[test]
fn a_cut_copy_resumes_from_the_parts_its_temp_file_holds() {
    let bench = Bench::new("share-resume");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 3500);
    let cut = Cut { inner: &target, at: 3 };
    let failed = bench.upload(&cut, &video, true).unwrap_err();
    assert!(matches!(failed, TransferError::Target(ref e) if e.is(Problem::KeysRefused)));
    assert!(bench.journal().exists(), "the journal stays for the resume");
    let left = files_under(&folder);
    assert!(
        left.len() == 1 && left[0].starts_with("cs2/clip.mp4.bsppart-"),
        "only a temp file, never the final name: {left:?}"
    );

    // A target of a new run knows nothing of the first one's uploads but what the share holds.
    let (_, fresh) = share(&bench);
    let uploaded = bench.upload(&fresh, &video, true).unwrap();
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (2, 2));
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(files_under(&folder), ["cs2/clip.mp4"]);
    assert_eq!(fs::read(folder.join("cs2").join("clip.mp4")).unwrap(), bytes(3500));
}

/// A file whose sidecar names another clip is that clip's, whatever put it there: the upload of a
/// clip of the same name replaces neither the video nor what lies beside it, and says so before the
/// first byte. The clip's own files are replaced as ever.
#[test]
fn a_file_of_another_clip_is_never_replaced() {
    let bench = Bench::new("share-foreign");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 3500);
    let there = folder.join("cs2");
    fs::create_dir_all(&there).unwrap();
    fs::write(there.join("clip.mp4"), b"theirs").unwrap();
    let theirs = Bench::SIDECAR.replace(r#""id":"7""#, r#""id":"8""#);
    fs::write(there.join("clip.json"), &theirs).unwrap();
    let refused = bench.upload(&target, &video, true);
    assert_eq!(fs::read(there.join("clip.mp4")).unwrap(), b"theirs");
    let refused = refused.unwrap_err();
    assert!(matches!(refused, TransferError::Target(ref e) if e.is(Problem::Rejected)));
    assert_eq!(files_under(&folder), ["cs2/clip.json", "cs2/clip.mp4"], "nothing began");
    assert_eq!(target.names("cs2/clip.mp4", Bench::CLIP), Ok(false));

    // The other clip came while the upload was under way.
    fs::remove_file(there.join("clip.json")).unwrap();
    let plan = ObjectPlan {
        name: "cs2/clip.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(800),
        part_size: ByteSize::from_bytes(PART),
        checksum: false,
        clip: Some(Bench::CLIP),
    };
    let session = target.begin(&plan, None).unwrap();
    let data = bytes(800);
    let (md5, mut body) = (Md5::of(&data), data.as_slice());
    let piece = Piece { number: 1, len: 800, md5: Some(md5), crc64nvme: None, body: &mut body };
    let sent = target.send(&session, piece).unwrap();
    fs::write(there.join("clip.json"), &theirs).unwrap();
    assert_eq!(target.finish(&session, &[sent], None).unwrap_err().problem, Problem::Rejected);
    assert_eq!(fs::read(there.join("clip.mp4")).unwrap(), b"theirs");
    target.abort(&session).unwrap();

    fs::write(there.join("clip.json"), Bench::SIDECAR).unwrap();
    assert_eq!(target.names("cs2/clip.mp4", Bench::CLIP), Ok(true));
    bench.upload(&target, &video, true).unwrap();
    assert_eq!(fs::read(there.join("clip.mp4")).unwrap(), bytes(3500));
}

/// Regression: a delete took what lay under the name. A newer cut of the same clip that another PC put
/// there stays, also one as long and written at the same time, and so does whatever anybody writes to
/// the file; the recorded file goes, and without a word of its sum where nobody touched it.
#[test]
fn a_delete_takes_the_recorded_file_and_no_other_one() {
    let bench = Bench::new("share-delete");
    let (folder, target) = share(&bench);
    let there = folder.join("cs2").join("clip.mp4");
    let send = |len| {
        let video = bench.file("clips/cs2/clip.mp4", len);
        let remote = bench.upload(&target, &video, true).unwrap().remote;
        let stat = target.stat(&remote).unwrap();
        assert!(remote.version.is_some() && stat.version == remote.version);
        Recorded { object: remote.object, stat }
    };
    let first = send(3500);
    let second = send(1800);
    assert_eq!(target.delete(&first).unwrap_err().problem, Problem::Replaced);
    assert_eq!(fs::read(&there).unwrap(), bytes(1800), "the newer cut is another PC's");

    let mut other = bytes(1800);
    other[1200] ^= 1;
    let written = fs::metadata(&there).unwrap().modified().unwrap();
    fs::write(&there, &other).unwrap();
    fs::File::options().write(true).open(&there).unwrap().set_modified(written).unwrap();
    assert_eq!(target.delete(&second).unwrap_err().problem, Problem::Replaced);
    assert_eq!(fs::read(&there).unwrap(), other, "as long and as old, and another one");

    // A backup program that touches the file leaves its bytes, and those are what was recorded.
    fs::write(&there, bytes(1800)).unwrap();
    target.delete(&second).unwrap();
    assert!(!there.exists());
    assert_eq!(target.delete(&second).unwrap_err().problem, Problem::Missing);

    // Nobody touched this one: a record whose sum is nonsense shows that it is not read back.
    let mut own = send(1800);
    own.stat.crc64nvme = Some(1);
    target.delete(&own).unwrap();
    assert!(!there.exists());
    fs::write(&there, b"").unwrap();
    let nothing = Recorded { object: own.object, ..Recorded::default() };
    assert_eq!(target.delete(&nothing).unwrap_err().problem, Problem::Replaced, "says nothing");
}

/// While somebody writes the file, it is neither deleted nor taken for the recorded one.
#[test]
fn a_file_somebody_has_open_stays() {
    let bench = Bench::new("share-open");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 1800);
    let remote = bench.upload(&target, &video, true).unwrap().remote;
    let own = Recorded { object: remote.object.clone(), stat: target.stat(&remote).unwrap() };
    let there = folder.join("cs2").join("clip.mp4");
    let open = fs::File::options().write(true).open(&there).unwrap();
    assert_eq!(target.delete(&own).unwrap_err().class(), crate::target::ErrorClass::Later);
    assert!(there.exists());
    drop(open);
    target.delete(&own).unwrap();
    assert!(!there.exists());
}

/// Whose a video is says the sidecar beside it alone; without one, or with one that does not read, it
/// is somebody else's.
#[test]
fn a_video_without_a_sidecar_that_reads_is_nobodys() {
    let bench = Bench::new("share-names");
    let (folder, target) = share(&bench);
    let there = folder.join("cs2");
    let names = || target.names("cs2/clip.mp4", Bench::CLIP);
    assert_eq!(names(), Ok(true), "nothing is there");
    fs::create_dir_all(&there).unwrap();
    fs::write(there.join("clip.mp4"), b"video").unwrap();
    assert_eq!(names(), Ok(false));
    fs::write(there.join("clip.json"), b"{\"id\":").unwrap();
    assert_eq!(names(), Ok(false));
    fs::write(there.join("clip.json"), Bench::SIDECAR).unwrap();
    assert_eq!(names(), Ok(true));
}

/// The share target with part `at` refused as a cut line would: the transfer stops there and
/// keeps its journal.
struct Cut<'a> {
    inner: &'a ShareTarget,
    at: u32,
}

impl Target for Cut<'_> {
    fn proof(&self) -> Proof {
        self.inner.proof()
    }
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
        if piece.number == self.at {
            return Err(TargetError::new(Problem::KeysRefused, "access denied"));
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
    fn read(&self, r: &RemoteRef, range: ByteRange, into: &mut [u8]) -> Result<usize, TargetError> {
        self.inner.read(r, range, into)
    }
    fn delete(&self, own: &Recorded) -> Result<(), TargetError> {
        self.inner.delete(own)
    }
    fn hang_up(&self) {
        self.inner.hang_up();
    }
}

/// A file changed on the share after its proof is no copy of what was sent: the next proof
/// reads it back and finds another CRC64NVME.
#[test]
fn a_file_changed_on_the_share_fails_its_proof() {
    let bench = Bench::new("share-proof");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 2500);
    let uploaded = bench.upload(&target, &video, true).unwrap();
    let sent = Sent { size: ByteSize::from_bytes(2500), etag: None, crc64nvme: uploaded.crc64nvme };
    let held = folder.join("cs2").join("clip.mp4");
    let mut changed = fs::read(&held).unwrap();
    changed[1500] ^= 0xff;
    fs::write(&held, &changed).unwrap();
    let stat = target.stat(&uploaded.remote).unwrap();
    assert_eq!(judge(&sent, &stat), Verdict::Wrong(Mismatch::Checksum));
    changed.truncate(2400);
    fs::write(&held, &changed).unwrap();
    let shorter = target.stat(&uploaded.remote).unwrap();
    assert_eq!(judge(&sent, &shorter), Verdict::Wrong(Mismatch::Size));
}

/// A copy an earlier build made is named as an S3 target names the same bytes, in one piece or in
/// parts, and is proven by that; one of today by its checksum.
#[test]
fn a_copy_of_an_earlier_build_is_still_proven_by_the_name_it_has() {
    let bench = Bench::new("share-etag");
    let (_, target) = share(&bench);
    let data = bytes(800);
    bench.file("share/cs2/one.mp4", 800);
    bench.file("share/cs2/two.mp4", 1800);
    let stat = |name: &str, etag: Option<String>| {
        target.stat(&RemoteRef { etag, ..RemoteRef::named(format!("cs2/{name}.mp4")) }).unwrap()
    };
    let one = expected_etag(&[Md5::of(&data)], true);
    let more = bytes(1800);
    let two = expected_etag(&[Md5::of(&more[..1000]), Md5::of(&more[1000..])], false);
    assert_eq!(stat("one", Some(one.clone())).etag, one);
    assert_eq!(stat("two", Some(two.clone())).etag, two);
    let today = stat("one", None);
    assert_eq!(today.crc64nvme, Some(Crc64Nvme::of(&data)));
    assert_eq!(today.etag, mark_of(Crc64Nvme::of(&data)));
}

/// An upload that began and wrote a part has only its temp file on the share; the sweep's
/// listing names it and its abort removes it. A piece whose bytes differ from its checksum is
/// refused as damaged.
#[test]
fn an_unfinished_copy_is_a_temp_file_the_sweep_finds_and_removes() {
    let bench = Bench::new("share-temp");
    let (folder, target) = share(&bench);
    let plan = ObjectPlan {
        name: "cs2/clip.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(2000),
        part_size: ByteSize::from_bytes(PART),
        checksum: false,
        clip: None,
    };
    let session = target.begin(&plan, None).unwrap();
    let data = bytes(1000);
    let mut body = data.as_slice();
    let piece =
        Piece { number: 1, len: 1000, md5: Some(Md5::of(&data)), crc64nvme: None, body: &mut body };
    target.send(&session, piece).unwrap();
    assert!(!folder.join("cs2").join("clip.mp4").exists(), "never the final name");
    let listed = target.unfinished(None).unwrap();
    assert_eq!(listed.len(), 1);
    let listed = &listed[0].session;
    assert_eq!((&listed.object, &listed.upload_id), (&plan.name, &session.upload_id));
    assert_eq!(target.unfinished(Some("cs2/other.mp4")).unwrap().len(), 0);

    let mut damaged = data.as_slice();
    let wrong = Some(Crc64Nvme::of(b"other bytes"));
    let piece = Piece { number: 2, len: 1000, md5: None, crc64nvme: wrong, body: &mut damaged };
    assert_eq!(target.send(&session, piece).unwrap_err().problem, Problem::Damaged);

    target.abort(listed).unwrap();
    assert_eq!(files_under(&folder), Vec::<String>::new());
    assert_eq!(target.abort(listed).unwrap_err().problem, Problem::Missing);
}

/// A folder that is not there cannot be reached: the test says so, and an upload waits as for
/// a server that does not answer, instead of making the folder anew.
#[test]
fn a_folder_that_is_gone_is_unreachable_and_never_made_anew() {
    let bench = Bench::new("share-gone");
    let gone = bench.path("no-share");
    let target = ShareTarget::new(&gone.to_string_lossy(), None).unwrap();
    let checked = target.check().unwrap_err();
    assert_eq!(checked.problem, Problem::Unreachable);
    assert!(checked.what.source().contains("was not found"), "{checked}");
    let plan = ObjectPlan {
        name: "cs2/clip.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(10),
        part_size: ByteSize::from_bytes(PART),
        checksum: false,
        clip: None,
    };
    assert_eq!(target.begin(&plan, None).unwrap_err().problem, Problem::Unreachable);
    assert!(!gone.exists(), "not made");
    let read = target.stat(&RemoteRef::named("cs2/clip.mp4".to_owned())).unwrap_err();
    assert_eq!(read.problem, Problem::Unreachable, "the folder's trouble, not the object's");
}

/// The test of a folder writes, reads back and removes a file of its own; nothing stays.
#[test]
fn the_test_writes_reads_back_and_removes_its_own_file() {
    let bench = Bench::new("share-check");
    let (folder, target) = share(&bench);
    assert_eq!(
        target.check(),
        Ok(Probe { can_delete: true, stores_crc64nvme: true, proof: Proof::Checksum })
    );
    assert_eq!(files_under(&folder), Vec::<String>::new());
    assert!(target.free_space().unwrap() > ByteSize::from_bytes(0));
}

/// A hang-up ends a write in flight at its next step, as [`Problem::Stopped`].
#[test]
fn a_hang_up_stops_a_write_in_flight() {
    let bench = Bench::new("share-hang-up");
    let (_, target) = share(&bench);
    let len = (2 * files::STEP) as u64;
    let plan = ObjectPlan {
        name: "cs2/big.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(len),
        part_size: ByteSize::from_bytes(len),
        checksum: false,
        clip: None,
    };
    let session = target.begin(&plan, None).unwrap();
    let data = vec![1_u8; 2 * files::STEP];
    let mut body = HangsUp { bytes: data.as_slice(), target: &target };
    let piece =
        Piece { number: 1, len, md5: Some(Md5::of(&data)), crc64nvme: None, body: &mut body };
    assert_eq!(target.send(&session, piece).unwrap_err().problem, Problem::Stopped);
}

/// A body that hangs its target up while it is read.
struct HangsUp<'a> {
    bytes: &'a [u8],
    target: &'a ShareTarget,
}

impl Read for HangsUp<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.target.hang_up();
        self.bytes.read(buf)
    }
}

/// What goes to a share and what comes back is paid for as on a connection. The clock stands still,
/// so there is what a rest leaves and not a byte more.
#[test]
fn a_copy_and_its_proof_use_up_the_users_limits() {
    const LEN: u32 = 6 * 4096;
    let bench = Bench::new("share-limit");
    let (_, mut target) = share(&bench);
    let clock = StepClock::new();
    let limits = Limits::on(&(Arc::new(clock.clone()) as Arc<dyn Clock>), &clock.timing());
    // Sixty milliseconds of it are the copy.
    let rate = Bitrate::from_bps(LEN * 8 / 6 * 100);
    limits.up.set(Some(rate));
    limits.down.set(Some(rate));
    target.limits = limits.clone();
    let target = target.with_part_size(u64::from(LEN));
    let plan = ObjectPlan {
        name: "clip.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(LEN.into()),
        part_size: ByteSize::from_bytes(LEN.into()),
        checksum: false,
        clip: None,
    };
    let session = target.begin(&plan, None).unwrap();
    let data = bytes(usize::try_from(LEN).unwrap());
    let mut body = data.as_slice();
    let len = LEN.into();
    let piece =
        Piece { number: 1, len, md5: Some(Md5::of(&data)), crc64nvme: None, body: &mut body };
    let sent = target.send(&session, piece).unwrap();
    let remote = target.finish(&session, &[sent], None).unwrap();
    // The next byte goes, the one after it waits for its turn.
    let used_up = |limit: &Limit| limit.pay(1, &|| true) && !limit.pay(1, &|| true);
    assert!(used_up(&limits.up), "the copy");
    let sum = Some(Crc64Nvme::of(&data));
    assert_eq!(target.stat(&remote).unwrap().crc64nvme, sum, "a look, which reads nothing");
    assert_eq!(target.stat(&remote).unwrap().crc64nvme, sum);
    assert!(used_up(&limits.down), "what was read back, once");
}

/// The look right after an upload is for that file alone: one that changed since is read, and so is
/// one that is asked for again.
#[test]
fn a_look_takes_no_file_for_the_one_that_was_written() {
    let bench = Bench::new("share-look");
    let (folder, target) = share(&bench);
    // Parts of whole pages go past the cache; the last one ends within a page.
    let target = target.with_part_size(8192);
    let data = bytes(20_000);
    let plan = ObjectPlan {
        name: "cs2/clip.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(20_000),
        part_size: ByteSize::from_bytes(8192),
        checksum: true,
        clip: None,
    };
    let place = folder.join("cs2").join("clip.mp4");
    for is_changed in [false, true] {
        let session = target.begin(&plan, None).unwrap();
        let sent: Vec<_> = (1..)
            .zip(data.chunks(8192))
            .map(|(number, own)| {
                let (mut body, len) = (own, own.len() as u64);
                let piece = Piece { number, len, md5: None, crc64nvme: None, body: &mut body };
                target.send(&session, piece).unwrap()
            })
            .collect();
        let remote = target.finish(&session, &sent, None).unwrap();
        assert!(fs::read(&place).unwrap() == data, "whole, and no page's rest behind it");
        let mut there = data.clone();
        if is_changed {
            there[9000] ^= 1;
            let later = fs::metadata(&place).unwrap().modified().unwrap();
            fs::write(&place, &there).unwrap();
            let later = later + std::time::Duration::from_secs(2);
            fs::File::options().write(true).open(&place).unwrap().set_modified(later).unwrap();
        }
        let sum = Some(Crc64Nvme::of(&there));
        assert_eq!(target.stat(&remote).unwrap().crc64nvme, sum, "changed: {is_changed}");
        // A program that puts the time back deceives a look, and no reading.
        let time = fs::metadata(&place).unwrap().modified().unwrap();
        there[1] ^= 1;
        fs::write(&place, &there).unwrap();
        fs::File::options().write(true).open(&place).unwrap().set_modified(time).unwrap();
        assert_eq!(target.stat(&remote).unwrap().crc64nvme, Some(Crc64Nvme::of(&there)));
    }
}

#[test]
fn a_folder_is_a_unc_path_with_a_share_or_a_drives_folder() {
    let folder = folder_of;
    assert_eq!(
        folder(" //nas/clips/backspin/ "),
        Some((PathBuf::from(r"\\nas\clips\backspin"), Some(r"\\nas\clips".to_owned())))
    );
    assert_eq!(
        folder(r"\\nas\clips"),
        Some((PathBuf::from(r"\\nas\clips"), Some(r"\\nas\clips".to_owned())))
    );
    assert_eq!(folder(r"Z:\clips\"), Some((PathBuf::from(r"Z:\clips"), None)));
    assert_eq!(folder("z:"), Some((PathBuf::from(r"z:\"), None)));
    for refused in ["", r"\\nas", r"\\nas\", "clips", r"\\nas\clips\..\x", "1:"] {
        assert_eq!(folder(refused), None, "{refused:?}");
        assert!(ShareTarget::new(refused, None).is_err());
    }
    let target = ShareTarget::new(r"\\nas\clips", None).unwrap();
    assert_eq!(target.path_of("cs2/a.mp4").unwrap(), PathBuf::from(r"\\nas\clips\cs2\a.mp4"));
    for name in ["../x.mp4", "cs2//a.mp4", "./a.mp4", ""] {
        assert_eq!(target.path_of(name).unwrap_err().problem, Problem::Rejected, "{name:?}");
    }
}
