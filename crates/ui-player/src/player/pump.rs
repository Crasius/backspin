//! The thread of an open clip that shows its pictures ([`start`]): it moves `core` on, sleeps until the
//! next picture is due, and hands each one to the film when the desktop takes another.
//!
//! - **It holds `core` for a turn only**, a few microseconds: never while it sleeps, waits for the
//!   desktop or draws. So the interface never waits for a picture, and a picture never for the
//!   interface.
//! - **One picture waits at most.** A newer one that is due before the desktop took the last replaces it,
//!   and a jump of the position throws it away: after each wait the thread asks whether it is still
//!   wanted (`super::frames`, Chosen and accepted).
//! - **What the desktop took is what is shown.** The interface, and the clock of a play that waits for its
//!   first picture, hear of it from here ([`Core::accept`]).
//! - **What ends a sleep:** the time of the next picture, the decode thread with something to take
//!   (`crate::decode`, Waking), a command of the user's.
//! - **Closing** joins nothing. The clip's number changes and the film rings, in this order; the thread
//!   finds another number and goes, with its share of the graphics device.
//! - **A device that is lost** fails the next picture. The decoder and every picture on it go and come
//!   back on the device there is after a pause (`super::rest`), at the position the clip has.
//! - **What it came to** goes to the log when a clip in the large player closes ([`Tally`]): whoever says
//!   that a clip stutters can send it. What the desktop took is not yet what a display showed, so the
//!   desktop is asked for that by itself.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ui_shell::film::{self, Film, Place, Projected, Projector, Rang};

use super::core::Core;
use super::frames::Chosen;
use super::rest::Rest;
use super::turn::{Word, turn};
use super::{lock, rest};
use crate::decode::{ClipSource, Wake};
use crate::render::Picture;

/// Where the pictures go.
trait Stage {
    /// Sleeps until somebody rings or `most` is over.
    fn rest(&self, most: Option<Duration>);
    /// The same, or until the next picture may be shown.
    fn wait(&mut self, most: Option<Duration>) -> Rang;
    /// Shows `picture`, for which [`Self::wait`] said so.
    fn show(&mut self, picture: &Picture) -> Result<Projected, String>;
    /// How many pictures a display showed so far; none when the desktop does not say.
    fn displayed(&mut self) -> Option<u64>;
    fn let_go(&mut self);
}

impl Stage for Projector {
    fn rest(&self, most: Option<Duration>) {
        Self::rest(self, most);
    }

    fn wait(&mut self, most: Option<Duration>) -> Rang {
        Self::wait(self, most)
    }

    fn show(&mut self, picture: &Picture) -> Result<Projected, String> {
        let Some((lease, colours)) = picture.on_the_card() else {
            return Err("the picture lies in system memory".to_owned());
        };
        Self::show(self, lease, &colours).map_err(|error| error.to_string())
    }

    fn displayed(&mut self) -> Option<u64> {
        Self::displayed(self)
    }

    fn let_go(&mut self) {
        Self::let_go(self);
    }
}

/// Opens `clip` in place of the one `core` has, with a thread that shows it on `film`.
pub(super) fn start(core: &Arc<Mutex<Core>>, film: &Film, clip: ClipSource) -> io::Result<()> {
    // The last clip's thread hears its bell for the last time when the film gets another one.
    lock(core).close();
    let projector = film.projector().map_err(io::Error::other)?;
    let bell = projector.bell();
    let (number, tell) = {
        let mut core = lock(core);
        core.open(clip, bell);
        let (page, head) = (Arc::clone(&core.env.wake), Arc::clone(&core.env.redraw));
        (core.clip_number(), Tell { page, head })
    };
    let core = Arc::clone(core);
    let place = film.place();
    let tally = Tally { is_told: place == Place::Below, ..Tally::default() };
    let run = move || {
        let tally = run((&core, number), projector, &tell, tally);
        film::closed(place, tally.submitted, tally.passed);
    };
    let _runs_until_the_clip_closes =
        std::thread::Builder::new().name("player-show".to_owned()).spawn(run)?;
    Ok(())
}

/// Whom it tells.
struct Tell {
    page: Wake,
    /// Of what moves on it by itself.
    head: Wake,
}

