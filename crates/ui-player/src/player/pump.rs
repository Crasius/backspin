//! The thread of an open clip that shows its pictures ([`start`]): it moves `core` on, sleeps until the
//! next picture is due, and hands each one to the film when the desktop takes another.
//!
//! - **It holds `core` for a turn only**, a few microseconds: never while it sleeps, waits for the
//!   desktop or draws. So the interface never waits for a picture, and a picture never for the
//!   interface.
//! - **One picture waits at most.** A newer one that is due before the desktop took the last replaces it.
//! - **What ends a sleep:** the time of the next picture, the decode thread with something to take
//!   (`crate::decode`, Waking), a command of the user's.
//! - **Closing** joins nothing. The clip's number changes and the film rings; the thread finds another
//!   number and goes, with its share of the graphics device.
//! - **A device that is lost** fails the next picture. The decoder and every picture on it go and come
//!   back on the device there is then (`Core::rest`), at the position the clip has. One that fails again
//!   and again fails the clip.
//! - **What it came to** goes to the log when a clip in the large player closes ([`Tally`]): whoever says
//!   that a clip stutters can send it.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ui_shell::film::{Film, Place, Projected, Projector, Rang};

use super::core::Core;
use super::lock;
use super::turn::turn;
use crate::decode::{ClipSource, Wake};
use crate::render::Picture;
use crate::state::FailReason;

/// Where the pictures go.
trait Stage {
    /// Sleeps until somebody rings or `most` is over.
    fn rest(&self, most: Option<Duration>);
    /// The same, or until the next picture may be shown.
    fn wait(&mut self, most: Option<Duration>) -> Rang;
    /// Shows `picture`, for which [`Self::wait`] said so.
    fn show(&mut self, picture: &Picture) -> Result<Projected, String>;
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

    fn let_go(&mut self) {
        Self::let_go(self);
    }
}

/// Opens `clip` in place of the one `core` has, with a thread that shows it on `film`.
pub(super) fn start(core: &Arc<Mutex<Core>>, film: &Film, clip: ClipSource) -> io::Result<()> {
    let projector = film.projector().map_err(io::Error::other)?;
    let bell = projector.bell();
    let (number, tell) = {
        let mut core = lock(core);
        core.open(clip, bell);
        let (page, head) = (Arc::clone(&core.env.wake), Arc::clone(&core.env.redraw));
        (core.clip_number(), Tell { page, head })
    };
    let core = Arc::clone(core);
    let tally = Tally { shown: 0, skipped: 0, is_told: film.place() == Place::Below };
    let run = move || run((&core, number), projector, &tell, tally);
    let _runs_until_the_clip_closes =
        std::thread::Builder::new().name("player-show".to_owned()).spawn(run)?;
    Ok(())
}

/// Whom it tells.
struct Tell {
    page: Wake,
    head: Wake,
}

/// What became of a clip's pictures.
#[derive(Default)]
struct Tally {
    shown: u64,
    /// Another one was due before they could show.
    skipped: u64,
    /// The log hears of it.
    is_told: bool,
}

impl Drop for Tally {
    fn drop(&mut self) {
        let Self { shown, skipped, is_told } = *self;
        if is_told && shown > 0 {
            tracing::info!(shown, skipped, "player: pictures of the clip that closed");
        }
    }
}

fn run((core, clip): (&Mutex<Core>, u64), mut stage: impl Stage, tell: &Tell, mut tally: Tally) {
    let mut waiting: Option<Picture> = None;
    let mut failures = 0;
    loop {
        let turned = {
            let mut core = lock(core);
            if !core.holds(clip) {
                return;
            }
            turn(&mut core)
        };
        if turned.is_news {
            (tell.page)();
        } else if turned.has_moved {
            (tell.head)();
        }
        tally.skipped += turned.late;
        if let Some(picture) = turned.picture {
            tally.skipped += u64::from(waiting.replace(picture).is_some());
        }
        if turned.is_resting {
            waiting = None;
            stage.let_go();
        }
        let Some(picture) = &waiting else {
            stage.rest(turned.next);
            continue;
        };
        if stage.wait(turned.next) != Rang::Slot {
            continue;
        }
        match stage.show(picture) {
            // The interface draws its place, or the picture itself.
            Ok(Projected::New) => (tell.page)(),
            Ok(Projected::Next) => {}
            Ok(Projected::NotYet) => {
                stage.rest(Some(AGAIN));
                continue;
            }
            Ok(Projected::Gone) => return,
            Err(why) => {
                tracing::warn!("player: a picture is not shown: {why}");
                stage.let_go();
                failures += 1;
                renew(core, clip, failures);
                waiting = None;
                continue;
            }
        }
        tally.shown += 1;
        waiting = None;
        failures = 0;
    }
}

