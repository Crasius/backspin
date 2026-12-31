//! A film behind a clip whose time a test moves on: what shows when, and what is decoded for it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::*;

/// A film whose pictures last alike, their numbers for pictures; its decoder is as slow as the test says.
#[derive(Clone)]
pub(in crate::player::beside) struct Tape {
    fps: i64,
    pictures: usize,
    gop: usize,
    next: Option<usize>,
    /// Every sample that was decoded.
    decoded: Rc<RefCell<Vec<usize>>>,
    /// The one that does not decode.
    broken: Rc<Cell<Option<usize>>>,
    /// Whether there is a decoder.
    is_open: Rc<Cell<bool>>,
}

impl Tape {
    pub(in crate::player::beside) fn new(fps: i64, pictures: usize) -> Self {
        let (decoded, broken, is_open) = Default::default();
        Self { fps, pictures, gop: 30, next: None, decoded, broken, is_open }
    }

    /// When picture `index` begins.
    fn begins(&self, index: usize) -> TimeSpan {
        let hns = i64::try_from(index.min(self.pictures)).unwrap() * 10_000_000;
        TimeSpan::from_hns((hns + self.fps / 2) / self.fps)
    }
}

impl Source for Tape {
    type Shot = usize;

    fn shown_at(&self, at: TimeSpan) -> Option<usize> {
        (0..self.pictures).find(|index| (self.begins(*index)..self.begins(index + 1)).contains(&at))
    }

    fn lasts(&self, index: usize) -> (TimeSpan, TimeSpan) {
        (self.begins(index), self.begins(index + 1))
    }

    fn runs(&self) -> (TimeSpan, TimeSpan) {
        (TimeSpan::ZERO, self.begins(self.pictures))
    }

    fn keyframe(&self, index: usize) -> Option<usize> {
        Some(index / self.gop * self.gop)
    }

    fn step(&mut self, target: usize) -> Result<Option<usize>, FailReason> {
        assert!(target < self.pictures, "there is no picture {target}");
        let keyframe = target / self.gop * self.gop;
        let index = self.next.filter(|next| (keyframe..=target).contains(next)).unwrap_or(keyframe);
        self.is_open.set(true);
        self.decoded.borrow_mut().push(index);
        if self.broken.get() == Some(index) {
            self.next = None;
            return Err(FailReason::Damaged);
        }
        self.next = Some(index + 1);
        Ok((index == target).then_some(index))
    }

    fn rest(&mut self) {
        self.is_open.set(false);
        self.next = None;
    }
}

/// What came to the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Picture(usize),
    Nothing,
    Failure,
}

/// The film, the clip, and how long a sample takes.
struct Rig {
    follower: Follower<Tape>,
    tape: Tape,
    clip: Course,
    takes: Duration,
    /// The clip's time at each.
    seen: Vec<(TimeSpan, Seen)>,
}

impl Rig {
    fn new(tape: &Tape, start: TimeSpan, shown: Option<[TimeSpan; 2]>) -> Self {
        let clip =
            Course { at: TimeSpan::ZERO, pace: 0, jump: 0, is_dark: false, is_unseen: false };
        let follower = Follower::new(tape.clone(), start, shown);
        Self { follower, tape: tape.clone(), clip, takes: Duration::ZERO, seen: Vec::new() }
    }

    /// Lets the clip go on for `real` time.
    fn pass(&mut self, real: Duration) {
        let hns = i64::try_from(real.as_nanos() / 100).unwrap();
        self.clip.at = self.clip.at + TimeSpan::from_hns(hns * self.clip.pace / 100);
    }

    /// One turn of the thread, which takes its time; how long it sleeps after it.
    fn turn(&mut self) -> Option<Next<usize>> {
        let before = self.tape.decoded.borrow().len();
        let next = self.follower.turn(&self.clip);
        let decoded = self.tape.decoded.borrow().len() - before;
        assert!(decoded <= 1, "one sample at a time");
        self.pass(self.takes * u32::try_from(decoded).unwrap());
        assert!(self.follower.ready.len() <= AHEAD);
        let seen = match next {
            Next::Show(picture) => Seen::Picture(picture),
            Next::Clear => Seen::Nothing,
            Next::Fail(FailReason::Damaged) => Seen::Failure,
            other => return Some(other),
        };
        self.seen.push((self.clip.at, seen));
        None
    }

