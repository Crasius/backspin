//! How far one run of uploads is ([`Stretch`]): from the first clip on its way to the last one that
//! may go, whatever joins meanwhile.
//!
//! - **The bar** ([`Bar`]) goes over what is still left, so it never runs backwards when clips
//!   join; the numbers beside it are the true ones.
//! - **A clip a gate stopped** keeps what it had sent until it goes on, although its new job knows
//!   that only once it has read its journal.
//! - **The rate** follows the line within a few seconds. **The time left** comes from a slower
//!   average, is said once a few samples are there and is rounded coarsely, and it changes only when
//!   it is clearly another one.

use std::collections::HashMap;

use bsp_model::ids::ClipId;
use bsp_model::time::Timestamp;
use bsp_model::units::Bitrate;

use super::gates::TICK;

/// The weights of a sample in the two averages, and the samples before a time is said (our own).
const QUICK: f64 = 0.3;
const SLOW: f64 = 0.08;
const SAMPLES: u32 = 5;

/// A part of a whole in ten thousandths, so what the eye cannot tell apart draws nothing anew.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Share(u16);

impl Share {
    pub fn of(done: u64, total: u64) -> Self {
        let share = u128::from(done.min(total)) * 10_000 / u128::from(total.max(1));
        Self(u16::try_from(share).unwrap_or(10_000))
    }

    pub const fn percent(self) -> u16 {
        self.0 / 100
    }

    pub fn fraction(self) -> f32 {
        f32::from(self.0) / 10_000.0
    }
}

/// How far a run is (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub share: Share,
    /// What this run has sent, and that with what it still has to.
    pub sent: u64,
    pub total: u64,
    pub rate: Option<Bitrate>,
    pub left: Option<Left>,
}

/// A time as far as anyone can say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    UnderAMinute,
    Minutes(u32),
    Hours(u32),
}

/// A clip on its way, by its own bytes.
pub(super) struct Flight {
    pub(super) clip: ClipId,
    pub(super) done: u64,
    pub(super) total: u64,
}

/// A clip of the queue: its size, and whether it may go now.
pub(super) type Next = (ClipId, u64, bool);

/// A bar over work that may grow (module doc): each step takes its part of what was left of the
/// bar, which is the plain share while nothing joins.
#[derive(Debug, Default)]
pub(super) struct Bar {
    share: f64,
    done: u64,
}

impl Bar {
    pub(super) fn step(&mut self, done: u64, left: u64) -> Share {
        if done == 0 {
            *self = Self::default();
        }
        #[expect(clippy::cast_precision_loss, reason = "a share of a bar of some hundred pixels")]
        let (fresh, left) = (done.saturating_sub(self.done) as f64, left as f64);
        self.done = self.done.max(done);
        if fresh > 0.0 {
            self.share += (1.0 - self.share) * fresh / (fresh + left);
        }
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 10000")]
        Share((self.share.clamp(0.0, 1.0) * 10_000.0).round() as u16)
    }
}

/// One run (module doc).
#[derive(Debug, Default)]
pub(super) struct Stretch {
    /// The bytes of the clips that left it.
    ended: u64,
    /// The most each clip on its way, or stopped on it, had sent.
    clips: HashMap<ClipId, u64>,
    bar: Bar,
    line: Line,
    left: Option<Left>,
}

impl Stretch {
    pub(super) fn went(&mut self, clip: ClipId, size: u64) {
        let sent = self.clips.remove(&clip).unwrap_or(0);
        self.ended = self.ended.saturating_add(size.max(sent));
    }

