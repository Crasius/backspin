//! Whether the window has its graphics device, and what becomes of it ([`Life`]): made, lost, given
//! back while nobody sees the window, made again, changed for another card. One state machine for all
//! of it, without a device and without a thread, so every order of events can be played in a test.
//!
//! - **A device is made on a thread of its own** (`super::make`): the driver takes a quarter of a
//!   second for it. Each make has a number; an answer with an older one came too late and is dropped,
//!   so a window that was minimized, restored and closed meanwhile never gets a device it no longer
//!   waits for.
//! - **Lost** (the driver was updated or reset, the card taken out): made anew. A card that is lost
//!   [`MOST_LOSSES`] times within [`LOSSES_WITHIN`] cannot draw the window, and Windows' software
//!   renderer does, until the displays change or the window comes back. When that is lost as often,
//!   nothing can draw the window.
//! - **Given back.** A window minimized for [`GRACE`] lets go of the device with everything on it:
//!   tens of MB, dozens of the driver's threads and its wake-ups. The interval counts from the last
//!   time it was minimized, whatever was before.
//! - **Another display** may hang on another card. The window looks for it beside the device it draws
//!   with and changes when the new one is ready.

use bsp_model::time::{TimeSpan, Timestamp};

/// How long the window is minimized before it gives its device back. A window that comes back after
/// that stands empty for the time its new device takes (187 to 306 ms here on a busy PC, median 224;
/// 4 ms with the device it kept: `super::os_bound::measure_tests`), so one that is only out of the way for a moment
/// keeps it.
pub(crate) const GRACE: TimeSpan = TimeSpan::from_secs(30);
const MOST_LOSSES: usize = 3;
const LOSSES_WITHIN: TimeSpan = TimeSpan::from_secs(60);

/// What draws a device's pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// The card the window's display hangs on.
    Card,
    /// Windows' software renderer.
    Software,
}

/// A device to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Make {
    pub(crate) number: u64,
    pub(crate) by: By,
}

/// What becomes of the answer to a [`Make`], or of the loss of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// The window draws with it from now on.
    Take,
    /// Nothing: it came too late, the device the window has is the right one, or nobody sees the
    /// window.
    Leave,
    /// Make this one.
    Make(Make),
    /// Nothing can draw the window.
    End,
}

/// How a make ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Made {
    Device,
    /// The display hangs on the card the window draws with already.
    Same,
    Failed,
}

#[derive(Debug, Default)]
pub(crate) struct Life {
    has_device: bool,
    waits_for: Option<Make>,
    last_number: u64,
    hidden_since: Option<Timestamp>,
    /// When a device was lost, the latest last.
    losses: Vec<Timestamp>,
}

impl Life {
    /// The window's first device.
    pub(crate) fn open(&mut self) -> Make {
        self.make(By::Card)
    }

    pub(crate) fn answer(&mut self, number: u64, made: Made) -> Answer {
        let Some(asked) = self.waits_for.take_if(|asked| asked.number == number) else {
            return Answer::Leave;
        };
        match (made, asked.by) {
            (Made::Device, _) => {
                self.has_device = true;
                Answer::Take
            }
            (Made::Same, _) => Answer::Leave,
            // The device the window has still draws.
            (Made::Failed, _) if self.has_device => Answer::Leave,
            (Made::Failed, By::Card) => Answer::Make(self.make(By::Software)),
            (Made::Failed, By::Software) => Answer::End,
        }
    }

    /// The device is gone or fails.
    pub(crate) fn lost(&mut self, now: Timestamp) -> Answer {
        self.has_device = false;
        self.waits_for = None;
        self.losses.retain(|at| now - *at < LOSSES_WITHIN);
        self.losses.push(now);
        match self.losses.len() {
            _ if self.hidden_since.is_some() => Answer::Leave,
            few if few < MOST_LOSSES => Answer::Make(self.make(By::Card)),
            many if many < 2 * MOST_LOSSES => Answer::Make(self.make(By::Software)),
            _ => Answer::End,
        }
    }

    /// The window is minimized.
    pub(crate) fn hide(&mut self, now: Timestamp) {
        self.hidden_since.get_or_insert(now);
    }

    /// The window comes back. The device it needs, unless it has one or waits for one.
    pub(crate) fn come_back(&mut self) -> Option<Make> {
        self.hidden_since = None;
        let needs_one = !self.has_device && self.waits_for.is_none();
        needs_one.then(|| self.make(By::Card))
    }

    /// When the device is given back if the window stays minimized.
    pub(crate) fn gives_back_at(&self) -> Option<Timestamp> {
        let since = self.hidden_since.filter(|_| self.has_device || self.waits_for.is_some());
        since.map(|since| since + GRACE)
    }

    /// Whether the device goes now.
    pub(crate) fn give_back(&mut self, now: Timestamp) -> bool {
        let is_time = self.gives_back_at().is_some_and(|at| at <= now);
        if is_time {
            self.has_device = false;
            self.waits_for = None;
        }
        is_time
    }

