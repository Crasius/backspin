//! Bringing a video back from the target in memory.

use std::collections::HashMap;
use std::fs;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::Path;
use std::sync::{Arc, Barrier, Condvar, Mutex};
use std::thread::ThreadId;

use bsp_media::ByteSource as _;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock as _, TimeSpan};
use bsp_model::units::Bitrate;
use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

use super::super::test_support::{Bench, bytes};
use super::super::{ClipUpload, Lanes, PART_SIZE, TRIES, TransferError, file_stamp};
use super::*;
use crate::source::test_target::{env, open};
use crate::source::{Cache, StreamSetup};
use crate::target::fake::{Call, FakeTarget};
use crate::target::{
    ObjectPlan, Piece, PieceDone, Probe, Recorded, RemoteStat, Resume, Session, Target,
    TargetError, TargetTraits, Unfinished,
};
use crate::verify::count_of_parts;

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

/// A video of [`CUT`] bytes at `target`, sent in parts of `part_size`.
fn sent_in_parts_of(bench: &Bench, target: &FakeTarget, video: &[u8], part_size: u64) -> CloudCopy {
    let path = bench.path(VIDEO);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, video).unwrap();
    fs::write(path.with_extension("json"), Bench::sidecar()).unwrap();
    let copy = bench.with(target, |own| {
        let (part_size, lanes) = (ByteSize::from_bytes(part_size), Arc::clone(&own.lanes));
        let (id, journal) = (Bench::target_id(), bench.journal());
        Transfer { part_size, lanes, ..*own }.upload_clip(&ClipUpload {
            clip: Bench::clip(),
            target: &id,
            video: &path,
            recording: false,
            journal: &journal,
            checksum: false,
        })
    });
    copy.unwrap()
}

/// Brings `copy` back as the product does.
fn back(bench: &Bench, target: &FakeTarget, copy: &CloudCopy) -> Result<Downloaded, TransferError> {
    back_in_parts_of(PART_SIZE, (bench, target), copy)
}

/// The same in a build that cuts a clip into parts of `part_size`.
fn back_in_parts_of(
    part_size: u64,
    (bench, target): (&Bench, &FakeTarget),
    copy: &CloudCopy,
) -> Result<Downloaded, TransferError> {
    let dest = &bench.path(BACK);
    bench.with(target, |own| {
        let (part_size, lanes) = (ByteSize::from_bytes(part_size), Arc::clone(&own.lanes));
        let bringing = Bringing { copy, dest, map: None, held: None };
        Transfer { part_size, lanes, ..*own }.download(bringing, &|_, _| {})
    })
}

/// No whole number of anything.
const CUT: usize = (34 << 20) + 5;

/// A later build may cut a clip in another way, and this one has to bring it back and play it all the
/// same (`crate::transfer::parts`, What a later build may choose). Regression: a copy in smaller parts was
/// refused as another one than was recorded.
#[test]
fn a_clip_comes_back_and_plays_whatever_parts_it_went_up_in() {
    let video = bytes(CUT);
    for (mib, count) in [(5, 7), (7, 5), (16, 3)] {
        let (bench, target) = (Bench::new("other-parts"), Arc::new(FakeTarget::new()));
        let copy = sent_in_parts_of(&bench, &target, &video, mib * MIB);
        assert_eq!((count_of_parts(&copy.etag), copy.verified), (Some(count), true));
        assert!(back(&bench, &target, &copy).unwrap().proven, "parts of {mib} MiB");
        assert!(fs::read(bench.path(BACK)).unwrap() == video, "parts of {mib} MiB");

        let cache = Cache::open(bench.path("cache"), ByteSize::from_gib(1));
        let target: Arc<dyn Target> = target;
        let (played, _stream) =
            open(&target, &cache, (7, &copy), Bitrate::from_mbps(50), &env(None));
        // From one part into the next, and the end.
        for at in [usize::try_from(mib * MIB).unwrap() - 500, CUT - 1000] {
            let mut into = [0; 1000];
            let mut got = 0;
            while got < into.len() {
                let from = u64::try_from(at + got).unwrap();
                got += played.read_at(from, &mut into[got..]).unwrap();
            }
            assert!(into[..] == video[at..at + 1000], "parts of {mib} MiB, from {at} on");
        }
    }
}