    /// Takes the clips on their way and those of the queue, with all bytes the add-on sent over the
    /// `line` so far.
    pub(super) fn sample(
        &mut self,
        now: Timestamp,
        (flights, next): (&[Flight], &[Next]),
        line: u64,
    ) -> Option<Run> {
        for flight in flights {
            let sent = self.clips.entry(flight.clip).or_default();
            *sent = flight.done.max(*sent);
        }
        let Self { ended, clips, .. } = self;
        clips.retain(|clip, sent| {
            let stays = flights.iter().any(|flight| flight.clip == *clip)
                || next.iter().any(|(of, ..)| of == clip);
            if !stays {
                *ended = ended.saturating_add(*sent);
            }
            stays
        });
        if flights.is_empty() {
            if next.is_empty() {
                *self = Self::default();
            }
            self.line = Line::default();
            self.left = None;
            return None;
        }
        let held = |clip| self.clips.get(clip).copied().unwrap_or(0);
        let flying = flights.iter().map(|flight| flight.total.saturating_sub(held(&flight.clip)));
        let later = next.iter().filter(|(.., may_go)| *may_go);
        let later = later.map(|(clip, size, _)| size.saturating_sub(held(clip)));
        let left = flying.chain(later).fold(0, u64::saturating_add);
        let sent = self.ended.saturating_add(self.clips.values().sum());
        let share = self.bar.step(sent, left);
        self.line.sample(now, line);
        self.left = self.line.seconds(left).map(|seconds| time_left(seconds, self.left));
        let total = sent.saturating_add(left);
        Some(Run { share, sent, total, rate: self.line.rate(), left: self.left })
    }
}

/// How fast the line is (module doc): bytes a second.
#[derive(Debug, Default)]
struct Line {
    last: Option<(Timestamp, u64)>,
    quick: f64,
    slow: f64,
    samples: u32,
}

impl Line {
    fn sample(&mut self, now: Timestamp, sent: u64) {
        let Some((at, before)) = self.last else {
            self.last = Some((now, sent));
            return;
        };
        let span = now.since(at);
        if span < TICK {
            return;
        }
        #[expect(clippy::cast_precision_loss, reason = "a rate for the user's eyes")]
        let fresh = sent.saturating_sub(before) as f64 / span.as_secs_f64();
        self.samples = self.samples.saturating_add(1);
        // The first samples weigh the same.
        let even = 1.0 / f64::from(self.samples);
        self.quick += (fresh - self.quick) * even.max(QUICK);
        self.slow += (fresh - self.slow) * even.max(SLOW);
        self.last = Some((now, sent));
    }

    /// The rate, once anything went; two digits of it above 100 Mbit/s, so it stands still.
    fn rate(&self) -> Option<Bitrate> {
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "saturates")]
        let bits = (self.quick * 8.0) as u64;
        let step = if bits >= 100_000_000 { 10_000_000 } else { 1 };
        let rounded = (bits + step / 2) / step * step;
        (bits > 0).then(|| Bitrate::from_bps(u32::try_from(rounded).unwrap_or(u32::MAX)))
    }

    /// The seconds `left` bytes take, once the average holds.
    fn seconds(&self, left: u64) -> Option<f64> {
        #[expect(clippy::cast_precision_loss, reason = "a time for the user's eyes")]
        let left = left as f64;
        (self.samples >= SAMPLES && self.slow >= 1.0).then(|| left / self.slow)
    }
}