    /// The thread's work while `real` time passes.
    fn run(&mut self, real: Duration) {
        let end = self.clip.at.as_hns()
            + i64::try_from(real.as_nanos() / 100).unwrap() * self.clip.pace / 100;
        for _ in 0..100_000 {
            let left = Course { pace: self.clip.pace, ..self.clip }.until(TimeSpan::from_hns(end));
            let left = left.filter(|left| !left.is_zero());
            match self.turn() {
                Some(Next::Rest(most)) => match left {
                    Some(left) => self.pass(most.map_or(left, |most| most.min(left))),
                    None if self.clip.pace == 0 => {
                        assert_eq!(most, None, "a clip that stands wakes nobody");
                        return;
                    }
                    None => return,
                },
                _ if left.is_none() && self.clip.pace != 0 => return,
                _ => {}
            }
        }
        panic!("it never comes to rest");
    }

    fn jump(&mut self, at: TimeSpan) {
        (self.clip.at, self.clip.jump) = (at, self.clip.jump + 1);
    }

    /// The clip stands at `at`: what came to the screen.
    fn stand(&mut self, at: TimeSpan) -> Vec<Seen> {
        self.clip.pace = 0;
        self.jump(at);
        self.seen.clear();
        self.run(Duration::ZERO);
        self.seen.iter().map(|seen| seen.1).collect()
    }

    fn take_decoded(&self) -> Vec<usize> {
        std::mem::take(&mut *self.tape.decoded.borrow_mut())
    }
}

fn ms(millis: i64) -> TimeSpan {
    TimeSpan::from_millis(millis)
}

/// Every picture comes with its first moment, at every pace, and the place is empty before the first one
/// and from the last one's end on.
#[test]
fn a_film_shows_each_picture_from_its_own_moment_on_and_nothing_before_or_after() {
    for pace in [25, 100, 150, 800] {
        let tape = Tape::new(60, 45);
        let mut rig = Rig::new(&tape, ms(2_500), None);
        (rig.clip.pace, rig.takes) = (pace, Duration::from_micros(500));
        // More than a second before it, as the user's clock counts, and then less.
        rig.jump(ms(2_500 - 12 * pace));
        rig.run(Duration::from_millis(190));
        assert!(!tape.is_open.get(), "at {pace} percent: a decoder long before the film");
        rig.run(Duration::from_millis(100));
        assert!(tape.is_open.get() && rig.seen.is_empty(), "at {pace} percent: it is ready");
        rig.run(Duration::from_secs(2) * 100 / u32::try_from(pace).unwrap() + EARLY);
        // A step of the clock at this pace.
        let moment = TimeSpan::from_hns(pace / 100 + 1);
        let mut due: Vec<_> = (0..45)
            .map(|picture| (ms(2_500) + tape.begins(picture), Seen::Picture(picture)))
            .collect();
        due.push((ms(3_250), Seen::Nothing));
        assert_eq!(rig.seen.len(), due.len(), "at {pace} percent: {:?}", rig.seen);
        for ((at, seen), (due_at, due)) in rig.seen.iter().zip(&due) {
            let late = *at - *due_at;
            assert_eq!(seen, due, "at {pace} percent");
            assert!(
                (TimeSpan::ZERO..=moment).contains(&late),
                "at {pace} percent: {seen:?} {late:?}"
            );
        }
        assert_eq!(rig.take_decoded(), (0..45).collect::<Vec<_>>(), "each of them once");
    }
}

