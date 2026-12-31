//! A video over the clip that plays ([`Beside`]): a thread that has the picture of the clip's moment on the
//! screen, as an export would show it there.
//!
//! - **The clip leads.** The film has no clock and no sound of its own. Its thread asks the clip's player where
//!   it is ([`course`]): by the clock while it plays, by the picture on the screen while it stands. So
//!   a scrub shows the clip's picture first and the film's of the same moment after it.
//! - **What wakes it** is the time of its own next picture, or the clip taking another course: another pace, a
//!   jump, another picture while it stands, a rest, its end ([`tell`]).
//! - **What to do next** says `follower`, one sample or one picture at a time, asked anew after each. So
//!   nothing that was meant for the time before a jump is ever shown after it.
//! - **It never holds the player** but for the question where it is and the word that a picture comes, and
//!   never waits for another thread.
//! - **The playhead goes along.** The window draws it with each picture of the film, so the player hears of
//!   each and of when the next one comes ([`draw_playhead`]; `super::turn`, The playhead).
//! - **Closing** joins nothing: the thread finds that the clip or its [`Beside`] is gone and ends, with its
//!   file, its decoder and its pictures.

mod follower;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use bsp_model::time::TimeSpan;
use ui_shell::film::Bell;
use ui_shell::over::{Laid, Over, Picture};

use self::follower::{Follower, Next, Source};
use super::core::Core;
use super::rest::Rest;
use super::{lock, turn};
use crate::clock::span_to_duration;
use crate::decode::Wake;
use crate::decode::reel::{Reel, Shot};
use crate::state::{FailReason, PlayerState};

/// Which video lies over a clip, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Film {
    pub file: PathBuf,
    /// The clip's time at which the video begins, which may lie before the clip.
    pub start: TimeSpan,
    /// The clip's times from which on and before which it shows; the whole clip without.
    pub shown: Option<[TimeSpan; 2]>,
}

/// Where the clip is and where it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Course {
    /// The clip's time (module doc, The clip leads).
    at: TimeSpan,
    /// How fast it goes on, in percent of real time: 0 stands, less goes backward.
    pace: i64,
    /// Another number after every jump.
    jump: u64,
    /// The clip shows no picture: it is not open yet, it failed, or its pictures went with their device.
    is_dark: bool,
    /// Nobody sees the window.
    is_unseen: bool,
}

impl Course {
    /// How long until the clip is at `then`; none when it never comes there by itself.
    fn until(&self, then: TimeSpan) -> Option<Duration> {
        let way = (then - self.at).as_hns();
        if self.pace == 0 || way.signum() == -self.pace.signum() {
            return None;
        }
        // Not a moment before it.
        let hns = (u128::from(way.unsigned_abs()) * 100).div_ceil(self.pace.unsigned_abs().into());
        Some(span_to_duration(TimeSpan::from_hns(i64::try_from(hns).unwrap_or(i64::MAX))))
    }
}

/// Whoever follows the clip of a player: as many as films lie over it, and those that left since they were
/// told the last time.
#[derive(Default)]
pub(super) struct Followers {
    bells: Vec<Weak<dyn Fn() + Send + Sync>>,
    /// The course they heard of: where the clip stands, none while it plays, and the rest of it.
    told: Option<(Option<TimeSpan>, Course)>,
}

/// Where the clip of `core` is and where it goes.
fn course(core: &Core) -> Course {
    let is_playing = core.state == PlayerState::Playing;
    let pace = i64::from(core.speed.percent()) * core.rate.times();
    let standing = core.shown().filter(|_| !is_playing).map(|shown| shown.at);
    let has_pictures =
        matches!(core.state, PlayerState::Ready | PlayerState::Playing | PlayerState::Ended);
    Course {
        at: standing.unwrap_or_else(|| core.position()),
        pace: if is_playing && !core.waits_for_picture() { pace } else { 0 },
        jump: core.jumps,
        is_dark: core.rest == Rest::Gone || !has_pictures,
        is_unseen: core.is_unseen,
    }
}

/// Has `bell` rung whenever the clip of `core` takes another course, until it closes or the bell is gone.
fn follow(core: &mut Core, bell: &Wake) {
    core.followers.bells.push(Arc::downgrade(bell));
}

/// Wakes whoever follows the clip of `core` when it takes another course than they heard of.
pub(super) fn tell(core: &mut Core) {
    if core.followers.bells.is_empty() {
        return;
    }
    let course = course(core);
    // While it plays the time goes on by itself.
    let standing = (course.pace == 0).then_some(course.at);
    let now = (standing, Course { at: TimeSpan::ZERO, ..course });
    if core.followers.told.replace(now) != Some(now) {
        core.followers.bells.retain(|bell| bell.upgrade().map(|bell| bell()).is_some());
    }
}

/// The window is about to draw a film's picture and the playhead of `core` with it; the film's next one comes
/// when the clip is at `next`.
fn draw_playhead(core: &mut Core, next: Option<TimeSpan>) {
    let head = turn::head(core);
    core.news.draw_with_film(head, next);
}