/// `seconds` coarsely: whole minutes to ten, steps of five to an hour, then hours. The one that was
/// `shown` stays while it is not clearly another.
fn time_left(seconds: f64, shown: Option<Left>) -> Left {
    let minutes = seconds / 60.0;
    let stays = match shown {
        Some(Left::UnderAMinute) => minutes < 1.2,
        Some(Left::Minutes(shown)) => {
            let step = if shown < 10 { 1.0 } else { 5.0 };
            minutes >= 0.8 && (minutes - f64::from(shown)).abs() < 0.8 * step
        }
        Some(Left::Hours(shown)) => (minutes / 60.0 - f64::from(shown)).abs() < 0.8,
        None => false,
    };
    if let Some(shown) = shown.filter(|_| stays) {
        return shown;
    }
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "saturates")]
    let whole = |value: f64| value.round() as u32;
    match minutes {
        ..1.0 => Left::UnderAMinute,
        ..9.5 => Left::Minutes(whole(minutes).max(1)),
        ..57.5 => Left::Minutes(whole(minutes / 5.0) * 5),
        _ => Left::Hours(whole(minutes / 60.0).max(1)),
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::TimeSpan;

    use super::*;

    const MB: u64 = 1_000_000;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_hns(1) + TimeSpan::from_secs(seconds)
    }

    fn clip(number: u128) -> ClipId {
        ClipId::from_u128(number)
    }

    fn flight(number: u128, done: u64, total: u64) -> Flight {
        Flight { clip: clip(number), done: done * MB, total: total * MB }
    }

    /// Clips join a run: the bar never goes back and ends full, while the numbers are the true
    /// ones; a clip that a gate stopped goes on where it was, and the next run begins anew.
    #[test]
    fn a_run_never_runs_backwards_when_clips_join() {
        let mut run = Stretch::default();
        let first = run.sample(at(0), (&[flight(1, 50, 100)], &[]), 0).unwrap();
        assert_eq!((first.share, first.sent, first.total), (Share(5_000), 50 * MB, 100 * MB));
        let next = [(clip(2), 900 * MB, true)];
        let joined = run.sample(at(1), (&[flight(1, 60, 100)], &next), 0).unwrap();
        assert!(joined.share > first.share && joined.share < Share(5_200), "{joined:?}");
        assert_eq!((joined.sent, joined.total), (60 * MB, 1_000 * MB));

        run.went(clip(1), 100 * MB);
        let second = run.sample(at(2), (&[flight(2, 450, 900)], &[]), 0).unwrap();
        assert_eq!((second.sent, second.total), (550 * MB, 1_000 * MB));
        let held = [(clip(2), 900 * MB, false)];
        assert!(run.sample(at(3), (&[], &held), 0).is_none(), "a gate closed");
        let resumed = run.sample(at(4), (&[flight(2, 0, 900)], &[]), 0).unwrap();
        assert_eq!((resumed.share, resumed.sent), (second.share, 550 * MB), "no journal yet");
        let last = run.sample(at(5), (&[flight(2, 900, 900)], &[]), 0).unwrap();
        assert_eq!((last.share, last.sent), (Share(10_000), 1_000 * MB));

        run.went(clip(2), 900 * MB);
        assert!(run.sample(at(6), (&[], &[]), 0).is_none());
        let anew = run.sample(at(7), (&[flight(3, 0, 10)], &[]), 0).unwrap();
        assert_eq!((anew.share, anew.sent), (Share(0), 0));
    }

    /// The time left is said once a few seconds agree, coarsely, and does not flicker between two.
    #[test]
    fn the_time_left_is_coarse_and_stands_still() {
        let mut run = Stretch::default();
        let mut said = Vec::new();
        for second in 0..12_u64 {
            // 10 MB a second, give or take 2.
            let sent = second * 10 * MB + (second % 2) * 2 * MB;
            let next = [(clip(2), 6_000 * MB - sent, true)];
            let now = at(i64::try_from(second).unwrap());
            said.push(run.sample(now, (&[flight(1, 0, 1)], &next), sent).unwrap().left);
        }
        assert!(said[..5].iter().all(Option::is_none), "{said:?}");
        assert!(said[5..].iter().all(|left| *left == Some(Left::Minutes(10))), "{said:?}");

        for (seconds, left) in [
            (20.0, Left::UnderAMinute),
            (125.0, Left::Minutes(2)),
            (13.0 * 60.0, Left::Minutes(15)),
            (59.0 * 60.0, Left::Hours(1)),
            (170.0 * 60.0, Left::Hours(3)),
        ] {
            assert_eq!(time_left(seconds, None), left, "{seconds}");
        }
        assert_eq!(time_left(100.0, Some(Left::Minutes(2))), Left::Minutes(2));
        assert_eq!(time_left(65.0, Some(Left::Minutes(2))), Left::Minutes(1));
    }
}
