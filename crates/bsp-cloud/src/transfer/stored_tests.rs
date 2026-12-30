use std::fs;

use bsp_model::ids::ClipId;

use super::super::test_support::{Bench, PART, bytes};
use super::super::{ClipUpload, Transfer, TransferError};
use super::*;
use crate::journal::Journal;
use crate::target::Problem;
use crate::target::fake::{Call, FakeTarget, ROOT};
use crate::target::share::ShareTarget;

/// A clip of `len` bytes that is only at `x`.
struct Away {
    bench: Bench,
    x: FakeTarget,
    y: FakeTarget,
    copy: CloudCopy,
    bytes: Vec<u8>,
}

impl Away {
    fn new(name: &str, len: usize) -> Self {
        let bench = Bench::new(name);
        let (x, y) = (FakeTarget::new(), FakeTarget::new());
        x.no_checksums();
        y.no_checksums();
        let video = bench.file("cs2/clip.mp4", len);
        let copy = bench.upload_to(&x, &video);
        assert!(copy.verified && copy.crc64nvme.is_none());
        fs::remove_file(&video).unwrap();
        fs::remove_file(bench.journal()).unwrap();
        Self { bench, x, y, copy, bytes: bytes(len) }
    }

    /// The clip goes from `x` to `y`.
    fn goes(&self) -> Result<CloudCopy, TransferError> {
        self.relays((&self.x, &self.copy), &self.y)
    }

    fn relays(
        &self,
        (at, copy): (&dyn Target, &CloudCopy),
        to: &dyn Target,
    ) -> Result<CloudCopy, TransferError> {
        let video = self.bench.path("cs2/clip.mp4");
        let (id, journal) = (Bench::target_id(), self.bench.journal());
        self.bench.with(to, |transfer| {
            let stored = Some(Stored { at, copy });
            let lanes = std::sync::Arc::clone(&transfer.lanes);
            Transfer { lanes, stored, ..*transfer }.upload_clip(&ClipUpload {
                clip: ClipId::from_u128(7),
                target: &id,
                video: &video,
                picture: None,
                input: None,
                sidecar: &video.with_extension("json"),
                recording: false,
                journal: &journal,
                checksum: true,
            })
        })
    }

    fn lies_at_y(&self) -> Option<Vec<u8>> {
        assert!(!self.bench.path("cs2/clip.mp4").exists(), "no byte of the video on this PC");
        self.y.object(&format!("{ROOT}/cs2/clip.mp4"))
    }
}

fn failed(problem: Problem) -> TargetError {
    TargetError::new(problem, "x says no")
}

/// Of one piece, of several, and to a target with a checksum of its own.
#[test]
fn a_copy_goes_up_right_from_another_target() {
    for (len, proof) in
        [(700, Proof::Ahead), (4500, Proof::Ahead), (4500, Proof::Checksum), (700, Proof::Checksum)]
    {
        let mut away = Away::new("stored", len);
        if proof == Proof::Checksum {
            away.y = FakeTarget::new();
            away.y.proves_by(proof);
        }
        let now = away.goes().unwrap();
        assert!(now.verified, "{len} {proof:?}");
        assert_eq!(away.lies_at_y().unwrap(), away.bytes);
        assert_eq!((now.size, now.file_modified), (away.copy.size, away.copy.file_modified));
        assert_eq!(now.etag, away.copy.etag, "the same cut gives the same ETag");
    }
}

/// Regression: a share names a file by its checksum and not by an MD5, so a video that came from a
/// bucket was held against the wrong kind of `ETag`, and no move to a share counted as proven.
#[test]
fn a_copy_goes_from_a_bucket_to_a_share_to_another_and_back_and_is_proven_each_time() {
    for len in [700, 4500] {
        let away = Away::new("stored-share", len);
        let share = |name: &str| {
            let folder = away.bench.path(name);
            fs::create_dir_all(&folder).unwrap();
            ShareTarget::new(&folder.to_string_lossy(), None).unwrap().with_part_size(PART)
        };
        let (first, second) = (share("first"), share("second"));
        let ways: [(&dyn Target, &dyn Target); 3] =
            [(&away.x, &first), (&first, &second), (&second, &away.y)];
        let mut copy = away.copy.clone();
        for (from, to) in ways {
            let now = away.relays((from, &copy), to).unwrap();
            assert!(now.verified, "{len}: {now:?}");
            fs::remove_file(away.bench.journal()).unwrap();
            copy = now;
        }
        assert_eq!(away.lies_at_y().unwrap(), away.bytes);
    }
}