/// The user shows it for a part of the clip only; it began before that and goes on after it.
#[test]
fn a_part_of_a_film_begins_and_ends_with_the_right_pictures() {
    let tape = Tape::new(50, 200);
    let mut rig = Rig::new(&tape, ms(-1_000), Some([ms(1_010), ms(1_130)]));
    rig.clip.pace = 100;
    rig.run(Duration::from_secs(3));
    let expected: Vec<_> = [(1_010, 100), (1_020, 101), (1_040, 102), (1_060, 103)]
        .into_iter()
        .chain([(1_080, 104), (1_100, 105), (1_120, 106)])
        .map(|(at, picture)| (ms(at), Seen::Picture(picture)))
        .chain([(ms(1_130), Seen::Nothing)])
        .collect();
    assert_eq!(rig.seen, expected);
    // The way there from its keyframe, and none past the end.
    assert_eq!(rig.take_decoded(), (90..=106).collect::<Vec<_>>());
    assert_eq!(rig.stand(ms(1_129)), [Seen::Picture(106)]);
    assert_eq!(rig.stand(ms(1_130)), [Seen::Nothing]);
    assert_eq!(rig.stand(ms(1_009)), [], "an empty place stays empty without a word");
    // A part in which the film has no picture.
    rig.take_decoded();
    let mut rig = Rig::new(&tape, TimeSpan::ZERO, Some([ms(5_000), ms(6_000)]));
    rig.clip.pace = 100;
    rig.run(Duration::from_secs(8));
    assert_eq!((rig.seen.len(), rig.take_decoded().len()), (0, 0));
}

#[test]
fn a_clip_that_stands_has_the_picture_of_its_own_moment_beside_it_after_every_jump() {
    let tape = Tape::new(60, 300);
    let mut rig = Rig::new(&tape, ms(-500), None);
    // Forward, back, into the same picture, and before and after the film.
    for at in [1_000, 3_000, 2_999, 1_500, 20, 0, 4_499, 700] {
        let picture = usize::try_from((at + 500) * 60 / 1_000).unwrap();
        assert_eq!(rig.stand(ms(at)), [Seen::Picture(picture)], "{at} ms");
    }
    assert_eq!(rig.stand(ms(701)), [], "it is there already");
    assert_eq!(rig.stand(ms(4_500)), [Seen::Nothing]);
    // It played, and what it had ahead is not what the jump asks for; then it is.
    rig.jump(ms(1_000));
    rig.clip.pace = 100;
    rig.run(Duration::from_millis(105));
    assert_eq!(rig.seen.last().map(|seen| seen.1), Some(Seen::Picture(96)));
    assert_eq!(rig.stand(ms(200)), [Seen::Picture(42)]);
    rig.clip.pace = 100;
    rig.run(Duration::from_millis(5));
    rig.take_decoded();
    assert_eq!(rig.stand(ms(234)), [Seen::Picture(44)]);
    assert!(rig.take_decoded().is_empty(), "it was at hand");
}

#[test]
fn a_jump_on_the_way_to_a_picture_leaves_that_one_unseen() {
    // Forward and back, and with the clip at rest and playing.
    for (pace, from, to) in [(0, 0, 120), (100, 0, 120), (100, 180, 120)] {
        let tape = Tape::new(60, 300);
        let mut rig = Rig::new(&tape, TimeSpan::ZERO, None);
        (rig.clip.pace, rig.takes) = (pace, Duration::from_millis(1));
        rig.jump(tape.begins(from + 29));
        for _ in 0..10 {
            assert_eq!(rig.turn(), Some(Next::Again), "it is under way");
        }
        rig.jump(tape.begins(to));
        rig.run(Duration::ZERO);
        while rig.seen.is_empty() {
            rig.turn();
        }
        assert_eq!(rig.seen[0].1, Seen::Picture(to), "from {from} at {pace} percent");
        let expected: Vec<usize> = (from..from + 10).chain([to]).collect();
        assert_eq!(rig.take_decoded()[..11], expected);
    }
}

