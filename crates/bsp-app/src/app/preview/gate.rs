//! When the preview of a clip only on a copy may play ([`Gate`]): only while it will not stop for
//! its bytes (frames play only once enough is buffered that the clip does not stall again). The
//! gate reads what the copy's add-on holds (the stream's held map, `ui_editor::Buffered`) through
//! the player's map of the clip's time to its bytes (`ui_player::ByteTimes::bytes_of`), and says
//! whether the play holds, how far the wait came and which bytes the wait needs ([`Look`]).
//!
//! # The rule (all numbers our own)
//! A play starts, and goes on after a wait, once the copy holds from its position on:
//! - **the rest of the piece**, when that is at most [`WHOLE`] seconds: a highlight piece is
//!   2.5 s, so it is held whole before its first frame plays and cannot stop;
//! - of a longer piece (the whole clip under "Whole clip") **[`HEAD`] seconds**, when the line
//!   brought the copy at least [`OUTRUNS`] times as fast as the clip plays there, or no wait
//!   has measured it yet: the stream's own read-ahead then stays ahead of the play;
//! - of a longer piece on a slower line **[`RESERVE`] seconds** or its rest, whichever is less:
//!   the stream reads only a little ahead of a play, so a line slower than the clip is caught
//!   up with however much is held, and the reserve is how long it then plays in one go.
//!
//! A play that runs holds when less than [`LOW`] seconds of its piece are held ahead of it (a
//! block the cache dropped, a slow line under a long piece), and waits for the same marks
//! again: the picture stands still under its sign and never plays a few frames at a time.
//!
//! "Held" counts whole groups of pictures: from the keyframe the position decodes from to the
//! first keyframe after the stretch, in one held part of the file.
//!
//! # The pace
//! While it waits the gate measures how fast the held part grows against how fast the clip
//! plays through those bytes, once [`MEASURE`] seconds of the wait have passed; the last
//! measure stands for the clip's later waits.

use ui_player::ByteTimes;

/// Seconds of a piece's rest that are held whole before it plays (module doc, The rule).
pub(super) const WHOLE: f64 = 10.0;
/// Seconds held ahead at which a longer piece plays on a line that outruns it.
pub(super) const HEAD: f64 = 2.0;
/// Seconds held ahead at which a longer piece plays on a slower line.
pub(super) const RESERVE: f64 = 30.0;
/// Seconds held ahead below which a running play holds.
pub(super) const LOW: f64 = 0.3;
/// How many times the clip's pace the line must bring for [`HEAD`] to be enough.
pub(super) const OUTRUNS: f64 = 1.25;
/// Seconds of a wait before its pace counts.
const MEASURE: f64 = 0.25;
/// Shares of the file two edges may differ by and still meet (a few hundred bytes of a clip
/// of hundreds of megabytes: the shares are `f32`).
const MEET: f32 = 1e-6;

/// Where the play stands, in seconds of the clip.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    pub at: f64,
    /// The end of the piece that plays.
    pub end: f64,
    /// The clip's length.
    pub length: f64,
}

/// What the gate says of one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    /// The play waits for the copy.
    pub hold: bool,
    /// How much of what the wait needs is held, from 0 to 1.
    pub held: f32,
    /// The shares of the file's bytes the wait needs, for whoever fetches them.
    pub feed: Option<(f32, f32)>,
}

/// The gate of one clip (module doc).
#[derive(Debug)]
pub(super) struct Gate {
    /// The start marks apply: a piece begins, or the play ran short.
    waits: bool,
    /// The last look held the play.
    holding: bool,
    /// How many times as fast as the clip plays the line brought it, once measured.
    pace: Option<f64>,
    /// When this wait was first seen, and how far the held part reached then.
    since: Option<(f64, f32)>,
    /// How often a play had to hold.
    holds: u32,
}

impl Gate {
    /// The gate before the clip's first piece.
    pub fn new() -> Self {
        Self { waits: true, holding: false, pace: None, since: None, holds: 0 }
    }

    /// A piece begins at the position of the next look: it plays by the start marks.
    pub fn piece_starts(&mut self) {
        self.waits = true;
        self.since = None;
    }

    /// How often a play had to hold so far.
    #[cfg(test)]
    pub fn holds(&self) -> u32 {
        self.holds
    }