/// What became of the pictures of a clip that played.
#[derive(Debug, Default)]
struct Tally {
    decoded: u64,
    /// `super::frames`. At two or four times the speed most are.
    passed: u64,
    /// The desktop took them.
    submitted: u64,
    /// They were on a display, as far as the desktop said by the last one.
    displayed: Option<u64>,
    /// The log hears of it.
    is_told: bool,
}

impl Drop for Tally {
    fn drop(&mut self) {
        let Self { decoded, passed, submitted, displayed, is_told } = *self;
        if is_told && submitted > 0 {
            tracing::info!(
                decoded,
                passed,
                submitted,
                displayed,
                "player: pictures of the clip that closed"
            );
        }
    }
}

fn run(
    (core, clip): (&Mutex<Core>, u64),
    mut stage: impl Stage,
    tell: &Tell,
    mut tally: Tally,
) -> Tally {
    let mut waiting: Option<Chosen> = None;
    loop {
        let turned = {
            let mut core = lock(core);
            if !core.holds(clip) {
                return tally;
            }
            turn(&mut core)
        };
        if turned.is_news {
            (tell.page)();
        } else if turned.has_moved {
            (tell.head)();
        }
        tally.decoded += turned.decoded;
        tally.passed += turned.passed;
        if turned.picture.is_some() {
            waiting = turned.picture;
        }
        if turned.rest != Rest::No {
            waiting = None;
        }
        if turned.rest == Rest::Gone {
            stage.let_go();
        }
        let Some(Chosen { picture, number }) = &waiting else {
            stage.rest(turned.next);
            continue;
        };
        if stage.wait(turned.next) != Rang::Slot {
            continue;
        }
        if !lock(core).wants(clip, *number) {
            waiting = None;
            continue;
        }
        let shown = match stage.show(picture) {
            Ok(shown @ (Projected::New | Projected::Again | Projected::Next)) => shown,
            Ok(Projected::NotYet) => {
                stage.rest(Some(AGAIN));
                continue;
            }
            Ok(Projected::Gone) => return tally,
            Err(why) => {
                tracing::warn!("player: a picture is not shown: {why}");
                stage.let_go();
                let mut core = lock(core);
                if core.holds(clip) {
                    rest::lose_card(&mut core);
                }
                waiting = None;
                continue;
            }
        };
        let word = lock(core).accepted(clip, picture.index());
        if shown == Projected::New || word == Word::News {
            (tell.page)();
        } else if shown == Projected::Again || word == Word::Moves {
            // The page as it is, with the picture in it, or with what lies over it.
            (tell.head)();
        }
        tally.submitted += 1;
        if tally.is_told {
            tally.displayed = stage.displayed();
        }
        waiting = None;
    }
}

