//! What the log says of the window, once a minute at most ([`Ledger`]): how many frames came late, what the
//! worst one waited for, and how long the clips that opened took to their first picture. Whoever says that
//! the app stutters can send it, and it tells our own waits from a PC that is busy.
//!
//! - **Late** is a frame the desktop took more than two pictures of the display after it was due: one at
//!   least went by without it. While the desktop takes none, for a display that is off, there are no late
//!   ones either (`Rang::Late` in `crate::window::open`). Neither is one that waited for the desktop below
//!   other windows (`crate::platform::edge::is_covered`): the desktop is slow with those, and nobody sees it.
//! - **Nothing to tell, no line:** a minute without a late frame and without a clip is forgotten.
//! - **Bound:** the times of [`MOST`] clips of each kind a line; more are counted only. **At rest** it holds
//!   what came since the last line, which the next one says.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::time::{Clock, TimeSpan, Timestamp};

use crate::film::Place;

/// Between two lines. Our own number: the log of a day of use stays readable.
const PAUSE: TimeSpan = TimeSpan::from_secs(60);
const MOST: usize = 256;

/// What a frame waits for, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Room for it on the desktop.
    Desktop,
    /// The app, which lays the page out.
    Page,
    /// The graphics device, which another thread holds.
    Device,
    Drawing,
    /// The desktop, which takes it.
    Showing,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Desktop => "the desktop's turn",
            Self::Page => "the page",
            Self::Device => "the graphics device",
            Self::Drawing => "the drawing",
            Self::Showing => "the desktop",
        })
    }
}

/// How the time of one frame went.
pub(crate) struct Story {
    clock: Arc<dyn Clock>,
    due: Timestamp,
    /// The end of the last step.
    at: Timestamp,
    steps: Vec<(Step, TimeSpan)>,
}

impl Story {
    /// Of a frame that begins now. It was due when it was `asked` for, but not before the display was ready
    /// for another one at `floor`; one nobody asked for is due now.
    pub(crate) fn begin(
        clock: &Arc<dyn Clock>,
        asked: Option<Timestamp>,
        floor: Option<Timestamp>,
    ) -> Self {
        let (clock, now) = (Arc::clone(clock), clock.now());
        let due = asked.map_or(now, |at| at.max(floor.unwrap_or(at)).min(now));
        let mut story = Self { at: due, due, clock, steps: Vec::with_capacity(8) };
        story.end(Step::Desktop);
        story
    }

    /// What went by since the last call was `step`.
    pub(crate) fn end(&mut self, step: Step) {
        let now = self.clock.now();
        self.steps.push((step, now - self.at));
        self.at = now;
    }

    fn whole(&self) -> TimeSpan {
        self.at - self.due
    }

    /// The step that took the longest, in all its parts.
    fn longest(&self) -> (Step, TimeSpan) {
        let of = |step| {
            let own = self.steps.iter().filter(|(own, _)| *own == step);
            (step, own.fold(TimeSpan::ZERO, |sum, (_, span)| sum + *span))
        };
        let steps = [Step::Desktop, Step::Page, Step::Device, Step::Drawing, Step::Showing];
        steps
            .map(of)
            .into_iter()
            .max_by_key(|(_, span)| *span)
            .unwrap_or((Step::Desktop, TimeSpan::ZERO))
    }
}

/// The clips that opened in one kind of player.
#[derive(Debug, Default)]
struct Clips {
    /// From the open to the picture.
    firsts: Vec<TimeSpan>,
    opened: u64,
    shown: u64,
    passed: u64,
}

#[derive(Debug)]
struct Worst {
    whole: TimeSpan,
    longest: (Step, TimeSpan),
}

/// What the next line says (module doc).
#[derive(Debug)]
pub(crate) struct Ledger {
    /// The end of the last line, or when it was asked for first.
    since: Option<Timestamp>,
    frames: u64,
    late: u64,
    worst: Option<Worst>,
    viewer: Clips,
    previews: Clips,
}

static LEDGER: Mutex<Ledger> = Mutex::new(Ledger::new());