    /// Looks at what is `held` (shares of the file, in order) for a play at `place` at the
    /// UI's time `now`, in seconds.
    pub fn follow(
        &mut self,
        held: &[(f32, f32)],
        times: &ByteTimes,
        place: Place,
        now: f64,
    ) -> Look {
        let left = (place.end - place.at).max(0.0);
        let share = |seconds: f64| ui_theme::narrow((seconds / place.length).clamp(0.0, 1.0));
        let stretch = |seconds: f64| times.bytes_of(share(place.at), share(place.at + seconds));
        if !self.waits {
            let (from, to) = stretch(LOW.min(left));
            if until(held, from) >= to - MEET {
                return self.plays();
            }
            self.waits = true;
        }
        let need = self.need(left);
        let (from, to) = stretch(need);
        let reached = until(held, from).min(to);
        if reached >= to - MEET {
            return self.plays();
        }
        let (since, first) = *self.since.get_or_insert((now, reached));
        let (passed, gained) = (now - since, f64::from(reached - first));
        if passed >= MEASURE && gained > 0.0 && need > 0.0 {
            let played = f64::from(to - from) / need;
            self.pace = Some(gained / passed / played);
        }
        if !std::mem::replace(&mut self.holding, true) {
            self.holds += 1;
        }
        Look { hold: true, held: (reached - from) / (to - from), feed: Some((from, to)) }
    }

    fn plays(&mut self) -> Look {
        self.waits = false;
        self.holding = false;
        self.since = None;
        Look { hold: false, held: 1.0, feed: None }
    }

    /// Seconds that must be held ahead before a piece with `left` seconds to go plays (module
    /// doc, The rule).
    fn need(&self, left: f64) -> f64 {
        if left <= WHOLE {
            left
        } else if self.pace.is_none_or(|pace| pace >= OUTRUNS) {
            HEAD
        } else {
            RESERVE.min(left)
        }
    }
}

/// How far the held part that holds the file's share `from` reaches; `from` when none does.
fn until(held: &[(f32, f32)], from: f32) -> f32 {
    let part = held.iter().find(|(start, end)| *start <= from + MEET && from < *end);
    part.map_or(from, |(_, end)| *end)
}

#[cfg(test)]
mod tests {
    use bsp_model::time::TimeSpan;

    use super::*;

    /// A clip of `seconds` with a keyframe each second and as many bytes each second.
    fn even(seconds: i64) -> ByteTimes {
        let len = u64::try_from(seconds).unwrap() * 1000;
        let keyframes = (0..seconds)
            .map(|second| (u64::try_from(second).unwrap() * 1000, TimeSpan::from_secs(second)));
        ByteTimes::new(keyframes, len, TimeSpan::from_secs(seconds))
    }

    fn place(at: f64, end: f64, length: f64) -> Place {
        Place { at, end, length }
    }

    /// Regression: a piece plays only once it is held whole, its wait says how far it came, and the
    /// loop after the first pass never holds.
    #[test]
    fn a_piece_plays_only_once_it_is_held_whole_and_the_loop_never_holds_again() {
        let times = even(100);
        // Two highlight pieces: 10 s to 12.5 s and 40 s to 42.5 s.
        let pieces = [(10.0, 12.5), (40.0, 42.5)];
        let mut gate = Gate::new();
        let mut held: Vec<(f32, f32)> = Vec::new();
        let look = gate.follow(&held, &times, place(10.0, 12.5, 100.0), 0.0);
        assert_eq!((look.hold, look.held), (true, 0.0));
        // Whole groups of pictures: from the keyframe at 10 s to the one after 12.5 s.
        assert_eq!(look.feed, Some((0.10, 0.13)));
        held.push((0.10, 0.11));
        let third = gate.follow(&held, &times, place(10.0, 12.5, 100.0), 0.1);
        assert!(third.hold && (third.held - 1.0 / 3.0).abs() < 1e-4, "{third:?}");
        held[0] = (0.10, 0.125);
        let most = gate.follow(&held, &times, place(10.0, 12.5, 100.0), 0.2);
        assert!(most.hold && most.held > third.held, "the last group is not whole: {most:?}");
        held[0] = (0.10, 0.13);
        assert!(!gate.follow(&held, &times, place(10.0, 12.5, 100.0), 0.3).hold, "held whole");
        assert!(!gate.follow(&held, &times, place(12.4, 12.5, 100.0), 2.7).hold, "to its end");
        // The next piece is not there yet: its first pass waits once more, under its sign.
        gate.piece_starts();
        assert!(gate.follow(&held, &times, place(40.0, 42.5, 100.0), 2.8).hold);
        held.push((0.40, 0.43));
        assert!(!gate.follow(&held, &times, place(40.0, 42.5, 100.0), 3.5).hold);
        assert_eq!(gate.holds(), 2, "one wait a piece in the first pass");
        // The loop: every piece again, at its start, in its middle and at its end.
        for pass in 0..3 {
            for (start, end) in pieces {
                gate.piece_starts();
                for at in [start, start + 1.2, end - 0.01] {
                    let now = 4.0 + f64::from(pass) * 5.0 + at / 100.0;
                    let look = gate.follow(&held, &times, place(at, end, 100.0), now);
                    assert!(!look.hold, "pass {pass} at {at}: {look:?}");
                }
            }
        }
        assert_eq!(gate.holds(), 2, "no wait after the first pass");
    }

