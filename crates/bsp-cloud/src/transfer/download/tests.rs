//! Bringing a video back from the target in memory.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Barrier, Condvar, Mutex, OnceLock};
use std::thread::ThreadId;

use bsp_model::time::{Clock as _, TimeSpan};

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

const MIB: u64 = 1 << 20;

/// A clip of so many mebibytes at `target`, and its bytes.
fn large(bench: &Bench, target: &FakeTarget, mib: u64) -> (CloudCopy, Vec<u8>) {
    let video = bytes(usize::try_from(mib * MIB).unwrap());
    let small = bench.upload_to(&FakeTarget::new(), &bench.file(VIDEO, 1));
    let own = target.put_object(&small.object, &video);
    (CloudCopy { etag: own.stat.etag, size: own.stat.size, ..small }, video)
}

/// Brings `copy` as the product cuts it.
fn bring_large(bench: &Bench, target: &dyn Target, copy: &CloudCopy, told: &dyn Fn(u64, u64)) {
    let dest = &bench.path(BACK);
    bench.with(target, |transfer| {
        let (part_size, lanes) = (ByteSize::from_bytes(16 * MIB), Arc::clone(&transfer.lanes));
        let transfer = Transfer { part_size, lanes, ..*transfer };
        let bringing = Bringing { copy, dest, map: None, held: None };
        assert!(transfer.download(bringing, told).unwrap().proven);
    });
}

/// A clip of eight pieces on its way back over two connections, four each. The one that has the first
/// piece is held up with it.
struct Shared<'a> {
    bench: &'a Bench,
    /// Which thread asked for which piece, and the bytes of the clip that were told.
    seen: Mutex<(Vec<(u64, ThreadId)>, u64)>,
    changed: Condvar,
}

impl<'a> Shared<'a> {
    fn new(bench: &'a Bench) -> Self {
        Self { bench, seen: Mutex::default(), changed: Condvar::new() }
    }

    fn awaits(&self, is_so: impl Fn(&[u64], u64) -> bool) {
        let is_not = |seen: &mut (Vec<(u64, ThreadId)>, u64)| {
            let pieces: Vec<u64> = seen.0.iter().map(|(piece, _)| *piece).collect();
            !is_so(&pieces, seen.1)
        };
        drop(self.changed.wait_while(self.seen.lock().unwrap(), is_not).unwrap());
    }

    /// Brings the clip; the first piece `waits` when it is asked for the first time, the others take a
    /// second each and are `asked` for. Which thread asked for which piece, in their order.
    fn brings(
        &self,
        waits: impl Fn() + Send + Sync,
        asked: impl Fn(u64) + Send + Sync,
    ) -> Vec<(u64, ThreadId)> {
        let target = FakeTarget::new();
        let (copy, video) = large(self.bench, &target, 8);
        let watched = Watched {
            inner: &target,
            on_read: Box::new(|range| {
                let piece = range.start / MIB;
                if piece > 0 {
                    self.awaits(|pieces, _| pieces.contains(&0));
                }
                let mut seen = self.seen.lock().unwrap();
                let is_first = !seen.0.iter().any(|(own, _)| *own == piece);
                seen.0.push((piece, std::thread::current().id()));
                drop(seen);
                self.changed.notify_all();
                if piece == 0 && is_first {
                    waits();
                } else {
                    asked(piece);
                    self.bench.clock.advance(TimeSpan::from_secs(1));
                }
                Ok(())
            }),
        };
        let told = |done, _| {
            self.seen.lock().unwrap().1 = done;
            self.changed.notify_all();
        };
        bring_large(self.bench, &watched, &copy, &told);
        assert!(fs::read(self.bench.path(BACK)).unwrap() == video, "all of it");
        assert_eq!(self.bench.progress.bytes(), (8 * MIB, 8 * MIB));
        assert!(self.bench.wait.waits().is_empty(), "nothing failed");
        let mut asked = self.seen.lock().unwrap().0.clone();
        asked.sort_by_key(|(piece, _)| *piece);
        asked
    }
}

fn pieces(asked: &[(u64, ThreadId)]) -> Vec<u64> {
    asked.iter().map(|(piece, _)| *piece).collect()
}

/// The connection that is done takes the end of the other one's run, and each piece comes once.
#[test]
fn the_end_of_a_run_that_is_far_behind_comes_over_a_connection_that_is_done() {
    let bench = Bench::new("behind").lanes(2);
    let shared = Shared::new(&bench);
    let asked = shared.brings(|| shared.awaits(|pieces, _| pieces.contains(&1)), |_| {});
    assert_eq!(pieces(&asked), (0..8).collect::<Vec<_>>());
    assert!(asked[1..].iter().all(|(_, thread)| *thread != asked[0].1));
}

/// The clip is here without the connection that stands still; only the piece that one had asked for is
/// asked for twice. With the fault this test does not end.
#[test]
fn a_run_that_gets_no_further_comes_over_a_connection_that_is_done() {
    let bench = Bench::new("still").lanes(2);
    let shared = Shared::new(&bench);
    let asked = shared.brings(|| shared.awaits(|_, told| told == 8 * MIB), |_| {});
    assert_eq!(pieces(&asked), [0, 0, 1, 2, 3, 4, 5, 6, 7]);
}

/// Another clip waits for the connection that is done: it gets it.
#[test]
fn a_connection_somebody_waits_for_takes_nothing_of_another_run() {
    let bench = Bench::new("behind-wanted").lanes(2);
    let shared = Shared::new(&bench);
    let (tell, asks) = std::sync::mpsc::channel();
    let asked = std::thread::scope(|scope| {
        let bench = &bench;
        scope.spawn(move || {
            asks.recv().unwrap();
            drop(bench.lanes.take(&bench.wait, false).unwrap());
        });
        let waits = || {
            shared.awaits(|pieces, _| pieces.contains(&7));
            bench.lanes.await_free();
        };
        shared.brings(waits, |piece| {
            if piece == 7 {
                tell.send(()).unwrap();
                bench.lanes.await_wanted();
            }
        })
    });
    assert_eq!(pieces(&asked), (0..8).collect::<Vec<_>>());
    assert!(asked[..4].iter().all(|(_, thread)| *thread == asked[0].1));
}

/// A connection that breaks costs what was on its way and nothing that is here.
#[test]
fn a_run_goes_on_where_its_connection_broke() {
    let bench = Bench::new("broke");
    let target = FakeTarget::new();
    let (copy, video) = large(&bench, &target, 4);
    let reads = Mutex::new(Vec::new());
    let watched = Watched {
        inner: &target,
        on_read: Box::new(|range| {
            let mut reads = reads.lock().unwrap();
            reads.push(range);
            let breaks = reads.len() == 3;
            if breaks { Err(TargetError::new(Problem::Unreachable, "test")) } else { Ok(()) }
        }),
    };
    bring_large(&bench, &watched, &copy, &|_, _| {});
    assert!(fs::read(bench.path(BACK)).unwrap() == video, "all of it");
    let from = |start: u64| ByteRange { start: start * MIB, len: MIB };
    assert_eq!(*reads.lock().unwrap(), [0, 1, 2, 2, 3].map(from));
    assert_eq!(bench.wait.waits().len(), 1);
}

/// A download that ended goes on with the pieces it lacks, and with those that are no longer what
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
    bench.clock.advance(crate::journal::MAX_AGE + TimeSpan::from_secs(1));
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
