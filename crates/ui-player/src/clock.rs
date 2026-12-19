//! The playback position: what the listener hears, or the wall clock where nothing plays.
//!
//! - **The audio output is the clock.** After every buffer the mixer callback publishes an
//!   [`AudioReading`]: the clip frames it handed to the device in this segment, how many the
//!   newest buffer held, the speed, when (the injected [`Clock`](bsp_model::time::Clock)) and the
//!   device's output latency. [`AudioReading::heard_at`] turns it into the media time the speaker
//!   plays at a given moment: the newest buffer's first frame reaches the speaker one latency
//!   after its callback, and the position runs on from there with the clock times the speed,
//!   never past the last frame handed out.
//!   So the position moves smoothly between two callbacks (about 10 ms apart on a shared-mode
//!   stream) and stops with the sound when the callback stalls (an underrun).
//! - **The wall clock** paces what plays without sound: the library's hover preview, a machine
//!   without an output device, a clip without audio tracks, the rest of a clip whose audio ended
//!   first, every rate but normal play ([`Rate`]) and a speed without sound ([`Speed`]): there it
//!   runs the rate times the speed as fast, or backwards, and the output is silent.
//! - [`Timeline`] keeps the position the user set (open, seek, pause, a change of rate), chooses
//!   the pace and never lets the position run backwards while it follows the sound: the first
//!   buffer after an underrun would otherwise pull it back by one latency. It holds the position
//!   between 0 and the clip's end at every rate.
//! - [`repaint_after`] is the wait until the next frame is due: a fixed interval counted from the
//!   request lets each UI frame land a little later than the last, so the picture trails the sound
//!   and every few frames one is skipped. At two or four times, and at the speed, the media time to
//!   the next frame passes that many times faster.

use std::time::Duration;

use bsp_model::time::{HNS_PER_SEC, TimeSpan, Timestamp};

use crate::rate::{Rate, Speed};

/// The shortest repaint wait: a frame due now still waits for the next UI frame, and a zero wait
/// would make egui paint twice. Our budget.
const MIN_WAIT: Duration = Duration::from_millis(1);

/// What the output callback published after its newest buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioReading {
    /// The segment (one per seek) the reading belongs to.
    pub epoch: u64,
    /// The media time of the segment's first frame.
    pub base: TimeSpan,
    /// Frames handed to the device in this segment before the newest buffer.
    pub handed: u64,
    /// Frames of sound in the newest buffer.
    pub buffer: u64,
    /// Frames per second of the clip's sound and of the output.
    pub rate: u32,
    /// How fast the segment plays: clip frames per output frame.
    pub speed: Speed,
    /// When the newest buffer was handed over, on the injected clock.
    pub stamp: Timestamp,
    /// From the callback to the speaker, as the device predicts it.
    pub latency: TimeSpan,
    /// Every audio track has ended and nothing is left to play.
    pub drained: bool,
}

impl AudioReading {
    /// The media time the speaker plays at `now`.
    pub fn heard_at(&self, now: Timestamp) -> TimeSpan {
        let first = frames_to_span(self.handed, self.rate);
        let last = frames_to_span(self.handed.saturating_add(self.buffer), self.rate);
        let since_speaker = self.speed.scale(now.since(self.stamp) - self.latency, Rate::Forward1);
        self.base + (first + since_speaker).clamp(TimeSpan::ZERO, last)
    }
}

/// `frames` at `rate` frames per second as a span, rounded down to 100 ns.
pub fn frames_to_span(frames: u64, rate: u32) -> TimeSpan {
    let hns = u128::from(frames) * u128::from(HNS_PER_SEC.unsigned_abs()) / u128::from(rate.max(1));
    TimeSpan::from_hns(i64::try_from(hns).unwrap_or(i64::MAX))
}

/// What moves the position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Paused,
    /// The injected clock from `since`, `rate` times `speed` as fast.
    Wall {
        since: Timestamp,
        rate: Rate,
        speed: Speed,
    },
    /// The output's readings of segment `epoch`.
    Audio {
        epoch: u64,
    },
}

/// The position the player shows, between 0 and the clip's end.
#[derive(Clone, Copy, Debug)]
pub struct Timeline {
    /// Where the user put the position last; while following the sound, the floor.
    at: TimeSpan,
    pace: Pace,
    end: TimeSpan,
}

