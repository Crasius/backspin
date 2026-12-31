//! A part that is far slower than the others (`super`), against the target in memory: a clip of four
//! parts over two connections, of which one gets no further with the first part.

use std::io::Cursor;
use std::sync::mpsc;
use std::sync::{Condvar, Mutex};

use bsp_model::time::TimeSpan;

use super::*;
use crate::journal::Journal;
use crate::target::fake::FakeTarget;
use crate::target::{
    Cut, ObjectPlan, Probe, Recorded, RemoteRef, RemoteStat, Resume, Target, TargetTraits,
    Unfinished,
};
use crate::transfer::test_support::{Bench, bytes};
use crate::transfer::{Stored, Transfer, Uploaded};

const LEN: usize = 3500;
const SLOW: u32 = 1;
const LAST: u32 = 4;
/// Bytes of the slow part that go before it stands still.
const HEAD: usize = 100;

/// What becomes of the slow part on one of its connections, once its first bytes went.
#[derive(Clone, Copy)]
enum Comes {
    AtOnce,
    /// Once the last part's connection is free, and so did all it was to do.
    WhenAlone,
    /// Once the second connection has the part too.
    AfterTheSecond,
    /// Its answer comes when the second connection has the part there.
    TooLate,
    /// Never: the call stands still until somebody ends it.
    Never,
    /// It fails by itself.
    Broken,
}

/// The target in memory behind such connections. Every other part takes a second.
struct Roads<'a> {
    inner: &'a FakeTarget,
    bench: &'a Bench,
    /// The slow part's first connection and its second one.
    comes: [Comes; 2],
    /// Runs once the last part is there, before its connection hears of it.
    on_the_last: Box<dyn Fn() -> Result<(), TargetError> + Send + Sync + 'a>,
    /// Connections that took bytes of the slow part.
    begun: Mutex<usize>,
    changed: Condvar,
}

impl<'a> Roads<'a> {
    fn new(inner: &'a FakeTarget, bench: &'a Bench, comes: [Comes; 2]) -> Self {
        let (begun, changed) = (Mutex::new(0), Condvar::new());
        Self { inner, bench, comes, on_the_last: Box::new(|| Ok(())), begun, changed }
    }

    fn await_begun(&self, count: usize) {
        drop(self.changed.wait_while(self.begun.lock().unwrap(), |begun| *begun < count).unwrap());
    }

    /// One more connection takes the first bytes of the slow part; what becomes of it.
    fn begins(&self, body: &mut dyn Read) -> (Comes, [u8; HEAD]) {
        let mut head = [0; HEAD];
        body.read_exact(&mut head).unwrap();
        let mut begun = self.begun.lock().unwrap();
        let comes = self.comes[*begun];
        *begun += 1;
        drop(begun);
        self.changed.notify_all();
        (comes, head)
    }

    /// Uploads a clip of [`LEN`] bytes ([`Self::has`]).
    fn upload(&self, checksum: bool) {
        self.has(&self.tries(checksum).unwrap());
    }

    fn tries(&self, checksum: bool) -> Result<Uploaded, TransferError> {
        self.bench.upload(self, &self.bench.file("cs2/clip.mp4", LEN), checksum)
    }

    /// The same right from its copy at another target.
    fn relays(&self, stored: Stored<'_>) {
        let (id, journal) = (Bench::target_id(), self.bench.journal());
        let uploaded = self.bench.with(self, |transfer| {
            let (lanes, stored, like) =
                (Arc::clone(&transfer.lanes), Some(stored), Some(stored.copy));
            Transfer { lanes, stored, like, ..*transfer }.upload_file(&FileUpload {
                clip: Bench::clip(),
                target: &id,
                path: &self.bench.path("nowhere.mp4"),
                name: "cs2/clip.mp4",
                journal: &journal,
                checksum: false,
            })
        });
        self.has(&uploaded.unwrap());
    }