/// Every part is somebody's and nobody's twice, in groups that go together, and no thread has nothing to do.
#[test]
fn the_threads_that_sum_a_clip_take_its_parts_by_turns() {
    let cut = |parts: u64| PartPlan::cut(ByteSize::from_bytes(parts * PART_SIZE), PART_SIZE);
    let ends = |own: &Vec<u32>| (own.first().copied(), own.last().copied(), own.len());
    let shares =
        |parts, threads| -> Vec<_> { shared(cut(parts), threads).iter().map(ends).collect() };
    assert_eq!(shares(8, 4), [(Some(1), Some(8), 8)]);
    assert_eq!(shares(27, 2), [(Some(1), Some(24), 16), (Some(9), Some(27), 11)]);
    assert_eq!(shares(27, 1), [(Some(1), Some(27), 27)]);
    let mut all = shared(cut(77), 4).concat();
    all.sort_unstable();
    assert!(all.into_iter().eq(1..=77));
}

/// Regression: each clip of a move had four threads for its sums, where the move counts on one. And a thread
/// was told where it may run when it began: the sums, which wait for the pieces, and a call that waits for its
/// next try went on beside a game that had started meanwhile.
#[test]
fn the_threads_of_a_download_are_as_many_as_told_and_look_where_they_may_run() {
    let looks = Arc::new(Mutex::new(Vec::new()));
    let looked = Arc::clone(&looks);
    let mut bench = Bench::new("threads-look");
    bench.lanes = Arc::new(Lanes::new(1).entering(move || {
        let own = std::thread::current();
        looked.lock().unwrap().push((own.name().unwrap_or_default().to_owned(), own.id()));
    }));
    let target = FakeTarget::new();
    // Its parts are summed up in three groups, and as on an SSD where the bench lies on one: whole pages.
    let part = 16 << 10;
    let copy = sent_in_parts_of(&bench, &target, &bytes((20 * 16) << 10), part);
    target.fail_next(Call::Read, 2, &TargetError::new(Problem::Unreachable, "test"));
    let dest = &bench.path(BACK);
    let came = bench.with(&target, |own| {
        let bringing = Bringing { copy: &copy, dest, map: None, held: None };
        let (part_size, lanes) = (ByteSize::from_bytes(part), Arc::clone(&own.lanes));
        let transfer = Transfer { asks_freely: true, part_size, lanes, ..*own };
        transfer.download(bringing, &|_, _| {})
    });
    assert!(came.unwrap().proven);
    // How often each of the threads of this name looked.
    let of = |wanted: &str| {
        let mut threads = HashMap::<ThreadId, usize>::new();
        for (_, id) in looks.lock().unwrap().iter().filter(|(name, _)| name == wanted) {
            *threads.entry(*id).or_default() += 1;
        }
        threads.into_values().collect::<Vec<_>>()
    };
    let sums = of("bsp-download-sums");
    assert!(sums.len() == 1 && sums[0] > 3, "before each group: {sums:?}");
    let parts = of("bsp-download-part");
    assert!(parts.iter().any(|looks| *looks > 3), "before each try: {parts:?}");
}

/// The threads end in any order, and the sums of the parts are held against the copy in theirs.
#[test]
fn a_clip_of_many_groups_of_parts_is_proven() {
    // Whole pages, as the product's parts are: what is no such goes through the cache, on one thread.
    let (page, video) = (4096, bytes(41 * 4096 + 500));
    let (bench, target) = (Bench::new("many-parts"), FakeTarget::new());
    let copy = sent_in_parts_of(&bench, &target, &video, page);
    assert_eq!(count_of_parts(&copy.etag), Some(42));
    assert!(back_in_parts_of(page, (&bench, &target), &copy).unwrap().proven);
    assert!(fs::read(bench.path(BACK)).unwrap() == video, "all of it");
}

