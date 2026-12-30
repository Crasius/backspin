//! What the life of the window's device (`super::super::life`) does to the open window: it comes, goes,
//! is lost and made anew, or gives way to a picture of what it drew last.

use std::sync::Arc;
use std::time::Duration;

use bsp_model::time::Timestamp;

use super::{Open, Problem, Sight};
use crate::film;
use crate::platform::kept::{KeepError, Kept};
use crate::window::Event;
use crate::window::life::{Answer, Made, Make};
use crate::window::make::{self, Ahead, Outcome, Place};
use crate::window::screen::Screen;

/// A frame is due. A window that sleeps needs a device for it.
pub(super) fn wake_up(open: &mut Open) {
    if open.life.is_asleep() {
        come_back(open);
    }
}

/// Whether a window in sight gives its device back too, and not only a minimized one. Off for 0.8.0: the
/// tests hold it, and nobody has lived with it yet on displays of different scale, rate and range.
const SLEEPS_IN_SIGHT: bool = cfg!(test);

/// Nothing is due: from now on nobody needs the device, unless the window has the focus.
pub(super) fn doze(open: &mut Open, now: Timestamp) {
    if open.calm.rests(now) {
        open.tell_log();
        if open.screen.as_mut().is_some_and(Screen::settle) {
            open.due.ask(Duration::ZERO);
        }
    }
    if !SLEEPS_IN_SIGHT || open.window.has_focus() {
        open.life.needed();
    } else if open.life.spare(now) {
        open.counts = counts(open);
    }
}

pub(super) fn counts(open: &Open) -> Option<Vec<u32>> {
    open.screen.as_ref()?.counts().ok()
}

/// The device goes, once the picture with the `number` stands in its place.
pub(super) fn fall_asleep(open: &mut Open, number: u64) {
    // A video may have gone on without a frame of the page.
    let is_still = open.counts.is_some() && counts(open) == open.counts;
    match &open.screen {
        Some(_) if open.sight == Sight::There && !is_still => open.life.needed(),
        Some(screen) => {
            let tell = Arc::clone(&open.tell);
            let last = screen.last(open.handle);
            make::keep(number, last, move |number, kept| tell(Event::Kept(number, kept)));
        }
        None if open.life.kept(number, false) => let_go(open),
        None => {}
    }
}

/// The making of a picture to stand in for the device ended.
pub(crate) fn keep(open: &mut Open, number: u64, kept: Result<Box<Kept>, KeepError>) {
    let kept = kept.inspect_err(|why| tracing::warn!("no picture of the window: {why}")).ok();
    if open.life.kept(number, kept.is_some()) {
        if let Some(kept) = kept {
            open.cover.put(kept);
        }
        let_go(open);
        tracing::info!("the window sleeps without its device");
    }
}

pub(super) fn look(open: &mut Open) {
    if let Some(wanted) = open.life.look() {
        make(open, wanted);
    }
}

/// The window is asked to come back: its device is made while Windows still prepares it.
pub(crate) fn come_back(open: &mut Open) {
    if let Some(wanted) = open.life.come_back() {
        make(open, wanted);
    }
}

pub(super) fn make(open: &mut Open, wanted: Make) {
    let ahead = std::mem::replace(&mut open.ahead, Ahead::none());
    let place = Place { display: open.display, has: open.screen.as_ref().map(Screen::luid) };
    let tell = Arc::clone(&open.tell);
    make::start(wanted, place, ahead, move |number, end| tell(Event::Made(number, end)));
}

/// The making of a device ended.
pub(crate) fn take(open: &mut Open, number: u64, outcome: Outcome) -> Result<(), Problem> {
    let (made, drawer, why) = match outcome {
        Ok(Some(drawer)) => (Made::Device, Some(drawer), String::new()),
        Ok(None) => (Made::Same, None, String::new()),
        Err(why) => {
            tracing::warn!("no device for the window: {why}");
            (Made::Failed, None, why.to_string())
        }
    };
    let answer = open.life.answer(number, made);
    let Some(drawer) = drawer.filter(|_| answer == Answer::Take) else {
        return go_on(open, answer, &why);
    };
    // The window takes one tree at a time.
    open.is_missing_pictures |= open.screen.take().is_some();
    open.held = None;
    match Screen::new(*drawer, open.handle, open.size()) {
        Ok(screen) => {
            tracing::info!(card = ?screen.info(), "the window has its device");
            open.screen = Some(screen);
            open.show_first()
        }
        Err(why) => lose(open, &why),
    }
}

/// The device is gone, or fails, which is met the same way.
pub(crate) fn lose(open: &mut Open, why: &impl std::fmt::Display) -> Result<(), Problem> {
    tracing::warn!("the window lost its device: {why}");
    let_go(open);
    // The window shows nothing, or no longer what it is.
    open.due.ask(Duration::ZERO);
    let answer = open.life.lost(open.clock.now());
    go_on(open, answer, &why.to_string())
}

pub(super) fn go_on(open: &mut Open, answer: Answer, why: &str) -> Result<(), Problem> {
    match answer {
        Answer::Make(wanted) => make(open, wanted),
        Answer::Take | Answer::Leave => {}
        Answer::End => return Err(Problem::Drawing(why.to_owned())),
    }
    Ok(())
}

/// Lets go of the device and of every picture on it.
pub(super) fn let_go(open: &mut Open) {
    open.screen = None;
    open.held = None;
    open.moving = None;
    film::spare::forget();
    // Now for the memory they hold, and once more before the next frame for what is made until
    // then.
    open.page.forget();
    open.is_missing_pictures = true;
}
