use std::fs;
use std::path::PathBuf;

use super::super::test_support::{Bench, PART, bytes};
use super::super::{ClipUpload, Transfer, TransferError};
use super::*;
use crate::journal::Journal;
use crate::target::fake::{Call, FakeTarget, ROOT};
use crate::target::share::ShareTarget;
use crate::target::{Problem, names};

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

    /// The video here has these bytes from now on.
    fn has_here(&self, video: &[u8]) -> PathBuf {
        let file = self.bench.file("cs2/clip.mp4", 1);
        fs::write(&file, video).unwrap();
        file
    }

    /// The `file` here goes to `y`, as one that has to be the video of the copy.
    fn goes_from_here(&self, file: &Path) -> Result<CloudCopy, TransferError> {
        let (id, journal) = (Bench::target_id(), self.bench.journal());
        self.bench.with(&self.y, |transfer| {
            let lanes = std::sync::Arc::clone(&transfer.lanes);
            Transfer { lanes, like: Some(&self.copy), ..*transfer }.upload_clip(&ClipUpload {
                clip: Bench::clip(),
                target: &id,
                video: file,
                recording: false,
                journal: &journal,
                checksum: false,
            })
        })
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
            let like = Some(copy);
            Transfer { lanes, stored, like, ..*transfer }.upload_clip(&ClipUpload {
                clip: Bench::clip(),
                target: &id,
                video: &video,
                recording: false,
                journal: &journal,
                checksum: true,
            })
        })
    }

    fn lies_at_y(&self) -> Option<Vec<u8>> {
        assert!(!self.bench.path("cs2/clip.mp4").exists(), "no byte of the video on this PC");
        let is_it = |own: &String| names::bare(own) == format!("{ROOT}/cs2/clip.mp4");
        self.y.objects().into_iter().find(is_it).and_then(|own| self.y.object(&own))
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

/// Regression: only the product's own cut was known, so a clip that another build sent in parts of 5 MiB, or
/// whole though it is longer than a part, could not be moved, compared or taken for the same video.
#[test]
fn a_copy_that_was_cut_otherwise_goes_as_it_was_cut() {
    const SMALL: usize = 5 << 20;
    for (len, cut, parts) in [(SMALL + 5, Some(SMALL), 2), (4500, None, 1)] {
        let mut away = Away::new("stored-cut", 700);
        away.bytes = bytes(len);
        let stored = away.x.put_in_parts("clips/cs2/other.mp4", &away.bytes, cut);
        assert_eq!(count_of_parts(&bare_etag(&stored.stat.etag)), cut.map(|_| parts));
        (away.copy.object, away.copy.etag) = (stored.object, stored.stat.etag);
        away.copy.size = stored.stat.size;
        let now = away.goes().unwrap();
        assert!(now.verified && now.etag == away.copy.etag, "{now:?}");
        let sent: Vec<u32> = (1..=parts).chain([1]).collect();
        assert_eq!(away.y.sent_parts(), sent, "the last one is the sidecar");
        let there = away.lies_at_y().unwrap();
        assert!(there.iter().eq(&away.bytes), "{len} bytes");
        let is_same = away.bench.with(&away.y, |transfer| {
            transfer.is_same(Stored { at: &away.y, copy: &now }, &away.copy).unwrap()
        });
        assert!(is_same, "{len}");
        let here = away.has_here(&away.bytes);
        assert!(holds_video(&away.copy, &here, &away.bench.wait).unwrap(), "{len}");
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
        assert!(matches!(error, TransferError::OtherVideo(_)), "{error:?}");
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
    u64::try_from(Bench::sidecar().len()).unwrap()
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

/// Regression: the video on this PC was cut since, or is another one of the same length. A move sent it
/// and deleted the copy that had the whole one. It makes no object, of one piece or of several, whatever
/// the copy records of its bytes.
#[test]
fn a_video_here_that_is_not_the_copys_makes_no_object() {
    for (len, is_checked) in [(700, false), (4500, false), (700, true), (4500, true)] {
        let mut away = Away::new("stored-here", len);
        if is_checked {
            away.copy.crc64nvme = Some(Crc64Nvme::of(&away.bytes));
            away.copy.etag = "opaque".to_owned();
        }
        let mut other = away.bytes.clone();
        other[600] ^= 1;
        for video in [&other[..], &away.bytes[..len - 1]] {
            let error = away.goes_from_here(&away.has_here(video)).unwrap_err();
            assert!(matches!(error, TransferError::OtherVideo(_)), "{len}: {error:?}");
            assert_eq!(away.y.objects(), [""; 0]);
            assert_eq!(away.y.unfinished(None).unwrap().len(), 0);
        }
        assert!(
            away.goes_from_here(&away.has_here(&away.bytes)).unwrap().verified,
            "{len}, sum: {is_checked}"
        );
    }
}

/// Regression: the program ended after the last answer was written down and before what went was held
/// against the copy, and the next one took the object for the clip's.
#[test]
fn an_upload_that_was_finished_is_held_against_the_copy_too() {
    for len in [700, 4500] {
        let away = Away::new("stored-finished", len);
        let mut other = away.bytes.clone();
        other[600] ^= 1;
        let file = away.bench.file("cs2/clip.mp4", len);
        fs::write(&file, &other).unwrap();
        away.bench.upload(&away.y, &file, false).unwrap();
        fs::remove_file(&file).unwrap();
        let mut journal = Journal::load(&away.bench.journal()).unwrap();
        journal.like = Some(away.copy.video());
        journal.file_modified = away.copy.file_modified;
        journal.proof = if len == 700 { Proof::Ahead } else { Proof::Passing };
        journal.save(&away.bench.journal()).unwrap();
        let error = away.goes().unwrap_err();
        assert!(matches!(error, TransferError::OtherVideo(_)), "{len}: {error:?}");
        assert!(!away.bench.journal().exists(), "nobody takes it for a receipt");
        assert!(away.goes().unwrap().verified, "{len}: the next one sends it anew");
    }
}

/// An upload that began for another video of the clip is none this one goes on with.
#[test]
fn an_upload_goes_on_only_for_the_copy_it_began_for() {
    let mut away = Away::new("stored-like", 4500);
    away.x.meanwhile(Call::Read, |_| {});
    away.x.meanwhile(Call::Read, |x| x.fail_next(Call::Read, 1, &failed(Problem::KeysRefused)));
    away.goes().unwrap_err();
    let before = Journal::load(&away.bench.journal()).unwrap();
    assert_eq!(before.parts.len(), 1);
    // The same bytes under another name: another PC sent them.
    let stored = away.x.put_in_parts("clips/cs2/again.mp4", &away.bytes, Some(1000));
    assert_eq!(bare_etag(&stored.stat.etag), bare_etag(&away.copy.etag));
    (away.copy.object, away.copy.etag) = (stored.object, stored.stat.etag);
    assert!(away.goes().unwrap().verified);
    assert_eq!(away.y.sent_parts(), [1, 1, 2, 3, 4, 5, 1], "the last one is the sidecar");
}

/// Two copies whose sums say nothing about each other are compared by their bytes, those of the one as
/// the other was cut.
#[test]
fn copies_of_other_kinds_are_compared_by_their_bytes() {
    let away = Away::new("stored-same", 4500);
    let is_same = |bytes: &[u8]| {
        let stored = away.y.put_object("clips/cs2/there.mp4", bytes);
        let etag = stored.stat.etag;
        let there = CloudCopy { object: stored.object, etag, crc64nvme: None, ..away.copy.clone() };
        assert_eq!(there.is_of_the_same_bytes(&away.copy), None);
        away.bench.with(&away.y, |transfer| {
            transfer.is_same(Stored { at: &away.y, copy: &there }, &away.copy).unwrap()
        })
    };
    assert!(is_same(&away.bytes));
    let mut other = away.bytes.clone();
    other[4400] ^= 1;
    assert!(!is_same(&other));
}

/// A copy that does not say how it was cut has no sum to hold a video against: nobody can tell, and the two
/// count as two videos, though they are one.
#[test]
fn a_copy_whose_sums_nobody_can_make_again_is_another_video() {
    let away = Away::new("stored-no-sum", 4500);
    for etag in ["", "0123456789abcdef0123456789abcdef-3", "\"not-a-sum\""] {
        let unclear = CloudCopy { etag: etag.to_owned(), ..away.copy.clone() };
        let is_same = away.bench.with(&away.x, |transfer| {
            transfer.is_same(Stored { at: &away.x, copy: &away.copy }, &unclear).unwrap()
        });
        assert!(!is_same, "{etag:?}");
    }
}