/// The count of the parts does not tell a cut that is no whole number of mebibytes. The copy is not taken
/// for a proven one then; with a checksum of the whole nobody asks for the cut.
#[test]
fn a_cut_that_nobody_can_tell_proves_nothing_without_a_checksum() {
    let (video, bench, target) = (bytes(CUT), Bench::new("odd-parts"), FakeTarget::new());
    let copy = sent_in_parts_of(&bench, &target, &video, 7 * MIB + 4_321);
    let refused = back(&bench, &target, &copy);
    assert!(matches!(refused, Err(TransferError::WrongCopy(Mismatch::Etag))), "{refused:?}");
    assert!(beside(&bench.path(BACK)).is_empty(), "no file stays");
    let summed = CloudCopy { crc64nvme: Some(Crc64Nvme::of(&video)), ..copy };
    assert!(back(&bench, &target, &summed).unwrap().proven);
    assert!(fs::read(bench.path(BACK)).unwrap() == video, "all of it");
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

/// Regression: on a clock that stood still a connection that was done took the piece of one that had asked
/// for it and not gone on yet, so [`ranges_come_side_by_side_on_every_lane`] waited for ever on a full PC.
#[test]
fn nothing_comes_twice_on_a_clock_that_stands_still() {
    let bench = Bench::new("still-clock").lanes(2);
    let target = FakeTarget::new();
    let copy = bench.upload_to(&target, &bench.file(VIDEO, 4000));
    let (reads, more) = (Mutex::new(Vec::new()), Condvar::new());
    let watched = Watched {
        inner: &target,
        on_read: Box::new(|range| {
            let mut held = reads.lock().unwrap();
            let is_held_up = range.start == 0 && !held.contains(&0);
            held.push(range.start);
            more.notify_all();
            if is_held_up {
                // Until the other connection brought all the rest and is free.
                drop(more.wait_while(held, |held| !held.contains(&3000)).unwrap());
                bench.lanes.await_free();
            }
            Ok(())
        }),
    };
    let bringing = Bringing { copy: &copy, dest: &bench.path(BACK), map: None, held: None };
    bench.with(&watched, |own| own.download(bringing, &|_, _| {})).unwrap();
    let mut reads = reads.lock().unwrap().clone();
    reads.sort_unstable();
    assert_eq!(reads, [0, 1000, 2000, 3000]);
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

/// The connection that is done takes the end of the other one's run, and each piece comes once. The other one's
/// own piece is here before time goes on: later it would be taken in its middle, and rightly so.
#[test]
fn the_end_of_a_run_that_is_far_behind_comes_over_a_connection_that_is_done() {
    let bench = Bench::new("behind").lanes(2);
    let shared = Shared::new(&bench);
    let asked = shared.brings(
        || shared.awaits(|pieces, _| pieces.contains(&1)),
        |piece| {
            if piece == 1 {
                shared.awaits(|_, told| told >= 5 * MIB);
            }
        },
    );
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

/// A connection that breaks costs what was on its way and nothing that is here, however often it does:
/// here with every piece of a run, which are more than a call has tries.
#[test]
fn a_run_goes_on_where_its_connection_broke() {
    const PIECES: u32 = TRIES + 2;
    let bench = Bench::new("broke");
    let target = FakeTarget::new();
    let (copy, video) = large(&bench, &target, u64::from(PIECES));
    let reads = Mutex::new(Vec::new());
    let watched = Watched {
        inner: &target,
        on_read: Box::new(|range| {
            let mut reads = reads.lock().unwrap();
            let breaks = !reads.contains(&range);
            reads.push(range);
            if breaks { Err(TargetError::new(Problem::Unreachable, "test")) } else { Ok(()) }
        }),
    };
    bring_large(&bench, &watched, &copy, &|_, _| {});
    assert!(fs::read(bench.path(BACK)).unwrap() == video, "all of it");
    let from = |start: u32| ByteRange { start: u64::from(start) * MIB, len: MIB };
    let twice: Vec<_> = (0..PIECES).flat_map(|own| [from(own), from(own)]).collect();
    assert_eq!(*reads.lock().unwrap(), twice);
    assert_eq!(bench.wait.waits().len(), 1, "only before the first one came");
}

/// The file does not take what came, as on a full disk: that is no failure of the target, and nothing is
/// asked for again.
#[test]
fn what_the_disk_does_not_take_is_not_asked_for_again() {
    let (bench, target) = (Bench::new("not-written"), FakeTarget::new());
    let copy = bench.upload_to(&target, &bench.file(VIDEO, 800));
    let (dest, locks) = (bench.path(BACK), Mutex::new(Vec::new()));
    let watched = Watched {
        inner: &target,
        on_read: Box::new(|_| {
            // Nobody writes to a file while somebody else has such a lock on it.
            let partial = fs::File::open(dest.with_file_name(&beside(&dest)[0])).unwrap();
            partial.lock_shared().unwrap();
            locks.lock().unwrap().push(partial);
            Ok(())
        }),
    };
    let bringing = Bringing { copy: &copy, dest: &dest, map: None, held: None };
    let failed = bench.with(&watched, |own| own.download(bringing, &|_, _| {}));
    assert!(matches!(failed, Err(TransferError::File { .. })), "{failed:?}");
    assert_eq!((locks.lock().unwrap().len(), bench.wait.waits().len()), (1, 0));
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

/// Regression: a file that a virus scanner held in that moment counted as nobody's and was deleted, and all
/// that came of the clip was fetched again.
#[test]
fn what_came_stays_while_another_program_holds_the_file() {
    let (bench, target) = (Bench::new("held-by-another"), FakeTarget::new());
    let copy = bench.upload_to(&target, &bench.file(VIDEO, 3500));
    let (dest, map) = (bench.path(BACK), bench.path("downloads/7.json"));
    let bringing = Bringing { copy: &copy, dest: &dest, map: Some(&map), held: None };
    let reads = Mutex::new(Vec::new());
    let bring = |last: u64| {
        let on_read = Box::new(|range: ByteRange| {
            reads.lock().unwrap().push(range.start);
            let ends = || TargetError::new(Problem::KeysRefused, "test");
            if range.start > last { Err(ends()) } else { Ok(()) }
        });
        let watched = Watched { inner: &target, on_read };
        bench.with(&watched, |transfer| transfer.download(bringing, &|_, _| {}))
    };
    bring(2000).unwrap_err();
    let left = beside(&dest);
    let scans = fs::OpenOptions::new().read(true).share_mode(0).open(dest.with_file_name(&left[0]));
    reads.lock().unwrap().clear();
    let held = bring(u64::MAX);
    assert!(matches!(held, Err(TransferError::File { .. })), "{held:?}");
    drop(scans.unwrap());
    assert_eq!(
        (beside(&dest), reads.lock().unwrap().len()),
        (left, 0),
        "nothing went, nothing came"
    );

    // One that lets nobody move the file, just when it is whole.
    let scans = Mutex::new(None);
    let opens = Box::new(|range: ByteRange| {
        reads.lock().unwrap().push(range.start);
        let mut open = fs::OpenOptions::new();
        let own = open.read(true).share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0);
        *scans.lock().unwrap() = own.open(dest.with_file_name(&beside(&dest)[0])).ok();
        Ok(())
    });
    let watched = Watched { inner: &target, on_read: opens };
    let held = bench.with(&watched, |transfer| transfer.download(bringing, &|_, _| {}));
    assert!(matches!(held, Err(TransferError::File { .. })), "{held:?}");
    assert!(scans.lock().unwrap().take().is_some());
    assert_eq!(*reads.lock().unwrap(), [3000], "the last piece alone");

    assert!(bring(u64::MAX).unwrap().proven);
    assert_eq!((fs::read(&dest).unwrap(), reads.lock().unwrap().len()), (bytes(3500), 1));
    assert_eq!(beside(&dest), ["clip.mp4"]);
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

/// Regression: what this PC had of a clip from playing it counted as if the line had carried it, so a slow line
/// was given more connections.
#[test]
fn what_is_here_already_does_not_count_as_brought_over_the_line() {
    let bench = Bench::new("held-here");
    let fake = Arc::new(FakeTarget::new());
    let copy = bench.upload_to(&*fake, &bench.file(VIDEO, 3500));
    let (cache, target) =
        (Cache::open(bench.path("cache"), ByteSize::from_gib(1)), Arc::clone(&fake));
    let mut plays = env(None);
    plays.setup = StreamSetup::default();
    let target: Arc<dyn Target> = target;
    let (played, stream) = open(&target, &cache, (7, &copy), Bitrate::from_mbps(50), &plays);
    assert!(played.read_at(0, &mut [0; 3500]).unwrap() > 0);
    drop((played, stream));

    let held = HeldParts::of(&cache, ClipId::from_u128(7), &copy);
    let sent = bench.progress.sent();
    let bringing =
        Bringing { copy: &copy, dest: &bench.path(BACK), map: None, held: held.as_ref() };
    let came = bench.with(&*fake, |own| own.download(bringing, &|_, _| {}));
    assert!(held.is_some() && came.unwrap().proven);
    assert_eq!((bench.progress.bytes().0, bench.progress.sent() - sent), (3500, 0));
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

/// Regression: a stop once the last byte had come was not heard, and the file took its place. Until then what
/// came is still summed up and held against the copy.
#[test]
fn a_download_that_is_stopped_leaves_no_file() {
    for has_checksum in [false, true] {
        for after in [0, 3500] {
            let bench = Bench::new("stopped-download");
            let target = FakeTarget::new();
            let mut copy = bench.upload_to(&target, &bench.file(VIDEO, 3500));
            copy.crc64nvme = has_checksum.then(|| Crc64Nvme::of(&bytes(3500)));
            let dest = &bench.path(BACK);
            let told = |done, _| {
                if done == after {
                    bench.wait.stop();
                }
            };
            let bringing = Bringing { copy: &copy, dest, map: None, held: None };
            let stopped = bench.with(&target, |own| own.download(bringing, &told));
            assert!(matches!(stopped, Err(TransferError::Stopped)), "after {after}: {stopped:?}");
            assert!(beside(dest).is_empty(), "no temp file stays");
        }
    }
}