/// The clip of `core` closed: nobody follows it any more.
pub(super) fn part(core: &mut Core) {
    draw_playhead(core, None);
    let Followers { bells, .. } = std::mem::take(&mut core.followers);
    bells.iter().filter_map(Weak::upgrade).for_each(|bell| bell());
}

/// A video over the clip of a player, until this drops or the clip closes (module doc).
pub struct Beside {
    over: Over,
    shared: Arc<Shared>,
    /// The player has it only as long as this is there.
    wake: Wake,
}

#[derive(Default)]
struct Shared {
    is_over: AtomicBool,
    failure: Mutex<Option<FailReason>>,
}

impl Shared {
    fn set_failure(&self, why: Option<FailReason>) {
        *self.failure.lock().unwrap_or_else(PoisonError::into_inner) = why;
    }
}

impl Beside {
    /// Its picture, for the page to show at its place.
    pub fn over(&self) -> &Over {
        &self.over
    }

    /// Why it does not show although it should; none again with its next picture.
    pub fn failure(&self) -> Option<FailReason> {
        *self.shared.failure.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        self.shared.is_over.store(true, Ordering::Release);
        (self.wake)();
    }
}

/// [`super::Player::lay`].
pub(super) fn lay(core: &Arc<Mutex<Core>>, film: Film) -> io::Result<Beside> {
    let bell = Arc::new(Bell::new().map_err(io::Error::other)?);
    let wake: Wake = {
        let bell = Arc::clone(&bell);
        Arc::new(move || bell.ring())
    };
    let beside = Beside { over: Over::new(), shared: Arc::default(), wake };
    let (clip, page) = {
        let mut core = lock(core);
        follow(&mut core, &beside.wake);
        let (whole, moving) = (Arc::clone(&core.env.wake), Arc::clone(&core.env.redraw));
        (core.clip_number(), Page { over: beside.over.clone(), whole, moving })
    };
    let (core, shared) = (Arc::clone(core), Arc::clone(&beside.shared));
    let run = move || run((&core, clip), &film, &page, (&shared, &bell));
    let _runs_until_the_clip_closes =
        std::thread::Builder::new().name("player-film".to_owned()).spawn(run)?;
    Ok(beside)
}

/// Where the pictures go.
trait Screen {
    fn show(&self, shot: Shot);
    fn clear(&self);
    /// The film does not show, for a reason the page can say.
    fn fail(&self);
}

/// The film's place in the page.
struct Page {
    over: Over,
    /// Has the page drawn, or only what moves on it.
    whole: Wake,
    moving: Wake,
}

impl Screen for Page {
    fn show(&self, (lease, colour): Shot) {
        match self.over.lay(Picture::Video(lease, colour)) {
            Laid::New => (self.whole)(),
            Laid::Next => (self.moving)(),
        }
    }

    fn clear(&self) {
        if self.over.clear() {
            (self.whole)();
        }
    }

    fn fail(&self) {
        self.over.clear();
        (self.whole)();
    }
}

fn run(
    (core, clip): (&Mutex<Core>, u64),
    film: &Film,
    screen: &impl Screen,
    (shared, bell): (&Shared, &Bell),
) {
    let fail = |why| {
        tracing::warn!(?why, "player: a video over the clip does not show");
        shared.set_failure(Some(why));
        screen.fail();
    };
    let mut follower = match Reel::open(&film.file) {
        Ok(reel) => Follower::new(reel, film.start, film.shown),
        Err(why) => return fail(why),
    };
    while !shared.is_over.load(Ordering::Acquire) {
        let course = {
            let core = lock(core);
            core.holds(clip).then(|| course(&core))
        };
        let Some(course) = course else { break };
        match follower.turn(&course) {
            Next::Show(shot) => {
                shared.set_failure(None);
                {
                    // Before the window hears of the picture: it draws the playhead where that is then.
                    let mut core = lock(core);
                    if core.holds(clip) {
                        draw_playhead(&mut core, follower.next_at(&course));
                    }
                }
                screen.show(shot);
            }
            Next::Clear => screen.clear(),
            Next::Fail(why) => fail(why),
            Next::Again => {}
            Next::Rest(most) => bell.rest(most),
        }
    }
    screen.clear();
}

impl Source for Reel {
    type Shot = Shot;

    fn shown_at(&self, at: TimeSpan) -> Option<usize> {
        Self::shown_at(self, at)
    }

    fn lasts(&self, index: usize) -> (TimeSpan, TimeSpan) {
        Self::lasts(self, index)
    }

    fn runs(&self) -> (TimeSpan, TimeSpan) {
        Self::runs(self)
    }

    fn keyframe(&self, index: usize) -> Option<usize> {
        Self::keyframe(self, index)
    }

    fn step(&mut self, target: usize) -> Result<Option<Shot>, FailReason> {
        Self::step(self, target)
    }

    fn rest(&mut self) {
        Self::rest(self);
    }
}

#[cfg(test)]
mod tests;