    /// The window stands on another display, or the displays or cards changed. The make that looks for
    /// the right card, unless there will be one anyway.
    pub(crate) fn look(&mut self) -> Option<Make> {
        // A make under way may look at the display before the change.
        let needs_look = self.has_device || self.waits_for.is_some();
        needs_look.then(|| self.make(By::Card))
    }

    fn make(&mut self, by: By) -> Make {
        self.last_number += 1;
        let make = Make { number: self.last_number, by };
        self.waits_for = Some(make);
        make
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_hns(0) + TimeSpan::from_secs(seconds)
    }

    fn with_device() -> Life {
        let mut life = Life::default();
        let first = life.open();
        assert_eq!(life.answer(first.number, Made::Device), Answer::Take);
        life
    }

    /// What draws after a loss at `second`.
    fn lose(life: &mut Life, second: i64) -> Make {
        match life.lost(at(second)) {
            Answer::Make(make) => make,
            other => unreachable!("a device for the window in sight, not {other:?}"),
        }
    }

    #[test]
    fn a_card_that_gives_no_device_leaves_the_window_to_windows_own_renderer() {
        let mut life = Life::default();
        let card = life.open();
        let Answer::Make(software) = life.answer(card.number, Made::Failed) else {
            unreachable!("another try")
        };
        assert_eq!(software.by, By::Software);
        assert_eq!(life.answer(software.number, Made::Failed), Answer::End);
    }

    #[test]
    fn an_answer_nobody_waits_for_any_more_is_dropped() {
        let mut life = with_device();
        let (first, second) = (lose(&mut life, 1), lose(&mut life, 2));
        assert_eq!(life.answer(first.number, Made::Device), Answer::Leave);
        assert_eq!(life.answer(second.number, Made::Device), Answer::Take);
        assert_eq!(life.answer(second.number, Made::Device), Answer::Leave, "once is enough");
    }

    /// The first interval's timer must release neither the device of the window in sight nor that of
    /// the second interval.
    #[test]
    fn each_time_the_window_is_minimized_the_grace_begins_anew() {
        let mut life = with_device();
        life.hide(at(0));
        life.hide(at(3));
        let first = at(0) + GRACE;
        assert_eq!(life.gives_back_at(), Some(first), "still minimized since the first time");
        assert_eq!(life.come_back(), None, "it kept its device");
        assert!(!life.give_back(first));
        life.hide(at(4));
        assert!(!life.give_back(first));
        assert!(life.give_back(at(4) + GRACE));
        assert_eq!(life.gives_back_at(), None, "there is nothing left to give");
        let again = life.come_back().expect("a device for the window in sight");
        assert_eq!(life.come_back(), None, "one is on its way");
        assert_eq!(life.answer(again.number, Made::Device), Answer::Take);
    }

    #[test]
    fn a_device_that_arrives_after_the_window_gave_up_on_it_is_dropped() {
        let mut life = Life::default();
        let first = life.open();
        life.hide(at(0));
        assert!(life.give_back(at(0) + GRACE));
        assert_eq!(life.answer(first.number, Made::Device), Answer::Leave);
        assert!(life.come_back().is_some_and(|make| make.number > first.number));
    }

    #[test]
    fn a_device_lost_while_nobody_sees_the_window_is_made_when_it_comes_back() {
        let mut life = with_device();
        life.hide(at(0));
        assert_eq!(life.lost(at(1)), Answer::Leave);
        assert_eq!(life.gives_back_at(), None);
        assert!(life.come_back().is_some());
    }

    #[test]
    fn a_card_lost_again_and_again_no_longer_draws_the_window() {
        let by = |losses: &[i64]| {
            let mut life = with_device();
            losses.iter().map(|second| lose(&mut life, *second).by).collect::<Vec<_>>()
        };
        assert_eq!(by(&[0, 20, 59]), [By::Card, By::Card, By::Software]);
        assert_eq!(by(&[0, 20, 60, 70]), [By::Card, By::Card, By::Card, By::Software]);
        assert_eq!(by(&[0, 100, 200, 300]), [By::Card; 4], "once in a while is a driver's update");
        let mut life = with_device();
        for second in 0..5 {
            lose(&mut life, second);
        }
        assert_eq!(life.lost(at(5)), Answer::End, "neither can Windows' own renderer");
    }

    #[test]
    fn a_window_looks_for_its_card_beside_the_device_it_draws_with() {
        let mut life = with_device();
        for (made, expected) in [
            (Made::Same, Answer::Leave),
            (Made::Failed, Answer::Leave),
            (Made::Device, Answer::Take),
        ] {
            let look = life.look().expect("the window has a device");
            assert_eq!(life.answer(look.number, made), expected, "{made:?}");
        }
        life.hide(at(0));
        assert!(life.give_back(at(0) + GRACE));
        assert_eq!(life.look(), None, "a window that comes back looks anyway");
    }
}