/// The app's one.
pub(crate) fn with<T>(deed: impl FnOnce(&mut Ledger) -> T) -> T {
    // Whoever panicked left numbers, all of them whole.
    deed(&mut LEDGER.lock().unwrap_or_else(PoisonError::into_inner))
}

impl Ledger {
    const fn new() -> Self {
        const NONE: Clips = Clips { firsts: Vec::new(), opened: 0, shown: 0, passed: 0 };
        Self { since: None, frames: 0, late: 0, worst: None, viewer: NONE, previews: NONE }
    }

    /// The desktop took the frame of `story`, on a display that shows one each `period`. `is_covered` is
    /// asked about one that waited for the desktop.
    pub(crate) fn frame(
        &mut self,
        story: &Story,
        period: TimeSpan,
        is_covered: impl FnOnce() -> bool,
    ) {
        self.frames += 1;
        let (whole, longest) = (story.whole(), story.longest());
        if whole <= period + period || (longest.0 == Step::Desktop && is_covered()) {
            return;
        }
        self.late += 1;
        if self.worst.as_ref().is_none_or(|worst| worst.whole < whole) {
            self.worst = Some(Worst { whole, longest });
        }
    }

    #[cfg(test)]
    pub(crate) fn late(&self) -> u64 {
        self.late
    }

    /// A clip opened.
    pub(crate) fn opened(&mut self, place: Place) {
        self.clips(place).opened += 1;
    }

    /// Its first picture came, `after` that.
    pub(crate) fn first(&mut self, place: Place, after: TimeSpan) {
        let firsts = &mut self.clips(place).firsts;
        if firsts.len() < MOST {
            firsts.push(after);
        }
    }

    /// One closed that `shown` pictures of came and `passed` were left out.
    pub(crate) fn closed(&mut self, place: Place, shown: u64, passed: u64) {
        let clips = self.clips(place);
        clips.shown += shown;
        clips.passed += passed;
    }

    fn clips(&mut self, place: Place) -> &mut Clips {
        match place {
            Place::Below => &mut self.viewer,
            Place::Within => &mut self.previews,
        }
    }

    /// The line that is due at `now`, if one is (module doc).
    pub(crate) fn line(&mut self, now: Timestamp) -> Option<String> {
        let since = *self.since.get_or_insert(now);
        if now - since < PAUSE {
            return None;
        }
        let told = std::mem::replace(self, Self { since: Some(now), ..Self::new() });
        let is_news = told.late + told.viewer.opened + told.previews.opened > 0;
        is_news.then(|| Line { ledger: &told, span: now - since }.to_string())
    }
}

/// What `ledger` holds of the last `span`.
struct Line<'a> {
    ledger: &'a Ledger,
    span: TimeSpan,
}

impl fmt::Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Ledger { frames, late, worst, viewer, previews, .. } = self.ledger;
        write!(f, "in {} s {frames} frames, {late} late", self.span.as_millis() / 1000)?;
        if let Some(Worst { whole, longest: (step, part) }) = worst {
            let (whole, part) = (whole.as_millis(), part.as_millis());
            write!(f, ", the worst by {whole} ms: {part} ms for {step}")?;
        }
        for (name, clips) in [("clips", viewer), ("previews", previews)] {
            if clips.opened > 0 {
                write!(f, "; {} {name} opened{clips}", clips.opened)?;
            }
        }
        Ok(())
    }
}

/// Behind how many opened.
impl fmt::Display for Clips {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut firsts = self.firsts.clone();
        firsts.sort_unstable();
        if let (Some(middle), Some(worst)) = (firsts.get(firsts.len() / 2), firsts.last()) {
            write!(
                f,
                ", the first picture after {} ms, at worst {}",
                middle.as_millis(),
                worst.as_millis()
            )?;
        }
        write!(f, ", {} pictures, {} left out", self.shown, self.passed)
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::{ManualClock, WallTime};

    use super::*;

    const PERIOD: TimeSpan = TimeSpan::from_millis(6);

