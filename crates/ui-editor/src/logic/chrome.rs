//! The full-screen player's chrome (the title row, the filmstrip and the control row over the
//! picture) and the end card's countdown, as pure functions of what the stage saw.
//!
//! - **Showing.** Any pointer move over the stage shows the chrome; entering full screen counts
//!   as one. While the clip plays it hides [`REST`] after the pointer's last move. It stays while
//!   the clip is paused, while the pointer is over the title row or the dock, while a popup, the
//!   menu or a preview is open, during a drag, in Trim and while the end card shows ([`Holds`]).
//! - **Keys never bring it back.** A hidden chrome shows again only on a pointer move: a key that
//!   pauses the clip leaves it hidden and answers with its feedback pill instead.
//! - **A clip switch** in full screen shows the title row alone for [`TITLE_STANDS`], so the user
//!   reads which clip opened; a chrome that shows stays as it is.
//! - **Waking.** The chrome changes on its own only when its rest runs out or the title row's
//!   time is up; [`Chrome::wake`] names that moment, so the stage asks for one frame then and none
//!   before (UR-03).
//!
//! The end card's countdown ([`Countdown`]) opens the next clip [`COUNTDOWN`] after the clip
//! ended, unless something stopped it.

use bsp_i18n::t;

/// How long the chrome stays after the pointer's last move while the clip plays (s1 on the
/// canvas: 2.5 s).
pub const REST: f64 = 2.5;
/// How long the title row stands alone after a clip switch (2 s).
pub const TITLE_STANDS: f64 = 2.0;
/// How long the end card counts down to the next clip (5 s).
pub const COUNTDOWN: f64 = 5.0;

/// What of the chrome shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    /// Only the picture and the rest line.
    #[default]
    Hidden,
    /// The title row alone, after a clip switch.
    TitleOnly,
    /// The title row, the filmstrip and the control row.
    All,
}

/// What keeps a shown chrome from hiding (module doc, Showing).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each is one reason the chrome stays")]
pub struct Holds {
    pub is_over: bool,
    pub is_open: bool,
    pub is_dragging: bool,
    pub is_trim: bool,
    pub has_ended: bool,
}

impl Holds {
    fn any(self) -> bool {
        let Self { is_over, is_open, is_dragging, is_trim, has_ended } = self;
        is_over || is_open || is_dragging || is_trim || has_ended
    }
}

/// What the stage saw this frame, in input time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub now: f64,
    /// The pointer moved over the stage this frame (or full screen was entered).
    pub moved: bool,
    /// When the pointer last moved over the stage.
    pub moved_at: f64,
    /// When the last clip switch in full screen opened a clip.
    pub switched_at: Option<f64>,
    pub is_playing: bool,
    pub holds: Holds,
}

/// The chrome of one frame and when it next changes on its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chrome {
    pub shown: Shown,
    /// The input time of the next change without input, if one is due.
    pub wake: Option<f64>,
}

/// The chrome after `was`, given what the stage `seen` (module doc).
pub fn chrome(was: Shown, seen: &Seen) -> Chrome {
    let shows_all = seen.moved || was == Shown::All;
    if shows_all {
        if !seen.is_playing || seen.holds.any() {
            return Chrome { shown: Shown::All, wake: None };
        }
        let hides_at = seen.moved_at + REST;
        if seen.now < hides_at {
            return Chrome { shown: Shown::All, wake: Some(hides_at) };
        }
    }
    title_only(seen)
}

/// The title row alone while a switch's time stands, else nothing.
fn title_only(seen: &Seen) -> Chrome {
    match seen.switched_at.map(|at| at + TITLE_STANDS) {
        Some(ends) if seen.now < ends => Chrome { shown: Shown::TitleOnly, wake: Some(ends) },
        _ => Chrome::default(),
    }
}

/// The end card's countdown to the next clip, from the input time the clip ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Countdown {
    pub started: f64,
}

impl Countdown {
    /// The seconds left at `now`, 0 once it ran out.
    pub fn left(self, now: f64) -> f64 {
        (self.started + COUNTDOWN - now).max(0.0)
    }

    /// How much of the countdown ran at `now`, 0 to 1: the bar at the foot of the next clip's
    /// frame.
    pub fn fraction(self, now: f64) -> f32 {
        ui_theme::narrow((1.0 - self.left(now) / COUNTDOWN).clamp(0.0, 1.0))
    }

