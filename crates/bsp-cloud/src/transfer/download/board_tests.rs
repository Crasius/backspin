//! The board of a download without a target: what two connections do, one step after the other.

use std::cell::Cell;
use std::sync::mpsc;

use bsp_model::time::TimeSpan;

use super::*;
use crate::target::fake::FakeTarget;
use crate::transfer::download::Bringing;
use crate::transfer::test_support::Bench;
use crate::verify::Crc64Nvme;

const LEN: u64 = 1000;

/// Runs `work` on the file of a clip of so many `pieces` of [`LEN`] bytes, none of which is there.
fn on_a_file(name: &str, pieces: u64, work: impl FnOnce(&Bench, &Partial)) {
    let bench = Bench::new(name);
    let video = bench.file("clip.mp4", usize::try_from(pieces * LEN).unwrap());
    let copy = bench.upload_to(&FakeTarget::new(), &video);
    let (dest, now) = (bench.path("back/clip.mp4"), bench.clock.wall_now());
    let bringing = Bringing { copy: &copy, dest: &dest, map: None, held: None };
    let partial = Partial::open(bringing, PartPlan::cut(copy.size, LEN), now).unwrap();
    // It never says more than all of it, so what counts twice shows only below that.
    bench.progress.begin(0, 2 * pieces * LEN);
    work(&bench, &partial);
}

/// Brings the run of `worker`, a second for each piece.
fn brings(bench: &Bench, worker: &Worker<'_, '_>) {
    worker.asks();
    while worker.piece().is_some() {
        assert!(worker.came(1, false));
        bench.clock.advance(TimeSpan::from_secs(1));
        assert!(worker.came(LEN - 1, false));
        worker.records(0);
    }
}

/// A connection stands still in the first of its two pieces: the other one takes the second piece, and
/// then the first. What came of that counts no more, and the slow call ends.
#[test]
fn a_piece_that_is_taken_in_its_middle_counts_once_and_ends_its_call() {
    on_a_file("taken", 4, |bench, partial| {
        let board = Board::new(partial, (&bench.progress, &bench.clock), (2, 2 * LEN));
        let slow = board.joins().unwrap();
        assert!(slow.takes_next());
        let quick = board.joins().unwrap();
        assert!(quick.takes_next());
        let (tell, ended) = mpsc::channel();
        slow.asks().holds(move || tell.send(()).unwrap());
        assert!(slow.came(400, false));
        bench.clock.advance(TimeSpan::from_secs(20));
        brings(bench, &quick);

        assert!(quick.helps());
        assert_eq!(quick.rest(), Some(ByteRange { start: LEN, len: LEN }));
        assert_eq!(slow.rest(), Some(ByteRange { start: 400, len: 600 }));
        assert!(ended.try_recv().is_err(), "it goes on with the piece it has");
        brings(bench, &quick);

        assert!(quick.helps());
        ended.try_recv().unwrap();
        assert_eq!(bench.progress.bytes().0, 3 * LEN);
        // The rest of it was on its way.
        assert_eq!((slow.came(600, false), slow.records(0), slow.rest()), (false, None, None));
        assert_eq!(partial.missing(), [1]);
        brings(bench, &quick);
        assert!(!quick.helps(), "nothing is left");

        drop((slow, quick));
        let told = Cell::new(0);
        board.watch(&|came| told.set(came));
        assert_eq!((told.get(), bench.progress.bytes().0), (4 * LEN, 4 * LEN));
        board.ended().unwrap();
    });
}

/// Regression: a connection that had lost its piece wrote what it had of it all the same, over what the other
/// one had brought and the sums of the clip had read.
#[test]
fn a_connection_writes_nothing_of_a_piece_another_one_has() {
    on_a_file("late", 2, |bench, partial| {
        let board = Board::new(partial, (&bench.progress, &bench.clock), (2, LEN));
        let slow = board.joins().unwrap();
        assert!(slow.takes_next());
        let quick = board.joins().unwrap();
        assert!(quick.takes_next());
        let (tell, ended) = mpsc::channel();
        slow.asks().holds(move || tell.send(()).unwrap());
        assert!(slow.came(400, false));
        bench.clock.advance(TimeSpan::from_secs(20));
        brings(bench, &quick);
        let of = |byte| {
            let mut pages = Pages::default();
            pages.of(400).fill(byte);
            pages
        };
        assert!(slow.writes(&mut of(1), 400, 0).unwrap());

        // It writes at the moment its piece is taken: the other one begins after that.
        let writing = Arc::clone(&board.state().works[0].writing);
        let (held, order) = (writing.lock().unwrap(), Mutex::new(Vec::new()));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(quick.helps());
                order.lock().unwrap().push("taken");
            });
            ended.recv().unwrap();
            order.lock().unwrap().push("written");
            drop(held);
        });
        assert_eq!(*order.lock().unwrap(), ["written", "taken"]);
        assert!(quick.writes(&mut of(2), 400, 0).unwrap());
        assert!(!slow.writes(&mut of(1), 400, 0).unwrap());
        let (mut read, source) = (Pages::default(), partial.source().unwrap());
        source.read(read.of(1000), 0).unwrap();
        assert_eq!(read.first(400), [2; 400]);
    });
}

/// A run that nobody fetches goes before the end of one that somebody does.
#[test]
fn a_connection_that_is_done_helps_nobody_while_a_run_is_left() {
    on_a_file("left", 3, |bench, partial| {
        let board = Board::new(partial, (&bench.progress, &bench.clock), (2, LEN));
        let slow = board.joins().unwrap();
        assert!(board.joins().is_none(), "one waits for a lane at a time");
        assert!(slow.takes_next());
        let quick = board.joins().unwrap();
        assert!(quick.takes_next());
        slow.asks();
        bench.clock.advance(TimeSpan::from_secs(20));
        brings(bench, &quick);
        assert!(!quick.helps());
        let last = board.joins().unwrap();
        assert!(last.takes_next() && board.joins().is_none());
        brings(bench, &last);
        assert!(last.helps());
    });
}

/// The sums of a file wait for a piece again that turned out not to be there.
#[test]
fn a_piece_the_file_does_not_hold_is_waited_for_again() {
    on_a_file("again", 3, |_, partial| {
        // Nothing was written: the file holds zeros.
        partial.record(1, Crc64Nvme::of(&[0; 1000])).unwrap();
        partial.record(2, 7).unwrap();
        assert!(partial.has_all_before(2 * LEN));
        assert_eq!(partial.look_again(&|| false).unwrap(), 1);
        assert!(partial.has_all_before(LEN) && !partial.has_all_before(2 * LEN));
    });
}

/// A failure ends the calls of the other connections, and what still comes over them is not taken.
#[test]
fn a_failure_ends_every_call() {
    on_a_file("fails", 2, |bench, partial| {
        let board = Board::new(partial, (&bench.progress, &bench.clock), (2, LEN));
        let own = board.joins().unwrap();
        assert!(own.takes_next());
        let (tell, ended) = mpsc::channel();
        own.asks().holds(move || tell.send(()).unwrap());
        assert!(own.came(400, false));
        board.fail(TransferError::Stopped);
        ended.try_recv().unwrap();
        assert!(!own.came(100, false));
        assert_eq!(bench.progress.bytes().0, 400);
    });
}