/// How long the desktop gets that gave a slot and then did not take the picture, which its documentation
/// allows and no driver here does.
const AGAIN: Duration = Duration::from_millis(1);

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::thread::JoinHandle;

    use bsp_model::time::{Clock as _, ManualClock, TimeSpan, Timestamp, WallTime};

    use super::*;
    use crate::audio::shared::Shared;
    use crate::clock::AudioReading;
    use crate::decode::{Command, DecodeThread, Delivered, Role};
    use crate::player::rest::{MOST_TRIES, PAUSE};
    use crate::player::{Marks, inbox, tests};
    use crate::rate::{Rate, Speed};
    use crate::render::Colour;
    use crate::state::{FailReason, PlayerState};

    /// What the thread asks of its stage.
    #[derive(Debug, PartialEq)]
    enum Asked {
        Rest(Option<Duration>),
        Wait,
        Show(usize),
        LetGo,
    }

    #[derive(Debug)]
    enum Answer {
        Rang(Rang),
        Shown(Result<Projected, String>),
    }

    /// A stage that hands every call to the test and stands still until it answers.
    struct Held {
        asked: Sender<Asked>,
        answers: Receiver<Answer>,
    }

    impl Held {
        fn ask(&self, asked: Asked) -> Answer {
            self.asked.send(asked).expect("the test listens");
            // A test that is over answers no more; its thread stands still.
            self.answers.recv().unwrap_or_else(|_| {
                loop {
                    std::thread::park();
                }
            })
        }
    }

    impl Stage for Held {
        fn rest(&self, most: Option<Duration>) {
            self.ask(Asked::Rest(most));
        }

        fn wait(&mut self, _most: Option<Duration>) -> Rang {
            match self.ask(Asked::Wait) {
                Answer::Rang(rang) => rang,
                Answer::Shown(_) => unreachable!("a wait ends with a ring"),
            }
        }

        fn show(&mut self, picture: &Picture) -> Result<Projected, String> {
            match self.ask(Asked::Show(picture.index())) {
                Answer::Shown(shown) => shown,
                Answer::Rang(_) => unreachable!("a picture is shown or not"),
            }
        }

        fn displayed(&mut self) -> Option<u64> {
            None
        }

        fn let_go(&mut self) {
            self.ask(Asked::LetGo);
        }
    }

    /// A paused clip of 3 s at 30 fps whose show thread runs on a [`Held`].
    struct Rig {
        clock: Arc<ManualClock>,
        audio: Arc<Shared>,
        core: Arc<Mutex<Core>>,
        commands: Receiver<Command>,
        asked: Receiver<Asked>,
        answers: Sender<Answer>,
        wakes: Arc<AtomicUsize>,
        moves: Arc<AtomicUsize>,
        thread: JoinHandle<Tally>,
    }

    impl Rig {
        fn new() -> Self {
            let zero = (Timestamp::from_hns(0), WallTime::from_unix_millis(0));
            let clock = Arc::new(ManualClock::new(zero.0, zero.1));
            let audio = Arc::new(Shared::new(48_000));
            let mut core = tests::player(&clock, &audio);
            let (decode, commands) = DecodeThread::detached();
            core.decode = Some(decode);
            core.look();
            let number = core.clip_number();
            let core = Arc::new(Mutex::new(core));
            let ((ask, asked), (answers, answer)) = (channel(), channel());
            let (wakes, moves) = (Arc::default(), Arc::default());
            let (held, own) = (Held { asked: ask, answers: answer }, Arc::clone(&core));
            let counted = |count: &Arc<AtomicUsize>| -> Wake {
                let count = Arc::clone(count);
                Arc::new(move || {
                    count.fetch_add(1, Ordering::SeqCst);
                })
            };
            let tell = Tell { page: counted(&wakes), head: counted(&moves) };
            let thread =
                std::thread::spawn(move || run((&own, number), held, &tell, Tally::default()));
            Self { clock, audio, core, commands, asked, answers, wakes, moves, thread }
        }

        /// Brings the picture of sample `index` in `role`, as the decode thread does.
        fn bring(&self, index: usize, role: Role) {
            let mut core = lock(&self.core);
            let frame = bsp_media::Frame::full_chroma(2, 2, 8, 0, vec![0; 12]).expect("a frame");
            let picture = Picture::host(frame, Colour::of(None), index);
            let generation = core.generation;
            inbox::deliver(&mut core, Delivered { generation, index, role, picture });
        }

        fn expect(&self, asked: &Asked) {
            assert_eq!(self.asked.recv().expect("the thread runs"), *asked);
        }

        /// The desktop refuses picture `index`, which waits, for want of a device.
        fn lose(&self, index: usize) {
            self.show(index, Err("the device is gone".to_owned()));
            self.expect(&Asked::LetGo);
            self.ring(Rang::Bell);
            self.expect(&Asked::LetGo);
            self.ring(Rang::Bell);
        }

        /// The thread tries again after `pause`, or looks at the clip's end before.
        fn come_back(&self, pause: TimeSpan) {
            let most = Duration::from_nanos(pause.as_hns().unsigned_abs() * 100);
            assert!(self.rests().is_some_and(|next| next <= most));
            self.clock.advance(pause);
            self.ring(Rang::Late);
            self.rests();
        }

        fn ring(&self, rang: Rang) {
            self.answers.send(Answer::Rang(rang)).expect("the thread waits");
        }

        fn answer(&self, shown: Result<Projected, String>) {
            self.answers.send(Answer::Shown(shown)).expect("the thread waits");
        }

        /// The thread waits for the desktop, which is ready for picture `index` and says `shown` to it.
        fn show(&self, index: usize, shown: Result<Projected, String>) {
            self.expect(&Asked::Wait);
            self.ring(Rang::Slot);
            self.expect(&Asked::Show(index));
            self.answer(shown);
        }

        /// The thread rests: for how long.
        fn rests(&self) -> Option<Duration> {
            match self.asked.recv().expect("the thread runs") {
                Asked::Rest(most) => most,
                other => unreachable!("it rests: {other:?}"),
            }
        }

        /// The picture the interface names, and whether the clock still waits for one.
        fn seen(&self) -> (Option<usize>, bool) {
            let core = lock(&self.core);
            (core.shown().map(|shown| shown.index), core.waits_for_picture())
        }
    }

    #[test]
    fn a_picture_that_is_due_while_the_desktop_is_busy_replaces_the_one_that_waits() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        lock(&rig.core).set_rate(Rate::Forward2);
        for index in 0..3 {
            rig.bring(index, Role::Play);
        }
        rig.ring(Rang::Bell);
        rig.show(0, Ok(Projected::New));
        rig.rests();
        rig.clock.advance(TimeSpan::from_millis(17));
        rig.ring(Rang::Late);
        rig.expect(&Asked::Wait);
        rig.clock.advance(TimeSpan::from_millis(17));
        rig.ring(Rang::Late);
        rig.show(2, Ok(Projected::Next));
        // Nothing is queued: the decode thread rings with the next one, and the clip's end is the only
        // time that comes by itself.
        let to_the_end = (TimeSpan::from_secs(3) - TimeSpan::from_millis(68)).as_hns() / 2;
        let to_the_end = Duration::from_nanos(to_the_end.unsigned_abs() * 100);
        assert_eq!(rig.rests(), Some(to_the_end));
    }

    /// Regression: the log said that no picture was left out while the decode thread had left some out, because
    /// only those that had reached the queue counted.
    #[test]
    fn every_picture_between_two_that_showed_counts_as_passed_over_but_not_over_a_jump() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        lock(&rig.core).set_rate(Rate::Forward2);
        let show = |index: usize| {
            rig.bring(index, Role::Play);
            rig.ring(Rang::Bell);
            rig.show(index, Ok(if index == 0 { Projected::New } else { Projected::Next }));
            rig.rests();
        };
        show(0);
        // The decode thread did not bring picture 1.
        rig.clock.advance(TimeSpan::from_millis(34));
        show(2);
        rig.clock.advance(TimeSpan::from_millis(17));
        show(3);
        lock(&rig.core).seek(TimeSpan::from_secs(2));
        show(60);
        lock(&rig.core).close();
        rig.ring(Rang::Bell);
        let tally = rig.thread.join().expect("the thread ends");
        assert_eq!((tally.submitted, tally.passed), (4, 1));
    }

    /// A cut lies at the picture the interface names. It named the one that was due, which waited for the
    /// desktop and which the next one replaced before anybody saw it.
    #[test]
    fn the_interface_names_the_picture_the_desktop_took_and_the_clock_waits_for_the_first() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        lock(&rig.core).set_rate(Rate::Forward2);
        for index in 0..3 {
            rig.bring(index, Role::Play);
        }
        rig.ring(Rang::Bell);
        rig.expect(&Asked::Wait);
        rig.clock.advance(TimeSpan::from_millis(500));
        rig.ring(Rang::Late);
        rig.show(0, Ok(Projected::NotYet));
        assert_eq!(rig.rests(), Some(AGAIN));
        assert_eq!(rig.seen(), (None, true), "the desktop did not take it");
        rig.ring(Rang::Late);
        rig.show(0, Ok(Projected::New));
        rig.rests();
        assert_eq!(rig.seen(), (Some(0), false));
        assert_eq!(lock(&rig.core).position(), TimeSpan::ZERO, "the clock starts with the picture");
        for _ in 0..2 {
            rig.clock.advance(TimeSpan::from_millis(17));
            rig.ring(Rang::Late);
            rig.expect(&Asked::Wait);
            assert_eq!(rig.seen(), (Some(0), false), "another one is due and waits");
        }
        rig.ring(Rang::Slot);
        rig.expect(&Asked::Show(2));
        rig.answer(Ok(Projected::Next));
        rig.rests();
        assert_eq!(rig.seen(), (Some(2), false));
    }

    #[test]
    fn a_jump_throws_away_the_picture_that_waits_for_the_desktop() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        lock(&rig.core).set_rate(Rate::Forward2);
        rig.bring(0, Role::Play);
        rig.bring(1, Role::Play);
        rig.ring(Rang::Bell);
        rig.show(0, Ok(Projected::New));
        rig.rests();
        rig.clock.advance(TimeSpan::from_millis(17));
        rig.ring(Rang::Late);
        rig.expect(&Asked::Wait);
        lock(&rig.core).seek(TimeSpan::from_secs(2));
        // The desktop is ready before the thread hears of the seek.
        rig.ring(Rang::Slot);
        assert_eq!(rig.rests(), None, "the next one is the seek's");
        rig.bring(60, Role::Play);
        rig.ring(Rang::Bell);
        rig.show(60, Ok(Projected::Next));
        rig.rests();

        // Paused, two steps through pictures that are at hand.
        lock(&rig.core).pause();
        rig.bring(61, Role::Neighbour);
        rig.bring(62, Role::Neighbour);
        lock(&rig.core).step(1);
        rig.ring(Rang::Bell);
        rig.expect(&Asked::Wait);
        lock(&rig.core).step(1);
        rig.ring(Rang::Slot);
        rig.show(62, Ok(Projected::Next));
        assert_eq!(rig.rests(), None);
        assert_eq!(rig.seen(), (Some(62), false));
    }

    #[test]
    fn the_interface_hears_of_the_first_picture_and_then_only_of_the_marks_it_shows() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        {
            let mut core = lock(&rig.core);
            let ms = TimeSpan::from_millis;
            core.watch(Some(Marks {
                every: ms(100),
                at: vec![ms(60)],
                head: Some(ms(40)),
                over: vec![],
                turns: vec![],
            }));
            core.set_rate(Rate::Forward2);
            core.look();
        }
        let heard: Vec<usize> = (0..6_usize)
            .map(|index| {
                rig.bring(index, Role::Play);
                rig.ring(Rang::Bell);
                rig.show(index, Ok(if index == 0 { Projected::New } else { Projected::Next }));
                rig.rests();
                let heard = rig.wakes.swap(0, Ordering::SeqCst);
                lock(&rig.core).look();
                rig.clock.advance(TimeSpan::from_hns(166_667));
                heard
            })
            .collect();
        assert!(heard[0] >= 1, "the first picture: {heard:?}");
        assert_eq!(heard[1..].iter().sum::<usize>(), 2, "at 60 and at 100 ms: {heard:?}");
        let moves = rig.moves.load(Ordering::SeqCst);
        assert_eq!(moves, 2, "at 133 and at 167 ms; before that the page brought it along");
    }

    /// A layer of an add-on, which a key changes: the page has nothing to do with it.
    #[test]
    fn what_lies_over_the_picture_is_drawn_when_the_desktop_took_one_past_another_of_its_times() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        {
            let (mut core, ms) = (lock(&rig.core), TimeSpan::from_millis);
            // The second picture shows at 33 ms and the fourth at 100.
            let over = vec![ms(20), ms(80), ms(90)];
            let (every, head) = (ms(9_000), Some(ms(9_000)));
            core.watch(Some(Marks { every, at: vec![], head, over, turns: vec![] }));
            core.set_rate(Rate::Forward2);
            core.look();
        }
        let mut heard = Vec::new();
        for index in 0..6_usize {
            rig.bring(index, Role::Play);
            rig.ring(Rang::Bell);
            assert_eq!(rig.moves.load(Ordering::SeqCst), 0, "it is not on the screen yet");
            rig.show(index, Ok(if index == 0 { Projected::New } else { Projected::Next }));
            rig.rests();
            heard.push(rig.moves.swap(0, Ordering::SeqCst));
            if index == 0 {
                lock(&rig.core).look();
                rig.wakes.store(0, Ordering::SeqCst);
            }
            rig.clock.advance(TimeSpan::from_hns(166_667));
        }
        assert_eq!(heard, [0, 1, 0, 1, 0, 0]);
        assert_eq!(rig.wakes.load(Ordering::SeqCst), 0, "the page stands still");
    }

    #[test]
    fn a_closed_clip_ends_its_thread_which_shows_nothing_more() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        rig.bring(0, Role::Shown);
        lock(&rig.core).close();
        rig.ring(Rang::Bell);
        rig.thread.join().expect("the thread ends");
        assert!(rig.asked.recv().is_err(), "nothing was asked of the stage any more");
        assert_eq!(rig.wakes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_picture_of_a_lost_device_has_the_clip_s_pictures_decoded_anew() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        rig.bring(0, Role::Shown);
        rig.ring(Rang::Bell);
        rig.lose(0);
        assert!(matches!(rig.commands.try_recv(), Ok(Command::Rest)));
        assert!(rig.commands.try_recv().is_err(), "the driver needs a moment");
        rig.come_back(PAUSE);
        let asked = rig.commands.try_recv();
        assert!(matches!(asked, Ok(Command::Show { target: 0, exact: true, .. })));
        rig.bring(0, Role::Shown);
        rig.ring(Rang::Bell);
        rig.show(0, Ok(Projected::New));
        assert_eq!(rig.rests(), None);
        assert_eq!(rig.seen(), (Some(0), false));
    }

    /// Regression: a clip that gave its decoder to another player would lose its picture with it.
    #[test]
    fn a_clip_without_its_decoder_keeps_what_it_shows() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        rig.bring(0, Role::Shown);
        rig.ring(Rang::Bell);
        rig.show(0, Ok(Projected::New));
        rig.rests();
        rig.bring(30, Role::Shown);
        rig.ring(Rang::Bell);
        rig.expect(&Asked::Wait);
        tests::another_takes_the_place(&lock(&rig.core));
        rig.ring(Rang::Bell);
        assert_eq!(rig.rests(), None, "it lets nothing go, and shows no picture that waited");
        assert_eq!(rig.seen(), (Some(0), false));
    }

    /// The sound went on behind the error, and nothing could stop it.
    #[test]
    fn a_card_that_stays_away_ends_the_sound_and_the_clock_with_the_picture() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        lock(&rig.core).play();
        rig.bring(0, Role::Play);
        rig.ring(Rang::Bell);
        rig.show(0, Ok(Projected::New));
        rig.rests();
        assert!(rig.audio.playing());
        rig.audio.publish(&AudioReading {
            epoch: lock(&rig.core).epoch,
            base: TimeSpan::ZERO,
            handed: 4_800,
            buffer: 480,
            rate: 48_000,
            stamp: rig.clock.now(),
            latency: TimeSpan::ZERO,
            drained: false,
            speed: Speed::NORMAL,
        });
        rig.bring(3, Role::Play);
        rig.ring(Rang::Bell);
        for tried in 0..MOST_TRIES {
            rig.lose(3);
            assert!(rig.audio.playing(), "the sound goes on while the card may come back");
            rig.come_back(TimeSpan::from_hns(PAUSE.as_hns() << tried));
            rig.bring(3, Role::Play);
            rig.ring(Rang::Bell);
        }
        rig.lose(3);
        assert_eq!(rig.rests(), None);
        assert!(rig.audio.paused());
        let core = lock(&rig.core);
        assert_eq!(core.state(), PlayerState::Failed(FailReason::Decoder));
        let at = core.position();
        rig.clock.advance(TimeSpan::from_secs(1));
        assert_eq!(core.position(), at);
        assert!(core.decode.is_none(), "nobody decodes on");
    }

    /// The thread of a clip that failed heard that the next one opens before the player had closed it. It
    /// slept again, on a bell that nobody rings any more, and stayed for good.
    #[test]
    fn a_clip_s_thread_hears_of_the_next_clip_when_its_own_is_closed() {
        let zero = (Timestamp::from_hns(0), WallTime::from_unix_millis(0));
        let clock = Arc::new(ManualClock::new(zero.0, zero.1));
        let core = tests::player(&clock, &Arc::new(Shared::new(48_000)));
        let core = Arc::new(Mutex::new(core));
        let film = Film::new(Place::Below);
        for _ in 0..200 {
            lock(&core).close();
            let old = film.projector().expect("a bell");
            let (number, seen) = (lock(&core).clip_number(), Arc::clone(&core));
            let (sleeps, is_asleep) = channel();
            let old = std::thread::spawn(move || {
                sleeps.send(()).expect("the test waits");
                old.rest(None);
                lock(&seen).holds(number)
            });
            is_asleep.recv().expect("the thread runs");
            let missing = ClipSource::File("no such clip.mp4".into());
            start(&core, &film, missing).expect("a thread");
            assert!(!old.join().expect("it ends"), "it would sleep again");
        }
        lock(&core).close();
        film.clear();
    }
}
