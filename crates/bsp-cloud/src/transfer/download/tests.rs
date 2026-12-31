//! Bringing a video back from the target in memory.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Barrier, Condvar, Mutex, OnceLock};

use bsp_model::time::Clock as _;

use super::super::test_support::{Bench, bytes};
use super::super::{FileUpload, TransferError, file_stamp};
use super::*;
use crate::target::fake::{Call, FakeTarget};
use crate::target::{
    ObjectPlan, Piece, PieceDone, Probe, Recorded, RemoteStat, Resume, Session, Target,
    TargetError, TargetTraits, Unfinished,
};

const VIDEO: &str = "cs2/clip.mp4";
const BACK: &str = "back/cs2/clip.mp4";

fn download(
    bench: &Bench,
    target: &FakeTarget,
    copy: &CloudCopy,
) -> Result<Downloaded, TransferError> {
    let dest = &bench.path(BACK);
    bench.with(target, |transfer| {
        transfer.download(Bringing { copy, dest, map: None, held: None }, &|_, _| {})
    })
}

/// The files in the folder of `path`.
fn beside(path: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(path.parent().unwrap()) else {
        return Vec::new();
    };
    entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

#[test]
fn a_download_is_the_file_that_was_uploaded_with_its_time() {
    for len in [0, 800, 3500] {
        let bench = Bench::new("roundtrip");
        let target = FakeTarget::new();
        let video = bench.file(VIDEO, len);
        let copy = bench.upload_to(&target, &video);
        let size = ByteSize::from_bytes(u64::try_from(len).unwrap());
        let came = download(&bench, &target, &copy).unwrap();
        assert_eq!((came.size, came.proven, came.modified), (size, true, copy.file_modified));
        let back = bench.path(BACK);
        assert!(fs::read(&back).unwrap() == bytes(len), "{len} bytes");
        let stamp = file_stamp(&back).unwrap();
        assert!(copy.matches_video(stamp.size, stamp.modified), "the library sees the same video");
        assert_eq!(beside(&back), ["clip.mp4"], "no temp file stays");
        assert_eq!(bench.progress.bytes(), (size.as_bytes(), size.as_bytes()));
    }
}

/// Another build may have cut the clip smaller, and its `ETag` proves it all the same. Regression: such a
/// copy was refused as another one than was recorded.
#[test]
fn a_copy_that_went_up_in_smaller_parts_comes_back_proven() {
    const MIB: u64 = 1 << 20;
    let len = 11 * usize::try_from(MIB).unwrap() + 5;
    let bench = Bench::new("smaller-parts");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, len);
    let cut = |mib: u64, transfer: &Transfer<'_>, work: &dyn Fn(&Transfer<'_>)| {
        let (part_size, lanes) = (ByteSize::from_bytes(mib * MIB), Arc::clone(&transfer.lanes));
        work(&Transfer { part_size, lanes, ..*transfer });
    };
    let (sent, back) = (OnceLock::new(), bench.path(BACK));
    bench.with(&target, |transfer| {
        cut(5, transfer, &|transfer| {
            let (id, journal) = (Bench::target_id(), bench.journal());
            let (path, name, checksum) = (video.as_path(), VIDEO, false);
            let own = FileUpload {
                clip: Bench::clip(),
                target: &id,
                path,
                name,
                journal: &journal,
                checksum,
            };
            sent.set(transfer.upload_file(&own).unwrap()).unwrap();
        });
    });
    let sent = sent.into_inner().unwrap();
    assert_eq!(sent.parts_sent, 3);
    let small = Bench::new("smaller-parts-record");
    let copy = small.upload_to(&FakeTarget::new(), &small.file(VIDEO, 1));
    let copy = CloudCopy {
        object: sent.remote.object,
        etag: sent.remote.etag.unwrap(),
        size: sent.file.size,
        file_modified: sent.file.modified,
        verified: true,
        ..copy
    };
    bench.with(&target, |transfer| {
        cut(16, transfer, &|transfer| {
            let bringing = Bringing { copy: &copy, dest: &back, map: None, held: None };
            assert!(transfer.download(bringing, &|_, _| {}).unwrap().proven);
        });
    });
    assert!(fs::read(&back).unwrap() == bytes(len), "the file that went up");
}