    /// All of it is there and counted once, and so is each part.
    fn has(&self, uploaded: &Uploaded) {
        assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (LAST, 0));
        assert_eq!(self.inner.object(&uploaded.remote.object), Some(bytes(LEN)));
        assert_eq!(self.inner.sent_parts(), [2, 3, LAST, SLOW], "each is there once");
        let journal = Journal::load(&self.bench.journal()).unwrap();
        assert_eq!(journal.parts.len(), 4);
        let progress = &self.bench.progress;
        assert_eq!(progress.bytes(), (3500, 3500));
        // It never says more than all of it, so what it counted shows only below that.
        progress.more(3500);
        assert_eq!(progress.bytes().0, 3500, "nothing counts twice");
        assert!(self.bench.wait.waits().is_empty(), "nothing failed");
    }

    fn times(&self) -> usize {
        *self.begun.lock().unwrap()
    }
}

/// Until the call that `cut` ends is ended.
fn stands_still(cut: Option<&Cut>) {
    let (tell, ended) = mpsc::channel();
    cut.unwrap().holds(move || tell.send(()).unwrap());
    ended.recv().unwrap();
}

impl Target for Roads<'_> {
    fn traits(&self) -> TargetTraits {
        self.inner.traits()
    }
    fn check(&self) -> Result<Probe, TargetError> {
        self.inner.check()
    }
    fn proof(&self) -> Proof {
        self.inner.proof()
    }
    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        self.inner.begin(object, resume)
    }
    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        if piece.number != SLOW {
            self.await_begun(1);
            self.bench.clock.advance(TimeSpan::from_secs(1));
            let is_the_last = piece.number == LAST;
            let done = self.inner.send(session, piece)?;
            if is_the_last {
                (self.on_the_last)()?;
            }
            return Ok(done);
        }
        let (comes, head) = self.begins(piece.body);
        let broken = || Err(TargetError::new(Problem::Unreachable, "the connection broke"));
        match comes {
            Comes::AtOnce => {}
            Comes::WhenAlone => {
                self.inner.await_sent_parts(3);
                self.bench.lanes.await_free();
            }
            Comes::AfterTheSecond => self.await_begun(2),
            Comes::TooLate => {
                stands_still(piece.cut);
                let Piece { number, len, md5, crc64nvme, .. } = piece;
                let etag = md5.map(|md5| md5.to_string()).unwrap_or_default();
                return Ok(PieceDone { number, len, md5, etag, crc64nvme, version: None });
            }
            Comes::Never => {
                stands_still(piece.cut);
                return broken();
            }
            Comes::Broken => return broken(),
        }
        let mut body = Cursor::new(head).chain(piece.body);
        self.inner.send(session, Piece { body: &mut body, ..piece })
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

/// The clip is up without the slow connection, whose call ends. With the fault this test does not end.
#[test]
fn a_part_that_gets_no_further_goes_over_a_connection_that_is_done() {
    let (bench, target) = (Bench::new("slow").lanes(2), FakeTarget::new());
    let roads = Roads::new(&target, &bench, [Comes::Never, Comes::AtOnce]);
    roads.upload(true);
    assert_eq!(roads.times(), 2);
    let twice = u64::try_from(HEAD).unwrap();
    assert_eq!(bench.progress.sent(), 3500 + twice, "the line carried those too");
}

/// Both connections answer that they brought the part: it is there once.
#[test]
fn a_part_that_both_connections_brought_counts_once() {
    let (bench, target) = (Bench::new("both").lanes(2), FakeTarget::new());
    let roads = Roads::new(&target, &bench, [Comes::TooLate, Comes::AtOnce]);
    roads.upload(true);
    assert_eq!(roads.times(), 2);
}

/// The first connection has the part there after all: the second one's call ends, and it says nothing.
#[test]
fn the_connection_that_is_there_first_ends_the_other_one() {
    let (bench, target) = (Bench::new("sooner").lanes(2), FakeTarget::new());
    let roads = Roads::new(&target, &bench, [Comes::AfterTheSecond, Comes::Never]);
    roads.upload(true);
    assert_eq!(roads.times(), 2);
}