impl Timeline {
    pub fn new(end: TimeSpan) -> Self {
        Self { at: TimeSpan::ZERO, pace: Pace::Paused, end: end.max(TimeSpan::ZERO) }
    }

    pub fn pace(&self) -> Pace {
        self.pace
    }

    pub fn end(&self) -> TimeSpan {
        self.end
    }

    /// The position at `now`. While following the sound it never goes back (module doc).
    pub fn read(&mut self, now: Timestamp, reading: Option<&AudioReading>) -> TimeSpan {
        let position = match self.pace {
            Pace::Paused => self.at,
            Pace::Wall { since, rate, speed } => {
                self.at + speed.scale(now.since(since).max(TimeSpan::ZERO), rate)
            }
            Pace::Audio { epoch } => match reading {
                Some(reading) if reading.epoch == epoch => reading.heard_at(now).max(self.at),
                _ => self.at,
            },
        }
        .clamp(TimeSpan::ZERO, self.end);
        if matches!(self.pace, Pace::Audio { .. }) {
            self.at = position;
        }
        position
    }

    /// Stops at the position of `now`.
    pub fn pause(&mut self, now: Timestamp, reading: Option<&AudioReading>) {
        self.at = self.read(now, reading);
        self.pace = Pace::Paused;
    }

    /// Runs on the injected clock at `rate` times `speed` from the position of `now`.
    pub fn run_wall(
        &mut self,
        now: Timestamp,
        reading: Option<&AudioReading>,
        (rate, speed): (Rate, Speed),
    ) {
        self.at = self.read(now, reading);
        self.pace = Pace::Wall { since: now, rate, speed };
    }

    /// Follows the output's segment `epoch` from the position of `now`.
    pub fn run_audio(&mut self, now: Timestamp, reading: Option<&AudioReading>, epoch: u64) {
        self.at = self.read(now, reading);
        self.pace = Pace::Audio { epoch };
    }

    /// Jumps to `at`; a running timeline keeps running at its rate, on the sound from segment
    /// `epoch`.
    pub fn seek(&mut self, at: TimeSpan, now: Timestamp, epoch: u64) {
        self.at = at.clamp(TimeSpan::ZERO, self.end);
        self.pace = match self.pace {
            Pace::Paused => Pace::Paused,
            Pace::Wall { rate, speed, .. } => Pace::Wall { since: now, rate, speed },
            Pace::Audio { .. } => Pace::Audio { epoch },
        };
    }
}

/// How long the UI may sleep before the next frame is due: until `upcoming` (its presentation
/// time) at `position` while the clip plays forward at `rate` and `speed`, at most one
/// `interval`; one `interval` while no frame waits.
pub fn repaint_after(
    upcoming: Option<TimeSpan>,
    position: TimeSpan,
    (rate, speed): (Rate, Speed),
    interval: Duration,
) -> Duration {
    // Percent of real time; backwards no frame is queued, so its pace does not matter here.
    let pace = i128::from(rate.times().max(1)) * i128::from(speed.percent());
    let wait = upcoming.map_or(interval, |at| {
        let hns = i128::from((at - position).as_hns()) * 100 / pace.max(1);
        span_to_duration(TimeSpan::from_hns(i64::try_from(hns).unwrap_or(i64::MAX)))
    });
    wait.clamp(MIN_WAIT, interval.max(MIN_WAIT))
}