/// A line that breaks costs the rest of the part. What the copy's target refuses for good ends the
/// upload with its word, and nothing of it stays at the other one.
#[test]
fn a_failure_of_the_copys_target_is_told_as_its_own() {
    let away = Away::new("stored-broken", 4500);
    away.x.fail_next(Call::Read, 2, &failed(Problem::Unreachable));
    assert!(away.goes().unwrap().verified);
    assert_eq!(away.lies_at_y().unwrap(), away.bytes);

    for (problem, stays) in [(Problem::Replaced, false), (Problem::KeysRefused, true)] {
        let away = Away::new("stored-refused", 4500);
        away.x.fail_next(Call::Read, 1, &failed(problem));
        let error = away.goes().unwrap_err();
        assert!(matches!(&error, TransferError::Source(own) if own.is(problem)), "{error:?}");
        assert_eq!(away.lies_at_y(), None);
        let is_begun = !away.y.unfinished(None).unwrap().is_empty();
        assert_eq!((is_begun, away.bench.journal().exists()), (stays, stays), "{problem:?}");
    }
}

/// What came is not what the copy records: it never becomes an object, of one piece or of several.
#[test]
fn bytes_that_are_not_the_copys_make_no_object() {
    for len in [700, 4500] {
        let mut away = Away::new("stored-other", len);
        let mut other = away.bytes.clone();
        other[600] ^= 1;
        let object = away.x.put_object(&away.copy.object, &other);
        // The read asks for this one, so its target has nothing to refuse.
        let etag = std::mem::replace(&mut away.copy.etag, object.stat.etag.clone());
        away.copy.crc64nvme = Some(Crc64Nvme::of(&away.bytes));
        let error = away.goes().unwrap_err();
        assert!(matches!(error, TransferError::WrongCopy(_)), "{error:?}");
        assert_eq!(away.lies_at_y(), None);
        assert_eq!(away.y.unfinished(None).unwrap().len(), 0);
        assert_ne!(etag, object.stat.etag);
    }
}

/// A part that arrives as something else goes again, and the object is made of the right one.
#[test]
fn a_part_that_arrived_damaged_goes_again() {
    let away = Away::new("stored-damaged", 4500);
    away.y.damage_next(true);
    assert!(away.goes().unwrap().verified);
    assert_eq!(away.y.sent_parts(), [1, 1, 2, 3, 4, 5, 1], "the last one is the sidecar");
    assert_eq!(away.lies_at_y().unwrap(), away.bytes);
}

/// A bucket that wants the MD5 ahead gets it from the next try on, without a failure.
#[test]
fn a_target_that_wants_the_md5_ahead_gets_it() {
    let away = Away::new("stored-md5", 4500);
    away.y.wants_md5();
    let now = away.goes().unwrap();
    assert!(now.verified);
    assert_eq!(away.bench.progress.bytes().0, 4500 + sidecar_len());
    assert_eq!(away.lies_at_y().unwrap(), away.bytes);
}

fn sidecar_len() -> u64 {
    u64::try_from(Bench::SIDECAR.len()).unwrap()
}

/// What is at the target already is neither read nor sent again.
#[test]
fn an_upload_from_a_copy_goes_on_with_the_parts_it_lacks() {
    let away = Away::new("stored-resume", 4500);
    // Two parts go, then the copy's target asks for the user.
    away.x.meanwhile(Call::Read, |_| {});
    away.x.meanwhile(Call::Read, |_| {});
    away.x.meanwhile(Call::Read, |x| x.fail_next(Call::Read, 1, &failed(Problem::KeysRefused)));
    let first = away.goes().unwrap_err();
    assert!(matches!(first, TransferError::Source(own) if own.is(Problem::KeysRefused)));
    assert_eq!(Journal::load(&away.bench.journal()).unwrap().parts.len(), 2);
    assert!(away.goes().unwrap().verified);
    assert_eq!(away.y.sent_parts(), [1, 2, 3, 4, 5, 1], "the last one is the sidecar");
    assert_eq!(away.lies_at_y().unwrap(), away.bytes);
}

/// A file is the copy's only when every byte of it is: by the parts' MD5s and by a checksum.
#[test]
fn a_file_is_held_against_what_the_copy_records() {
    for is_checked in [false, true] {
        let mut away = Away::new("stored-file", 4500);
        if is_checked {
            away.copy.crc64nvme = Some(Crc64Nvme::of(&away.bytes));
        } else {
            // As the product cuts it: one part.
            away.copy.etag = Md5::of(&away.bytes).to_string();
        }
        let video = away.bench.file("cs2/there.mp4", 4500);
        let holds = |video: &Path| holds_video(&away.copy, video, &away.bench.wait).unwrap();
        assert!(holds(&video), "checksum: {is_checked}");
        let mut other = away.bytes.clone();
        other[4000] ^= 1;
        fs::write(&video, &other).unwrap();
        assert!(!holds(&video), "another byte, checksum: {is_checked}");
        fs::write(&video, &other[..4499]).unwrap();
        assert!(!holds(&video), "a byte less");
    }
}
