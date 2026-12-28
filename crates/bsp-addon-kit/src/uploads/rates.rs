//! The upload rate of each clip in flight ([`Rates`]), measured over the last rounds, so the rates
//! of the cards add up to the line's; and a rate in the user's words ([`rate`], [`mbit`]).

use std::collections::HashMap;

use bsp_i18n::{Kept, Value, kept, t};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::Bitrate;

/// The rate's newest sample weighs this much against the ones before (our own: steady over a
/// few one-second rounds, quick enough to follow a changed line).
const RATE_WEIGHT: f64 = 0.3;
/// A sample spans at least this (our own): two rounds close together say nothing of the line.
const RATE_SPAN: TimeSpan = TimeSpan::from_millis(500);

/// The upload rate of a clip in flight: bytes a second, smoothed.
#[derive(Default)]
struct Rate {
    /// The time and the bytes of the last sample.
    last: Option<(Timestamp, u64)>,
    smoothed: Option<f64>,
}

impl Rate {
    /// Takes `sent` bytes at `now`; the rate so far, once two samples span enough.
    fn sample(&mut self, now: Timestamp, sent: u64) -> Option<u64> {
        match self.last {
            Some((at, before)) if sent >= before => {
                let span = now.since(at);
                if span >= RATE_SPAN {
                    #[expect(clippy::cast_precision_loss, reason = "a rate for the user's eyes")]
                    let fresh = (sent - before) as f64 / span.as_secs_f64();
                    let mixed = self
                        .smoothed
                        .map_or(fresh, |old| old.mul_add(1.0 - RATE_WEIGHT, fresh * RATE_WEIGHT));
                    self.smoothed = Some(mixed);
                    self.last = Some((now, sent));
                }
            }
            _ => {
                self.last = Some((now, sent));
                self.smoothed = None;
            }
        }
        self.smoothed.and_then(whole)
    }
}

/// The upload rate of every clip in flight, each from its own bytes.
#[derive(Default)]
pub struct Rates(HashMap<ClipId, Rate>);

impl Rates {
    /// Takes `sent` bytes of `clip` at `now`; its rate so far.
    pub fn sample(&mut self, clip: ClipId, now: Timestamp, sent: u64) -> Option<u64> {
        self.0.entry(clip).or_default().sample(now, sent)
    }

    /// Forgets every clip but those in `flying`.
    pub fn keep(&mut self, flying: &[ClipId]) {
        self.0.retain(|clip, _| flying.contains(clip));
    }
}

/// `rate` as whole bytes a second; `None` for a rate no `u64` holds.
fn whole(rate: f64) -> Option<u64> {
    let rounded = rate.round();
    #[expect(clippy::cast_precision_loss, reason = "the bound of a check")]
    let fits = (0.0..u64::MAX as f64).contains(&rounded);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
    fits.then_some(rounded as u64)
}

/// "2.3 Mbit/s", "850 kbit/s": a line's rate as it is sold, one decimal so it changes seldom.
pub fn rate(rate: Bitrate) -> Kept {
    let bps = rate.as_bps();
    if bps >= 1_000_000 {
        let tenths = (bps + 50_000) / 100_000;
        kept!("rate.mbit", rate = Value::decimal(f64::from(tenths) / 10.0, 1))
    } else {
        kept!("rate.kbit", rate = (bps + 500) / 1000)
    }
}

/// A rate in Mbit/s with one decimal under 10 and none above ("4.2 Mbit/s", "38 Mbit/s").
pub fn mbit(rate: Bitrate) -> String {
    let mbps = f64::from(rate.as_bps()) / 1_000_000.0;
    t!("rate.mbit", rate = Value::decimal(mbps, usize::from(mbps < 10.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_hns(10_000 * (1_000 + millis))
    }

    /// The rate follows the bytes over the rounds' spans and says nothing before two samples span
    /// enough.
    #[test]
    fn the_rate_is_the_smoothed_bytes_per_second_of_a_clip_in_flight() {
        let mut rate = Rate::default();
        assert_eq!(rate.sample(at(0), 0), None);
        assert_eq!(rate.sample(at(100), 9_000), None, "too short a span");
        assert_eq!(rate.sample(at(1_000), 2_000_000), Some(2_000_000));
        let next = rate.sample(at(2_000), 3_000_000);
        assert_eq!(next, Some(1_700_000), "0.7 of the old and 0.3 of the new");
    }

    /// Several clips in flight: each has the rate of its own bytes; a clip that ended is
    /// forgotten.
    #[test]
    fn every_clip_in_flight_has_its_own_rate() {
        let (a, b) = (ClipId::from_u128(1), ClipId::from_u128(2));
        let mut rates = Rates::default();
        assert_eq!((rates.sample(a, at(0), 0), rates.sample(b, at(0), 500)), (None, None));
        let second =
            (rates.sample(a, at(1_000), 90_000_000), rates.sample(b, at(1_000), 35_000_500));
        assert_eq!(second, (Some(90_000_000), Some(35_000_000)));
        rates.keep(&[b]);
        assert_eq!(rates.sample(a, at(2_000), 180_000_000), None, "a clip that left starts anew");
        assert_eq!(rates.sample(b, at(2_000), 70_000_500), Some(35_000_000));
    }

    #[test]
    fn rates_read_as_a_line_is_sold() {
        assert_eq!(rate(Bitrate::from_bps(2_340_000)).said(), "2.3 Mbit/s");
        assert_eq!(rate(Bitrate::from_bps(999_400)).said(), "999 kbit/s");
        assert_eq!(rate(Bitrate::from_mbps(12)).said(), "12.0 Mbit/s");
        assert_eq!(mbit(Bitrate::from_mbps(38)), "38 Mbit/s");
        assert_eq!(mbit(Bitrate::from_kbps(4200)), "4.2 Mbit/s");
    }
}