/// A span as a `Duration`; negative spans are zero.
pub fn span_to_duration(span: TimeSpan) -> Duration {
    let hns = u64::try_from(span.as_hns()).unwrap_or(0);
    Duration::from_nanos(hns.saturating_mul(100))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn ms(millis: i64) -> TimeSpan {
        TimeSpan::from_millis(millis)
    }

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_hns(1_000 * HNS_PER_SEC) + ms(millis)
    }

    /// One second handed out from a segment at 10 s, a 10 ms buffer stamped at 0 ms.
    fn reading(latency: i64) -> AudioReading {
        AudioReading {
            epoch: 1,
            base: TimeSpan::from_secs(10),
            handed: 48_000,
            buffer: 480,
            rate: RATE,
            stamp: at(0),
            latency: ms(latency),
            drained: false,
            speed: Speed::NORMAL,
        }
    }

    #[test]
    fn the_heard_position_runs_between_output_steps_and_stops_at_the_last_frame_handed_out() {
        let reading = reading(0);
        assert_eq!(reading.heard_at(at(0)), TimeSpan::from_secs(11));
        assert_eq!(reading.heard_at(at(4)), TimeSpan::from_secs(11) + ms(4));
        // No callback for 100 ms (an underrun): the position stops with the sound.
        assert_eq!(reading.heard_at(at(100)), TimeSpan::from_secs(11) + ms(10));
    }

    #[test]
    fn the_output_latency_is_subtracted() {
        let late = reading(20);
        assert_eq!(late.heard_at(at(0)), TimeSpan::from_secs(11) - ms(20));
        assert_eq!(late.heard_at(at(25)), TimeSpan::from_secs(11) + ms(5));
        // A segment's first buffer: nothing reaches the speaker before the base.
        let first = AudioReading { handed: 0, ..late };
        assert_eq!(first.heard_at(at(0)), TimeSpan::from_secs(10));
        assert_eq!(first.heard_at(at(23)), TimeSpan::from_secs(10) + ms(3));
    }

    #[test]
    fn a_seek_holds_the_target_until_the_new_segment_plays_and_a_pause_freezes() {
        let mut timeline = Timeline::new(TimeSpan::from_secs(30));
        let old = reading(20);
        timeline.run_audio(at(0), None, 1);
        assert_eq!(timeline.read(at(25), Some(&old)), TimeSpan::from_secs(11) + ms(5));
        // Seek to 20 s: the old segment's readings no longer count.
        timeline.seek(TimeSpan::from_secs(20), at(30), 2);
        assert_eq!(timeline.read(at(40), Some(&old)), TimeSpan::from_secs(20));
        let new = AudioReading { epoch: 2, base: TimeSpan::from_secs(20), handed: 0, ..old };
        assert_eq!(timeline.read(at(10), Some(&new)), TimeSpan::from_secs(20));
        assert_eq!(timeline.read(at(25), Some(&new)), TimeSpan::from_secs(20) + ms(5));
        // Pause: frozen, whatever the clock and the readings say.
        timeline.pause(at(25), Some(&new));
        assert_eq!(timeline.read(at(5_000), Some(&new)), TimeSpan::from_secs(20) + ms(5));
        assert_eq!(timeline.pace(), Pace::Paused);
    }

    #[test]
    fn following_the_sound_never_runs_backwards() {
        let mut timeline = Timeline::new(TimeSpan::from_secs(30));
        timeline.run_audio(at(0), None, 1);
        let before = reading(20);
        let shown = timeline.read(at(30), Some(&before));
        assert_eq!(shown, TimeSpan::from_secs(11) + ms(10));
        // The first buffer after an underrun starts one latency behind what was heard.
        let after = AudioReading { handed: 48_480, stamp: at(40), ..before };
        assert_eq!(timeline.read(at(40), Some(&after)), shown);
        assert_eq!(timeline.read(at(70), Some(&after)), TimeSpan::from_secs(11) + ms(20));
    }

    #[test]
    fn the_wall_clock_runs_from_the_set_position_and_stops_at_the_end() {
        let mut timeline = Timeline::new(TimeSpan::from_secs(3));
        timeline.seek(TimeSpan::from_secs(1), at(0), 0);
        timeline.run_wall(at(0), None, (Rate::Forward1, Speed::NORMAL));
        assert_eq!(timeline.read(at(500), None), TimeSpan::from_secs(1) + ms(500));
        timeline.seek(TimeSpan::from_secs(2), at(500), 0);
        assert_eq!(timeline.read(at(600), None), TimeSpan::from_secs(2) + ms(100));
        assert_eq!(timeline.read(at(5_000), None), TimeSpan::from_secs(3));
    }

    #[test]
    fn every_rate_moves_the_position_that_many_times_as_fast_and_stops_at_both_ends() {
        let rates =
            [Rate::Back4, Rate::Back2, Rate::Back1, Rate::Forward1, Rate::Forward2, Rate::Forward4];
        for rate in rates {
            let mut timeline = Timeline::new(TimeSpan::from_secs(3));
            timeline.seek(TimeSpan::from_millis(1_500), at(0), 0);
            timeline.run_wall(at(0), None, (rate, Speed::NORMAL));
            let after = timeline.read(at(250), None);
            assert_eq!(after, ms(1_500 + 250 * rate.times()), "{rate:?}");
            // A seek keeps the rate.
            timeline.seek(TimeSpan::from_secs(1), at(250), 0);
            assert_eq!(timeline.read(at(350), None), ms(1_000 + 100 * rate.times()), "{rate:?}");
            // Long enough to leave the clip: held at its start or its end.
            let end = if rate.is_backward() { TimeSpan::ZERO } else { TimeSpan::from_secs(3) };
            assert_eq!(timeline.read(at(5_000), None), end, "{rate:?}");
        }
    }

    #[test]
    fn a_rate_leaves_the_sound_from_where_it_was_heard_and_normal_play_follows_it_again() {
        let mut timeline = Timeline::new(TimeSpan::from_secs(30));
        let heard = reading(0);
        timeline.run_audio(at(0), None, 1);
        assert_eq!(timeline.read(at(4), Some(&heard)), TimeSpan::from_secs(11) + ms(4));
        // To two times: the wall clock from the heard position; the old readings no longer count.
        timeline.run_wall(at(4), Some(&heard), (Rate::Forward2, Speed::NORMAL));
        assert_eq!(timeline.read(at(104), Some(&heard)), TimeSpan::from_secs(11) + ms(204));
        // Backwards from there.
        timeline.run_wall(at(104), None, (Rate::Back1, Speed::NORMAL));
        assert_eq!(timeline.read(at(204), None), TimeSpan::from_secs(11) + ms(104));
        // Normal play: segment 2 starts at the position and holds it until it is heard.
        timeline.run_audio(at(204), None, 2);
        assert_eq!(timeline.read(at(300), Some(&heard)), TimeSpan::from_secs(11) + ms(104));
        let segment = AudioReading {
            epoch: 2,
            base: TimeSpan::from_secs(11) + ms(104),
            handed: 0,
            stamp: at(300),
            ..heard
        };
        assert_eq!(timeline.read(at(305), Some(&segment)), TimeSpan::from_secs(11) + ms(109));
        assert_eq!(timeline.pace(), Pace::Audio { epoch: 2 });
    }

    #[test]
    fn the_next_frames_due_time_sets_the_repaint() {
        let interval = Duration::from_millis(40);
        let position = TimeSpan::from_secs(1);
        let normal = (Rate::Forward1, Speed::NORMAL);
        // 13 ms to the next frame: wake then, not a whole interval later.
        let wait = repaint_after(Some(position + ms(13)), position, normal, interval);
        assert_eq!(wait, Duration::from_millis(13));
        // At two times the 13 ms of the clip pass in 6.5 ms.
        let two = (Rate::Forward2, Speed::NORMAL);
        let fast = repaint_after(Some(position + ms(13)), position, two, interval);
        assert_eq!(fast, Duration::from_micros(6_500));
        // At half speed in 26 ms.
        let half = (Rate::Forward1, Speed::ALL[1]);
        let slow = repaint_after(Some(position + ms(13)), position, half, interval);
        assert_eq!(slow, Duration::from_millis(26));
        // A frame due now still waits for the next UI frame.
        assert_eq!(repaint_after(Some(position), position, normal, interval), MIN_WAIT);
        // A gap in the stream, or nothing decoded yet: look again after one interval.
        assert_eq!(repaint_after(Some(position + ms(900)), position, normal, interval), interval);
        let back = (Rate::Back4, Speed::NORMAL);
        assert_eq!(repaint_after(None, position, back, interval), interval);
    }

    #[test]
    fn the_heard_position_and_the_wall_clock_run_at_the_speed() {
        // 1.5 times: 72 000 clip frames handed out are 1.5 s of the clip, and 10 ms after the
        // buffer reached the speaker 15 ms more of it play.
        let fast = AudioReading { handed: 72_000, buffer: 720, speed: Speed::ALL[5], ..reading(0) };
        assert_eq!(fast.heard_at(at(10)), TimeSpan::from_millis(11_515));
        // Half speed with the shuttle's two times on top: one time as fast.
        let mut timeline = Timeline::new(TimeSpan::from_secs(30));
        timeline.run_wall(at(0), None, (Rate::Forward2, Speed::ALL[1]));
        assert_eq!(timeline.read(at(400), None), ms(400));
        timeline.run_wall(at(400), None, (Rate::Forward1, Speed::ALL[0]));
        assert_eq!(timeline.read(at(800), None), ms(500), "a quarter as fast");
    }
}