    fn clock() -> Arc<ManualClock> {
        Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)))
    }

    /// A frame whose steps take as many milliseconds.
    fn story(clock: &Arc<ManualClock>, desktop: i64, steps: &[(Step, i64)]) -> Story {
        let due = clock.now();
        clock.advance(TimeSpan::from_millis(desktop));
        let own: Arc<dyn Clock> = Arc::<ManualClock>::clone(clock);
        let mut story = Story::begin(&own, Some(due), None);
        for (step, span) in steps {
            clock.advance(TimeSpan::from_millis(*span));
            story.end(*step);
        }
        story
    }

    /// Regression: a frame Windows itself asked for behind a pause was late by the whole pause.
    #[test]
    fn a_frame_waits_from_when_it_was_asked_for_and_the_display_was_ready() {
        let at = |ms: i64| Timestamp::from_hns(ms * 10_000);
        let clock: Arc<dyn Clock> =
            Arc::new(ManualClock::new(at(30), WallTime::from_unix_millis(0)));
        for (asked, floor, waited) in [
            (Some(10), None, 20),
            (Some(10), Some(25), 5),
            (Some(10), Some(40), 0),
            (Some(26), Some(5), 4),
            (None, Some(5), 0),
        ] {
            let story = Story::begin(&clock, asked.map(at), floor.map(at));
            assert_eq!(story.whole(), TimeSpan::from_millis(waited), "{asked:?} {floor:?}");
        }
    }

    #[test]
    fn the_worst_frame_says_what_it_waited_for_in_all() {
        let (clock, mut ledger) = (clock(), Ledger::new());
        assert_eq!(ledger.line(clock.now()), None);
        for (desktop, steps) in [
            // As long as two pictures of the display: in time.
            (6, &[(Step::Page, 6)][..]),
            (3, &[(Step::Page, 20)]),
            (2, &[(Step::Page, 9), (Step::Device, 7), (Step::Drawing, 1), (Step::Device, 6)]),
        ] {
            ledger.frame(&story(&clock, desktop, steps), PERIOD, || false);
        }
        clock.advance(PAUSE);
        let line = ledger.line(clock.now()).expect("a minute is over");
        assert_eq!(
            line,
            "in 60 s 3 frames, 2 late, the worst by 25 ms: 13 ms for the graphics device"
        );
    }

    /// Regression: a window below others had half a second "for the desktop's turn" in the log.
    #[test]
    fn a_frame_that_waited_for_the_desktop_where_nobody_saw_it_is_not_late() {
        let (clock, mut ledger) = (clock(), Ledger::new());
        for (desktop, page, is_covered, late) in
            [(500, 1, true, 0), (500, 1, false, 1), (3, 500, true, 2)]
        {
            ledger.frame(&story(&clock, desktop, &[(Step::Page, page)]), PERIOD, || is_covered);
            assert_eq!(ledger.late(), late, "{desktop} ms, then {page} for the page");
        }
    }

    #[test]
    fn a_line_comes_once_a_minute_and_only_with_something_to_tell() {
        let (clock, mut ledger) = (clock(), Ledger::new());
        assert_eq!(ledger.line(clock.now()), None);
        for (place, firsts) in [(Place::Below, &[40, 900, 50][..]), (Place::Within, &[30])] {
            for first in firsts {
                ledger.opened(place);
                ledger.first(place, TimeSpan::from_millis(*first));
                ledger.closed(place, 100, 2);
            }
        }
        // Closed before its first picture.
        ledger.opened(Place::Within);
        clock.advance(PAUSE - TimeSpan::from_millis(1));
        assert_eq!(ledger.line(clock.now()), None);
        clock.advance(TimeSpan::from_millis(1));
        let clips = "; 3 clips opened, the first picture after 50 ms, at worst 900, 300 pictures, 6 left out";
        let previews = "; 2 previews opened, the first picture after 30 ms, at worst 30, 100 pictures, 2 left out";
        let line = format!("in 60 s 0 frames, 0 late{clips}{previews}");
        assert_eq!(ledger.line(clock.now()), Some(line));
        ledger.frame(&story(&clock, 1, &[]), PERIOD, || false);
        clock.advance(PAUSE);
        assert_eq!(ledger.line(clock.now()), None, "nothing was late");
    }
}