/// A target whose reads a test looks at before they are answered.
struct Watched<'a> {
    inner: &'a FakeTarget,
    on_read: Box<dyn Fn(ByteRange) -> Result<(), TargetError> + Send + Sync + 'a>,
}

impl Target for Watched<'_> {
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
        (self.on_read)(range)?;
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

/// Regression: Bring back showed no progress. A job hears how far its download is: from nothing to
/// the copy's size, also on the way, and never backwards.
#[test]
fn a_download_tells_how_far_it_is_up_to_the_copys_size() {
    let bench = Bench::new("told");
    let target = FakeTarget::new();
    let copy = bench.upload_to(&target, &bench.file(VIDEO, 3500));
    let (heard, more) = (Mutex::new(Vec::new()), Condvar::new());
    // The last range waits until something before it was told.
    let watched = Watched {
        inner: &target,
        on_read: Box::new(|range| {
            if range.start == 3000 {
                let held = heard.lock().unwrap();
                drop(more.wait_while(held, |heard: &mut Vec<(u64, u64)>| heard.len() < 2).unwrap());
            }
            Ok(())
        }),
    };
    let told = |done: u64, total: u64| {
        heard.lock().unwrap().push((done, total));
        more.notify_all();
    };
    let bringing = Bringing { copy: &copy, dest: &bench.path(BACK), map: None, held: None };
    bench.with(&watched, |transfer| transfer.download(bringing, &told)).unwrap();
    let heard = heard.lock().unwrap();
    assert_eq!((heard.first(), heard.last()), (Some(&(0, 3500)), Some(&(3500, 3500))));
    assert!(heard.len() > 2 && heard.is_sorted(), "{heard:?}");
}

/// Every lane brings a range of its own at the same moment.
#[test]
fn ranges_come_side_by_side_on_every_lane() {
    let bench = Bench::new("side-by-side").lanes(4);
    let target = FakeTarget::new();
    let copy = bench.upload_to(&target, &bench.file(VIDEO, 8500));
    let inside = Barrier::new(4);
    // The first four; one after another would hang here.
    let watched = Watched {
        inner: &target,
        on_read: Box::new(|range| {
            if range.start < 4000 {
                inside.wait();
            }
            Ok(())
        }),
    };
    let bringing = Bringing { copy: &copy, dest: &bench.path(BACK), map: None, held: None };
    let back = bench.with(&watched, |transfer| transfer.download(bringing, &|_, _| {})).unwrap();
    assert!(back.proven);
    assert_eq!(fs::read(bench.path(BACK)).unwrap(), bytes(8500));
    assert_eq!(bench.progress.bytes(), (8500, 8500));
}

/// A download that ended goes on with the ranges it lacks, and with those that are no longer what
/// came: a crash may leave what was never written.
#[test]
fn a_download_with_a_map_goes_on_and_fetches_again_what_the_disk_does_not_hold() {
    for is_summed in [false, true] {
        let bench = Bench::new("goes-on");
        let target = FakeTarget::new();
        let video = bench.file(VIDEO, 3500);
        let copy = bench.upload_to(&target, &video);
        let crc64nvme = is_summed.then(|| Crc64Nvme::of(&bytes(3500)));
        let copy = CloudCopy { crc64nvme, ..copy };
        let (dest, map) = (bench.path(BACK), bench.path("downloads/7.json"));
        let bringing = Bringing { copy: &copy, dest: &dest, map: Some(&map), held: None };
        let reads = Mutex::new(Vec::new());
        let bring = |last: u64| {
            let on_read = Box::new(|range: ByteRange| {
                if range.start > last {
                    return Err(TargetError::new(Problem::KeysRefused, "test"));
                }
                reads.lock().unwrap().push(range.start);
                Ok(())
            });
            let watched = Watched { inner: &target, on_read };
            bench.with(&watched, |transfer| transfer.download(bringing, &|_, _| {}))
        };
        assert!(bring(2000).is_err());
        assert_eq!(*reads.lock().unwrap(), [0, 1000, 2000]);
        assert!(!dest.exists(), "a video that is not whole is not in its place");
        let left = beside(&dest);
        assert_eq!(left.len(), 1, "one file waits for the rest: {left:?}");
        let partial = dest.with_file_name(&left[0]);
        let mut held = fs::read(&partial).unwrap();
        held[1200] ^= 1;
        fs::write(&partial, &held).unwrap();

        reads.lock().unwrap().clear();
        assert!(bring(u64::MAX).unwrap().proven, "{is_summed}");
        assert_eq!(*reads.lock().unwrap(), [1000, 3000], "{is_summed}");
        assert_eq!(fs::read(&dest).unwrap(), bytes(3500), "{is_summed}");
        assert_eq!((beside(&dest), map.exists()), (vec!["clip.mp4".to_owned()], false));
    }
}

