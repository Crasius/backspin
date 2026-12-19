//! The share target against a temp folder of the test's own as the "share": the copy
//! through the transfer, the resume after a cut, ranged reads, a proof that finds other bytes, a
//! folder that cannot be reached, the rename at the end and the hang-up.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use bsp_model::units::ByteSize;

use super::*;
use crate::transfer::TransferError;
use crate::transfer::test_support::{Bench, PART, bytes};
use crate::verify::{Crc64Nvme, Mismatch, Sent, Verdict, judge};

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

/// The share target with part `at` refused as a cut line would: the transfer stops there and
/// keeps its journal.
struct Cut<'a> {
    inner: &'a ShareTarget,
    at: u32,
}

impl Target for Cut<'_> {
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
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Session>, TargetError> {
        self.inner.unfinished(object)
    }
    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.inner.stat(remote)
    }
    fn read(&self, r: &RemoteRef, range: ByteRange, into: &mut [u8]) -> Result<usize, TargetError> {
        self.inner.read(r, range, into)
    }
    fn delete(&self, remote: &RemoteRef) -> Result<(), TargetError> {
        self.inner.delete(remote)
    }
    fn hang_up(&self) {
        self.inner.hang_up();
    }
}

/// A file changed on the share after its proof is no copy of what was sent: the next proof
/// reads it back and finds another `ETag` and CRC64NVME.
#[test]
fn a_file_changed_on_the_share_fails_its_proof() {
    let bench = Bench::new("share-proof");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 2500);
    let uploaded = bench.upload(&target, &video, true).unwrap();
    let sent = Sent {
        size: ByteSize::from_bytes(2500),
        etag: uploaded.remote.etag.clone().unwrap(),
        crc64nvme: uploaded.crc64nvme,
    };
    let held = folder.join("cs2").join("clip.mp4");
    let mut changed = fs::read(&held).unwrap();
    changed[1500] ^= 0xff;
    fs::write(&held, &changed).unwrap();
    let stat = target.stat(&uploaded.remote).unwrap();
    assert_eq!(judge(&sent, &stat), Verdict::Wrong(Mismatch::Etag));
    changed.truncate(2400);
    fs::write(&held, &changed).unwrap();
    let shorter = target.stat(&uploaded.remote).unwrap();
    assert_eq!(judge(&sent, &shorter), Verdict::Wrong(Mismatch::Size));
}

/// The proof's `ETag` is the one an S3 target gives the same bytes cut the same way, for one
/// piece and for several, so `verify` judges a share as it judges S3.
#[test]
fn the_proof_names_the_bytes_as_s3_does() {
    let bench = Bench::new("share-etag");
    let (_, target) = share(&bench);
    for (len, name) in [(800, "cs2/one.mp4"), (3500, "cs2/four.mp4")] {
        let data = bytes(len);
        let path = bench.file(&format!("share/{name}"), len);
        assert_eq!(fs::read(&path).unwrap(), data);
        let stat = target.stat(&RemoteRef::named(name.to_owned())).unwrap();
        let plan = PartPlan::cut(ByteSize::from_bytes(len as u64), PART);
        let md5s: Vec<Md5> = (1..=plan.count())
            .map(|n| plan.part(n).unwrap())
            .map(|r| {
                let at = |n: u64| usize::try_from(n).unwrap();
                Md5::of(&data[at(r.start)..at(r.start + r.len)])
            })
            .collect();
        assert_eq!(stat.etag, expected_etag(&md5s, plan.is_single()), "{name}");
        assert_eq!(stat.crc64nvme, Some(Crc64Nvme::of(&data)));
    }
}

/// An upload that began and wrote a part has only its temp file on the share; the sweep's
/// listing names it and its abort removes it. A piece whose bytes differ from its MD5 is
/// refused as damaged.
#[test]
fn an_unfinished_copy_is_a_temp_file_the_sweep_finds_and_removes() {
    let bench = Bench::new("share-temp");
    let (folder, target) = share(&bench);
    let plan = ObjectPlan {
        name: "cs2/clip.mp4".to_owned(),
        size: ByteSize::from_bytes(2000),
        part_size: ByteSize::from_bytes(PART),
        checksum: false,
    };
    let session = target.begin(&plan, None).unwrap();
    let data = bytes(1000);
    let mut body = data.as_slice();
    let piece =
        Piece { number: 1, len: 1000, md5: Md5::of(&data), crc64nvme: None, body: &mut body };
    target.send(&session, piece).unwrap();
    assert!(!folder.join("cs2").join("clip.mp4").exists(), "never the final name");
    let listed = target.unfinished(None).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((&listed[0].object, &listed[0].upload_id), (&plan.name, &session.upload_id));
    assert_eq!(target.unfinished(Some("cs2/other.mp4")).unwrap().len(), 0);

    let mut damaged = data.as_slice();
    let wrong = Md5::of(b"other bytes");
    let piece = Piece { number: 2, len: 1000, md5: wrong, crc64nvme: None, body: &mut damaged };
    assert_eq!(target.send(&session, piece).unwrap_err().problem, Problem::Damaged);

    target.abort(&listed[0]).unwrap();
    assert_eq!(files_under(&folder), Vec::<String>::new());
    assert_eq!(target.abort(&listed[0]).unwrap_err().problem, Problem::Missing);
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
    assert!(checked.what.contains("was not found"), "{}", checked.what);
    let plan = ObjectPlan {
        name: "cs2/clip.mp4".to_owned(),
        size: ByteSize::from_bytes(10),
        part_size: ByteSize::from_bytes(PART),
        checksum: false,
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
    assert_eq!(target.check(), Ok(Probe { can_delete: true, stores_crc64nvme: true }));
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
        size: ByteSize::from_bytes(len),
        part_size: ByteSize::from_bytes(len),
        checksum: false,
    };
    let session = target.begin(&plan, None).unwrap();
    let data = vec![1_u8; 2 * files::STEP];
    let mut body = HangsUp { bytes: data.as_slice(), target: &target };
    let piece = Piece { number: 1, len, md5: Md5::of(&data), crc64nvme: None, body: &mut body };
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