    /// Whether it ran out at `now`: the next clip opens.
    pub fn is_done(self, now: f64) -> bool {
        self.left(now) <= 0.0
    }

    /// The words on the next clip's frame: "Next in 4", the whole seconds left rounded up and
    /// never below one.
    pub fn words(self, now: f64) -> &'static str {
        let words = [
            t!("full.next_in.one"),
            t!("full.next_in.two"),
            t!("full.next_in.three"),
            t!("full.next_in.four"),
            t!("full.next_in.five"),
        ];
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to the countdown's five seconds"
        )]
        let whole = self.left(now).ceil().clamp(1.0, COUNTDOWN) as usize;
        words[whole - 1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(now: f64, moved_at: f64) -> Seen {
        Seen { now, moved: false, moved_at, switched_at: None, is_playing: true, ..Seen::default() }
    }

    #[test]
    fn a_pointer_move_shows_the_chrome_and_a_rest_while_playing_hides_it() {
        let moved = Seen { moved: true, ..playing(10.0, 10.0) };
        assert_eq!(chrome(Shown::Hidden, &moved), Chrome { shown: Shown::All, wake: Some(12.5) });
        let resting = playing(12.4, 10.0);
        assert_eq!(chrome(Shown::All, &resting).shown, Shown::All);
        let rested = playing(12.5, 10.0);
        assert_eq!(chrome(Shown::All, &rested), Chrome { shown: Shown::Hidden, wake: None });
    }

    #[test]
    fn it_stays_while_paused_over_the_chrome_with_a_popup_in_a_drag_in_trim_and_at_the_end() {
        let paused = Seen { is_playing: false, ..playing(60.0, 10.0) };
        assert_eq!(chrome(Shown::All, &paused), Chrome { shown: Shown::All, wake: None });
        let holds = [
            Holds { is_over: true, ..Holds::default() },
            Holds { is_open: true, ..Holds::default() },
            Holds { is_dragging: true, ..Holds::default() },
            Holds { is_trim: true, ..Holds::default() },
            Holds { has_ended: true, ..Holds::default() },
        ];
        for held in holds {
            let seen = Seen { holds: held, ..playing(60.0, 10.0) };
            assert_eq!(chrome(Shown::All, &seen).shown, Shown::All, "{held:?}");
        }
    }

    #[test]
    fn keys_never_bring_a_hidden_chrome_back() {
        // Space paused the clip while the chrome was hidden: no move, so it stays hidden.
        let paused = Seen { is_playing: false, ..playing(60.0, 10.0) };
        assert_eq!(chrome(Shown::Hidden, &paused), Chrome::default());
        let held = Seen { holds: Holds { is_trim: true, ..Holds::default() }, ..paused };
        assert_eq!(chrome(Shown::Hidden, &held).shown, Shown::Hidden, "E while hidden");
    }

    #[test]
    fn a_clip_switch_shows_the_title_row_alone_for_two_seconds() {
        let switched = Seen { switched_at: Some(20.0), ..playing(20.5, 10.0) };
        assert_eq!(
            chrome(Shown::Hidden, &switched),
            Chrome { shown: Shown::TitleOnly, wake: Some(22.0) }
        );
        let later = Seen { now: 22.0, ..switched };
        assert_eq!(chrome(Shown::TitleOnly, &later).shown, Shown::Hidden);
        let moved = Seen { moved: true, moved_at: 20.5, ..switched };
        assert_eq!(chrome(Shown::TitleOnly, &moved).shown, Shown::All, "a move shows it all");
    }

    #[test]
    fn the_countdown_counts_whole_seconds_up_and_fills_its_bar() {
        let countdown = Countdown { started: 100.0 };
        assert_eq!(countdown.words(100.0), "Next in 5");
        assert_eq!(countdown.words(101.2), "Next in 4");
        assert_eq!(countdown.words(104.99), "Next in 1");
        assert_eq!(countdown.words(105.0), "Next in 1", "never below one");
        assert!((countdown.fraction(101.0) - 0.2).abs() < 1e-6);
        assert!(!countdown.is_done(104.9));
        assert!(countdown.is_done(105.0));
        assert_eq!(countdown.fraction(200.0), 1.0);
    }
}