/// A copy may be let go of for the file that came, so the file is what is proven, not the bytes on
/// their way to it.
#[test]
fn a_file_that_does_not_hold_what_came_is_not_put_in_place() {
    let bench = Bench::new("landed-wrong");
    let target = FakeTarget::new();
    let copy = bench.upload_to(&target, &bench.file(VIDEO, 3500));
    let copy = CloudCopy { crc64nvme: Some(Crc64Nvme::of(&bytes(3500))), ..copy };
    let dest = bench.path(BACK);
    let mut other = bytes(3500);
    other[1200] ^= 1;
    let watched = Watched {
        inner: &target,
        on_read: Box::new(|range| {
            if range.start == 3000 {
                let partial = dest.with_file_name(&beside(&dest)[0]);
                fs::rename(&partial, bench.path("aside.mp4")).unwrap();
                fs::write(&partial, &other).unwrap();
            }
            Ok(())
        }),
    };
    let bringing = Bringing { copy: &copy, dest: &dest, map: None, held: None };
    let failed = bench.with(&watched, |own| own.download(bringing, &|_, _| {}));
    assert!(matches!(failed, Err(TransferError::File { .. })), "{failed:?}");
    assert_eq!(beside(&dest), [""; 0], "no file stays");
}

/// What came of one object is never used for another, and is not kept for ever.
#[test]
fn what_came_goes_when_the_object_is_another_or_the_map_is_old() {
    let bench = Bench::new("map-of-another");
    let target = FakeTarget::new();
    let copy = bench.upload_to(&target, &bench.file(VIDEO, 3500));
    let (dest, map) = (bench.path(BACK), bench.path("downloads/7.json"));
    let begin = |copy: &CloudCopy| {
        target.fail_next(Call::Read, 1, &TargetError::new(Problem::KeysRefused, "test"));
        let bringing = Bringing { copy, dest: &dest, map: Some(&map), held: None };
        assert!(bench.with(&target, |own| own.download(bringing, &|_, _| {})).is_err());
        beside(&dest)
    };
    let first = begin(&copy);
    assert_eq!(first.len(), 1);
    assert_eq!(begin(&copy), first, "the same file goes on");
    let other = CloudCopy { etag: "\"other\"".to_owned(), ..copy.clone() };
    let second = begin(&other);
    assert!(second.len() == 1 && second != first, "a new one, and the old one went");

    let folder = map.parent().unwrap();
    forget_expired_downloads(folder, bench.clock.wall_now());
    assert_eq!(beside(&dest), second);
    bench.clock.advance(crate::journal::MAX_AGE + bsp_model::time::TimeSpan::from_secs(1));
    forget_expired_downloads(folder, bench.clock.wall_now());
    assert_eq!((beside(&dest).len(), map.exists()), (0, false));

    begin(&copy);
    forget_download(&map);
    assert_eq!((beside(&dest).len(), map.exists()), (0, false), "given up");
}

/// A file that has the name keeps it.
#[test]
fn a_download_replaces_no_file() {
    let bench = Bench::new("taken");
    let target = FakeTarget::new();
    let copy = bench.upload_to(&target, &bench.file(VIDEO, 3500));
    let dest = bench.path(BACK);
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    // It comes while the last range is on its way, or it is there from the start.
    for is_late in [true, false] {
        let watched = Watched {
            inner: &target,
            on_read: Box::new(|range| {
                if is_late && range.start == 3000 {
                    fs::write(&dest, b"what was there").unwrap();
                }
                Ok(())
            }),
        };
        let bringing = Bringing { copy: &copy, dest: &dest, map: None, held: None };
        let failed = bench.with(&watched, |own| own.download(bringing, &|_, _| {}));
        assert!(matches!(failed, Err(TransferError::File { .. })), "{failed:?}");
        assert_eq!(fs::read(&dest).unwrap(), b"what was there");
        assert_eq!(beside(&dest), ["clip.mp4"], "nothing else stays");
    }
}