/// How long the desktop gets that gave a slot and then did not take the picture, which its documentation
/// allows and no driver here does.
const AGAIN: Duration = Duration::from_millis(1);

/// How often in a row a clip's pictures fail before it does: a device that is lost is one, and the next
/// one shows.
const MOST_FAILURES: u32 = 3;

/// Has the clip's pictures decoded anew, or gives it up.
fn renew(core: &Mutex<Core>, clip: u64, failures: u32) {
    let mut core = lock(core);
    if !core.holds(clip) {
        return;
    }
    core.rest();
    if failures < MOST_FAILURES {
        core.come_back();
    } else {
        core.fail(FailReason::Decoder);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::thread::JoinHandle;

    use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};

    use super::*;
    use crate::audio::shared::Shared;
    use crate::decode::{Command, DecodeThread, Delivered, Role};
    use crate::player::{Marks, inbox, tests};
    use crate::rate::Rate;
    use crate::render::Colour;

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

        fn let_go(&mut self) {
            self.ask(Asked::LetGo);
        }
    }

    /// A paused clip of 3 s at 30 fps whose show thread runs on a [`Held`].
    struct Rig {
        clock: Arc<ManualClock>,
        core: Arc<Mutex<Core>>,
        commands: Receiver<Command>,
        asked: Receiver<Asked>,
        answers: Sender<Answer>,
        wakes: Arc<AtomicUsize>,
        moves: Arc<AtomicUsize>,
        thread: JoinHandle<()>,
    }

    impl Rig {
        fn new() -> Self {
            let zero = (Timestamp::from_hns(0), WallTime::from_unix_millis(0));
            let clock = Arc::new(ManualClock::new(zero.0, zero.1));
            let mut core = tests::player(&clock, &Arc::new(Shared::new(48_000)));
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
            Self { clock, core, commands, asked, answers, wakes, moves, thread }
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

        fn ring(&self, rang: Rang) {
            self.answers.send(Answer::Rang(rang)).expect("the thread waits");
        }

        fn shown(&self, shown: Result<Projected, String>) {
            self.answers.send(Answer::Shown(shown)).expect("the thread waits");
        }
    }

    #[test]
    fn a_picture_that_is_due_while_the_desktop_is_busy_replaces_the_one_that_waits() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        lock(&rig.core).set_rate(Rate::Forward2);
        rig.bring(0, Role::Play);
        rig.bring(1, Role::Play);
        rig.ring(Rang::Bell);
        rig.expect(&Asked::Wait);
        rig.clock.advance(TimeSpan::from_millis(17));
        rig.ring(Rang::Late);
        rig.expect(&Asked::Wait);
        rig.ring(Rang::Slot);
        rig.expect(&Asked::Show(1));
        rig.shown(Ok(Projected::New));
        // Nothing is queued: the decode thread rings with the next one, and the clip's end is the only
        // time that comes by itself.
        let to_the_end = (TimeSpan::from_secs(3) - TimeSpan::from_millis(34)).as_hns() / 2;
        let to_the_end = Duration::from_nanos(to_the_end.unsigned_abs() * 100);
        rig.expect(&Asked::Rest(Some(to_the_end)));
    }

    #[test]
    fn the_interface_hears_of_the_first_picture_and_then_only_of_the_marks_it_shows() {
        let rig = Rig::new();
        rig.expect(&Asked::Rest(None));
        {
            let mut core = lock(&rig.core);
            let ms = TimeSpan::from_millis;
            core.watch(Some(Marks { every: ms(100), at: vec![ms(60)], head: ms(40) }));
            core.set_rate(Rate::Forward2);
            core.look();
        }
        let heard: Vec<usize> = (0..6_usize)
            .map(|index| {
                rig.bring(index, Role::Play);
                rig.ring(Rang::Bell);
                rig.expect(&Asked::Wait);
                rig.ring(Rang::Slot);
                rig.expect(&Asked::Show(index));
                rig.shown(Ok(if index == 0 { Projected::New } else { Projected::Next }));
                let Ok(Asked::Rest(_)) = rig.asked.recv() else { unreachable!("it sleeps") };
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
        rig.expect(&Asked::Wait);
        rig.ring(Rang::Slot);
        rig.expect(&Asked::Show(0));
        rig.shown(Err("the device is gone".to_owned()));
        rig.expect(&Asked::LetGo);
        rig.ring(Rang::Bell);
        rig.expect(&Asked::Rest(None));
        let asked: Vec<Command> = rig.commands.try_iter().collect();
        assert!(
            matches!(asked[..], [Command::Rest, Command::Show { target: 0, exact: true, .. }]),
            "{} commands",
            asked.len()
        );
    }
}