/// A second connection that breaks is no failure, and the part does not go a third time.
#[test]
fn a_second_connection_that_breaks_leaves_the_part_to_the_first() {
    let (bench, target) = (Bench::new("broken").lanes(2), FakeTarget::new());
    let roads = Roads::new(&target, &bench, [Comes::WhenAlone, Comes::Broken]);
    roads.upload(true);
    assert_eq!(roads.times(), 2);
}

/// Where a part's `ETag` is not its MD5 nobody knows which of two the target keeps, so there is one.
#[test]
fn nothing_goes_twice_where_the_target_names_a_part_by_something_else_than_its_md5() {
    for (is_opaque, proof) in [(true, Proof::Ahead), (false, Proof::Checksum)] {
        let (bench, target) = (Bench::new("opaque").lanes(2), FakeTarget::new());
        target.proves_by(proof);
        if is_opaque {
            target.opaque_etags();
        }
        let roads = Roads::new(&target, &bench, [Comes::WhenAlone, Comes::AtOnce]);
        roads.upload(true);
        assert_eq!(roads.times(), 1, "opaque: {is_opaque}, {proof:?}");
    }
}

/// A part that comes right from another target stands still: nobody has its sum before it passed, so a
/// second connection would wait for it for ever. With the fault this test does not end.
#[test]
fn a_part_that_comes_from_another_target_never_goes_twice() {
    let (bench, x, y) = (Bench::new("relayed").lanes(2), FakeTarget::new(), FakeTarget::new());
    let copy = bench.upload_to(&x, &bench.file("cs2/clip.mp4", LEN));
    std::fs::remove_file(bench.journal()).unwrap();
    let roads = Roads::new(&y, &bench, [Comes::WhenAlone, Comes::AtOnce]);
    roads.relays(Stored { at: &x, copy: &copy });
    assert_eq!(roads.times(), 1);
}

/// Another clip's part waits for the connection: it gets it.
#[test]
fn nothing_goes_twice_while_somebody_waits_for_a_connection() {
    let (bench, target) = (Bench::new("wanted").lanes(2), FakeTarget::new());
    let (tell, asks) = mpsc::channel();
    let mut roads = Roads::new(&target, &bench, [Comes::WhenAlone, Comes::AtOnce]);
    roads.on_the_last = Box::new(|| {
        tell.send(()).unwrap();
        bench.lanes.await_wanted();
        Ok(())
    });
    let bench = &bench;
    std::thread::scope(|scope| {
        scope.spawn(move || {
            asks.recv().unwrap();
            drop(bench.lanes.take(&bench.wait, false).unwrap());
        });
        roads.upload(true);
    });
    assert_eq!(roads.times(), 1);
}

/// The upload is given up while a part stands still: that one's call ends, and it does not go again. With
/// the fault this test does not end.
#[test]
fn an_upload_that_is_given_up_ends_the_parts_on_their_way() {
    let (bench, target) = (Bench::new("given-up").lanes(2), FakeTarget::new());
    let mut roads = Roads::new(&target, &bench, [Comes::Never, Comes::AtOnce]);
    roads.on_the_last = Box::new(|| Err(TargetError::new(Problem::Rejected, "test")));
    let failed = roads.tries(false);
    let is_the_last =
        matches!(&failed, Err(TransferError::Target(error)) if error.is(Problem::Rejected));
    assert!(is_the_last, "{failed:?}");
    assert_eq!((roads.times(), bench.wait.waits().len()), (1, 0));
}

/// A stop comes while the last part gets its answer: its connection takes no other part.
#[test]
fn nothing_goes_twice_after_a_stop() {
    let (bench, target) = (Bench::new("stop-twice").lanes(2), FakeTarget::new());
    let mut roads = Roads::new(&target, &bench, [Comes::WhenAlone, Comes::AtOnce]);
    roads.on_the_last = Box::new(|| {
        bench.wait.stop();
        Ok(())
    });
    let stopped = roads.tries(false);
    assert!(matches!(stopped, Err(TransferError::Stopped)), "{stopped:?}");
    assert_eq!(roads.times(), 1);
}