#[test]
fn a_replaced_object_is_an_error_and_never_a_mix_of_two_files() {
    let bench = Bench::new("replaced");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 3500);
    let copy = bench.upload_to(&target, &video);
    let back = bench.path(BACK);
    target.put_object(&copy.object, &bytes(3500)[..3400]);
    let failed = download(&bench, &target, &copy);
    assert!(
        matches!(&failed, Err(TransferError::Target(error)) if error.is(Problem::Replaced)),
        "{failed:?}"
    );
    assert_eq!(beside(&back), [""; 0], "no file stays");
}

#[test]
fn bytes_that_do_not_match_the_copy_are_not_put_in_place() {
    let bench = Bench::new("mismatch");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 3500);
    let copy = bench.upload_to(&target, &video);
    let back = bench.path(BACK);

    // The copy records a checksum the bytes do not have.
    let other_crc = CloudCopy { crc64nvme: Some(1), ..copy.clone() };
    let failed = download(&bench, &target, &other_crc);
    assert!(matches!(failed, Err(TransferError::WrongCopy(Mismatch::Checksum))), "{failed:?}");
    // The copy records more bytes than the object has.
    let longer = CloudCopy { size: ByteSize::from_bytes(4200), ..copy.clone() };
    let failed = download(&bench, &target, &longer);
    assert!(matches!(failed, Err(TransferError::WrongCopy(_))), "{failed:?}");
    // The copy records fewer: the parts' hashes give another ETag.
    let shorter = CloudCopy { size: ByteSize::from_bytes(2500), ..copy };
    let failed = download(&bench, &target, &shorter);
    assert!(matches!(failed, Err(TransferError::WrongCopy(Mismatch::Etag))), "{failed:?}");
    assert!(!back.exists() && beside(&back).is_empty(), "nothing was put in place");
}

#[test]
fn an_unverified_copy_comes_back_checked_by_size_only() {
    let bench = Bench::new("unverified");
    let target = FakeTarget::new();
    target.opaque_etags();
    let video = bench.file(VIDEO, 3500);
    let copy = bench.upload_to(&target, &video);
    assert!(!copy.verified);
    let downloaded = download(&bench, &target, &copy).unwrap();
    assert_eq!((downloaded.size, downloaded.proven), (copy.size, false));
    assert!(fs::read(bench.path(BACK)).unwrap() == bytes(3500), "the bytes as they were");
}

#[test]
fn a_failed_read_is_tried_again_and_a_missing_object_is_not() {
    let bench = Bench::new("retry");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 3500);
    let copy = bench.upload_to(&target, &video);
    target.fail_next(Call::Read, 2, &TargetError::new(Problem::Unreachable, "test"));
    assert!(download(&bench, &target, &copy).unwrap().proven);
    assert_eq!(bench.wait.waits().len(), 2);

    fs::remove_file(bench.path(BACK)).unwrap();
    let gone = CloudCopy { object: "fake-root/cs2/gone.mp4".to_owned(), ..copy };
    let failed = download(&bench, &target, &gone);
    assert!(
        matches!(&failed, Err(TransferError::Target(error)) if error.is(Problem::Missing)),
        "{failed:?}"
    );
    assert_eq!(bench.wait.waits().len(), 2, "no retry for an object that is not there");
}

#[test]
fn a_download_that_is_stopped_leaves_no_file() {
    let bench = Bench::new("stopped-download");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 3500);
    let copy = bench.upload_to(&target, &video);
    let back = bench.path(BACK);
    bench.wait.stop();
    let stopped = download(&bench, &target, &copy);
    assert!(matches!(stopped, Err(TransferError::Stopped)), "{stopped:?}");
    assert!(beside(&back).is_empty(), "no temp file stays");
}