    #[test]
    fn a_running_play_holds_when_its_bytes_go_and_waits_for_its_piece_again() {
        let times = even(100);
        let mut gate = Gate::new();
        let whole = [(0.10_f32, 0.13_f32)];
        assert!(!gate.follow(&whole, &times, place(10.0, 12.5, 100.0), 0.0).hold);
        // The cache dropped the piece's second half while it played.
        let cut = [(0.10_f32, 0.11_f32)];
        assert!(!gate.follow(&cut, &times, place(10.5, 12.5, 100.0), 0.5).hold, "0.5 s ahead");
        let short = gate.follow(&cut, &times, place(10.8, 12.5, 100.0), 0.8);
        assert!(short.hold, "0.2 s ahead is below the low mark");
        assert_eq!(short.feed, Some((0.10, 0.13)), "the rest of the piece, from its keyframe");
        let back = [(0.10_f32, 0.12_f32)];
        assert!(gate.follow(&back, &times, place(10.8, 12.5, 100.0), 0.9).hold, "not the rest");
        assert!(!gate.follow(&whole, &times, place(10.8, 12.5, 100.0), 1.0).hold);
        assert_eq!(gate.holds(), 1);
    }

    #[test]
    fn a_long_piece_plays_on_a_head_start_when_the_line_outruns_it_and_on_a_reserve_else() {
        let times = even(100);
        let whole_clip = |at: f64| place(at, 100.0, 100.0);
        let mut fast = Gate::new();
        let look = fast.follow(&[], &times, whole_clip(0.0), 0.0);
        assert_eq!(look.feed, Some((0.0, 0.03)), "two seconds and their group: {look:?}");
        // Three seconds of the clip in half a second: six times its pace.
        assert!(!fast.follow(&[(0.0, 0.03)], &times, whole_clip(0.0), 0.5).hold);
        assert!(fast.follow(&[(0.0, 0.03)], &times, whole_clip(2.9), 3.4).hold, "it ran short");
        let again = fast.follow(&[(0.0, 0.04)], &times, whole_clip(2.9), 3.5);
        assert_eq!(again.feed, Some((0.02, 0.05)), "a head start again: {again:?}");
        // A line at half the clip's pace: one second of it in two.
        let mut slow = Gate::new();
        assert!(slow.follow(&[], &times, whole_clip(0.0), 0.0).hold);
        assert!(slow.follow(&[(0.0, 0.01)], &times, whole_clip(0.0), 2.0).hold, "measured");
        let look = slow.follow(&[(0.0, 0.01)], &times, whole_clip(0.0), 2.1);
        assert_eq!(look.feed, Some((0.0, 0.31)), "the reserve: {look:?}");
        assert!(slow.follow(&[(0.0, 0.30)], &times, whole_clip(0.0), 60.0).hold);
        assert!(!slow.follow(&[(0.0, 0.31)], &times, whole_clip(0.0), 62.0).hold);
        // The end of the clip is all there is to wait for.
        let mut end = Gate::new();
        assert!(!end.follow(&[(0.95, 1.0)], &times, whole_clip(95.0), 0.0).hold);
    }

    #[test]
    fn a_clip_without_keyframe_points_is_judged_by_its_shares() {
        let mut gate = Gate::new();
        let none = ByteTimes::default();
        assert!(gate.follow(&[(0.0, 0.2)], &none, place(1.0, 3.0, 10.0), 0.0).hold);
        assert!(!gate.follow(&[(0.0, 0.3)], &none, place(1.0, 3.0, 10.0), 0.1).hold);
    }
}