/// A decoder that needs three times as long as a picture lasts.
#[test]
fn a_film_too_slow_for_the_clip_moves_on_and_starts_again_from_every_keyframe() {
    let tape = Tape::new(60, 600);
    let mut rig = Rig::new(&tape, TimeSpan::ZERO, None);
    (rig.clip.pace, rig.takes) = (100, Duration::from_millis(50));
    rig.run(Duration::from_secs(9));
    let pictures: Vec<usize> = rig
        .seen
        .iter()
        .map(|(at, seen)| {
            let Seen::Picture(picture) = seen else { panic!("{seen:?} at {at:?}") };
            let wanted = tape.shown_at(*at).unwrap();
            assert!(*picture <= wanted, "a picture before its time");
            // The keyframe before it and what decoding that one took.
            assert!(wanted - picture <= tape.gop + 6, "{picture} for {wanted}");
            *picture
        })
        .collect();
    assert!(pictures.is_sorted_by(|a, b| a < b), "{pictures:?}");
    assert!(pictures.len() >= 2 * 9 * 60 / tape.gop, "two of each keyframe's: {pictures:?}");
    let decoded = rig.take_decoded();
    assert!(decoded.is_sorted_by(|a, b| a < b), "none twice");
}

#[test]
fn a_film_runs_back_with_the_clip() {
    let tape = Tape::new(60, 120);
    let mut rig = Rig::new(&tape, ms(500), None);
    rig.clip.pace = -100;
    rig.jump(ms(3_000));
    rig.run(Duration::from_secs(3));
    // The last moment of each, going back, is the one before the next one's first.
    let mut due: Vec<_> = (0..120)
        .rev()
        .map(|picture| (ms(500) + tape.begins(picture + 1) - MOMENT, Seen::Picture(picture)))
        .collect();
    due.push((ms(500) - MOMENT, Seen::Nothing));
    assert_eq!(rig.seen, due);
    // Too slow, it still moves on.
    let mut rig = Rig::new(&tape, ms(500), None);
    (rig.clip.pace, rig.takes) = (-100, Duration::from_millis(10));
    rig.jump(ms(2_490));
    rig.run(Duration::from_secs(2));
    let shown = rig.seen.iter().filter(|seen| matches!(seen.1, Seen::Picture(_))).count();
    assert!(shown >= 5, "{:?}", rig.seen);
}

#[test]
fn a_film_that_fails_is_tried_again_after_a_jump_and_not_before() {
    let tape = Tape::new(60, 300);
    let mut rig = Rig::new(&tape, TimeSpan::ZERO, None);
    tape.broken.set(Some(12));
    rig.clip.pace = 100;
    rig.run(Duration::from_secs(1));
    // Two ahead of the one that shows.
    let last = rig.seen[rig.seen.len() - 2..].iter().map(|seen| seen.1).collect::<Vec<_>>();
    assert_eq!(last, [Seen::Picture(10), Seen::Failure]);
    assert_eq!(rig.take_decoded().last(), Some(&12), "no other try");
    tape.broken.set(None);
    assert_eq!(rig.stand(ms(200)), [Seen::Picture(12)]);
    tape.broken.set(Some(20));
    assert_eq!(rig.stand(ms(350)), [Seen::Failure]);
    // The clip's pictures come back on another card.
    assert!(tape.is_open.get());
    rig.clip.is_dark = true;
    rig.run(Duration::ZERO);
    assert!(!tape.is_open.get());
    tape.broken.set(None);
    rig.clip.is_dark = false;
    rig.seen.clear();
    rig.run(Duration::ZERO);
    assert_eq!(rig.seen, [(ms(350), Seen::Picture(21))]);
}

#[test]
fn a_dark_clip_takes_the_film_with_it_and_an_unseen_one_leaves_it_as_it_is() {
    let tape = Tape::new(60, 300);
    let mut rig = Rig::new(&tape, TimeSpan::ZERO, None);
    assert_eq!(rig.stand(ms(100)), [Seen::Picture(6)]);
    rig.take_decoded();
    (rig.clip.is_unseen, rig.clip.pace) = (true, 100);
    rig.run(Duration::from_secs(1));
    assert_eq!((rig.seen.len(), rig.take_decoded().len()), (1, 0));
    rig.clip.is_unseen = false;
    rig.clip.pace = 0;
    rig.run(Duration::ZERO);
    assert_eq!(rig.seen[1..], [(ms(1_100), Seen::Picture(66))]);
    rig.clip.is_dark = true;
    rig.run(Duration::ZERO);
    assert_eq!((rig.seen[2].1, tape.is_open.get()), (Seen::Nothing, false));
}
