//! The demo track the settings' overlay editor plays on its preview in place of a clip: a few
//! seconds of made-up input that loop, so the pad draws its trail and the caps go down and up while
//! the user arranges them.
//!
//! - **What it holds.** The mouse traces a figure eight with a left click twice and a right
//!   click once; W is held and feathered, A and D are tapped, Space taps, Shift is held half
//!   way. Every key is of the default capture set and of the preset Left hand, and the press
//!   depth is recorded, so every row of the Keys tab has something to show.
//! - **It loops without a seam.** Every value is a function of the time within [`PERIOD_MS`],
//!   and the track holds one period more than the trail's history
//!   (`bsp_input::look::HISTORY_MS`), so the time drawn runs from the history's end through one
//!   period and starts over on the same picture ([`Demo::at_ms`]).
//! - **It goes the way a recorded track goes**: the reports are pushed through a real input log
//!   (`bsp_input::InputLog`), its copy is written as a companion file in memory and read back
//!   ([`crate::Loaded`]), so the overview and the automatic sensitivity are a clip's.
//! - **Cost.** Made once when the preview opens, about 9 s of a 1 kHz mouse: some 110 KB while
//!   the preview stands open \[untested\]; the caller drops it when the preview closes.
//!
//! `bsp_input::synthetic` is the tests' generator; it is behind the `test-support` feature, so
//! shipped code cannot link it, and its input is noise for the models rather than a picture for the
//! user.

use std::f64::consts::TAU;

use bsp_input::analog::depth_of;
use bsp_input::file::{self, Header, LEAD_MS};
use bsp_input::look::HISTORY_MS;
use bsp_input::{Buttons, Capture, InputLog, KeyReport, MouseReport, Track};
use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::time::{TimeSpan, Timestamp};

use crate::{Loaded, Source};

/// One loop of the demo, in milliseconds (ours).
pub const PERIOD_MS: u32 = 4_000;
/// The track time shown under reduced motion: W held, Space just tapped, the trail long.
const STILL_MS: u32 = 1_250;
/// The track's length: the trail's history, one period and a little room past its end.
const LENGTH_MS: u32 = HISTORY_MS + PERIOD_MS + 100;
/// The log's time 0 on the recording clock.
const ORIGIN: Timestamp = Timestamp::from_hns(1_000_000_000);
/// The figure eight's reach in counts, across and down (ours: about a pad's width at the
/// automatic sensitivity).
const REACH: [f64; 2] = [900.0, 360.0];

/// A key held from `down` to `up` of every period, its virtual key and its depth while held in
/// thousandths: full, or feathered between the two.
struct Hold {
    key: KeyPos,
    vkey: u16,
    down: u32,
    up: u32,
    depth: (u32, u32),
}

const HOLDS: [Hold; 5] = [
    Hold { key: KeyPos::W, vkey: 0x57, down: 200, up: 1_700, depth: (600, 1_000) },
    Hold { key: KeyPos::SPACE, vkey: 0x20, down: 1_200, up: 1_240, depth: (1_000, 1_000) },
    Hold { key: KeyPos::A, vkey: 0x41, down: 1_900, up: 2_300, depth: (1_000, 1_000) },
    Hold { key: KeyPos::D, vkey: 0x44, down: 2_500, up: 3_100, depth: (1_000, 1_000) },
    Hold { key: KeyPos::LEFT_SHIFT, vkey: 0xA0, down: 3_200, up: 3_800, depth: (500, 500) },
];

/// The clicks: a button down at the first time of every period and up at the second.
const CLICKS: [(Buttons, u32, u32); 3] =
    [(Buttons::LEFT, 900, 1_000), (Buttons::LEFT, 2_900, 2_980), (Buttons::RIGHT, 3_500, 3_560)];

/// A key goes down and comes up in this long.
const STROKE_MS: u32 = 40;

/// The stamp `ms` milliseconds after [`ORIGIN`].
fn at(ms: u32) -> Timestamp {
    Timestamp::from_hns(ORIGIN.as_hns() + i64::from(ms) * 10_000)
}

/// Where the track time `t` falls in the period: the time drawn at the history's end is the
/// period's start ([`Demo::at_ms`]).
const fn phase(t: u32) -> u32 {
    (t + PERIOD_MS - HISTORY_MS % PERIOD_MS) % PERIOD_MS
}

/// The mouse's place in counts at `phase` of the period: a figure eight.
fn place(phase: u32) -> [i64; 2] {
    let turn = f64::from(phase) / f64::from(PERIOD_MS) * TAU;
    #[expect(clippy::cast_possible_truncation, reason = "within the reach")]
    let place =
        [(REACH[0] * turn.sin()).round() as i64, (REACH[1] * (2.0 * turn).sin()).round() as i64];
    place
}

/// How far `hold` is pressed at `phase`, in thousandths (module doc, What it holds).
fn depth(hold: &Hold, phase: u32) -> u32 {
    if phase < hold.down || phase >= hold.up + STROKE_MS {
        return 0;
    }
    let (low, high) = hold.depth;
    let pressed = if low == high {
        high
    } else {
        // Feathered: three swings between the two while it is held.
        let swing = (phase - hold.down) % 500;
        low + (high - low) * swing.abs_diff(250) / 250
    };
    let stroke = |ms: u32| ms.min(STROKE_MS) * 1_000 / STROKE_MS;
    if phase < hold.up {
        pressed * stroke(phase - hold.down) / 1_000
    } else {
        pressed * (1_000 - stroke(phase - hold.up)) / 1_000
    }
}

/// The demo's track, made as a recording makes one (module doc).
fn track() -> Track {
    let buffer = TimeSpan::from_millis(i64::from(LENGTH_MS));
    let (mut writer, mut depths, reader) = InputLog::start_with_depth(ORIGIN, buffer);
    writer.set_capture(ORIGIN, Capture { mouse: true, keys: KeySet::LEFT_HAND, depth: true });
    writer.set_focus(ORIGIN, true);
    let button = |pressed, released| MouseReport { pressed, released, ..MouseReport::moved(0, 0) };
    for t in 0..LENGTH_MS {
        let (phase, stamp) = (phase(t), at(t));
        let (from, to) = (place(phase), place(self::phase(t + 1)));
        let moved = [to[0] - from[0], to[1] - from[1]].map(|d| i32::try_from(d).unwrap_or(0));
        if moved != [0, 0] {
            writer.mouse(stamp, MouseReport::moved(moved[0], moved[1]));
        }
        for (which, down, up) in CLICKS {
            if phase == down {
                writer.mouse(stamp, button(which, Buttons::NONE));
            } else if phase == up {
                writer.mouse(stamp, button(Buttons::NONE, which));
            }
        }
        for hold in &HOLDS {
            if phase == hold.down || phase == hold.up {
                writer.key(stamp, KeyReport::of(hold.key, hold.vkey, phase == hold.down));
            }
        }
        let pressed = HOLDS.each_ref().map(|hold| (hold.key, depth_of(depth(hold, phase), 1_000)));
        depths.push(stamp, &pressed);
        if t.is_multiple_of(100) {
            writer.tick(stamp);
        }
    }
    writer.tick(at(LENGTH_MS));
    let mut track = Track::default();
    reader.copy(ORIGIN, ORIGIN, at(LENGTH_MS), &mut track);
    track
}

/// The demo track, read as a clip's is (module doc).
pub struct Demo {
    loaded: Loaded,
}

impl Demo {
    /// Makes the track; `None` only if the companion file's writer or reader failed in memory.
    pub fn new() -> Option<Self> {
        let track = track();
        let header = Header {
            lead_ms: LEAD_MS,
            keys_recorded: track.keys_recorded,
            auto_counts: None,
            depth_recorded: track.depth_recorded,
        };
        let bytes = file::write(Vec::new(), header, &track).ok()?;
        let loaded = Loaded::of_bytes(&bytes, LENGTH_MS.saturating_sub(LEAD_MS)).ok()?;
        Some(Self { loaded })
    }

    pub fn source(&self) -> Source<'_> {
        self.loaded.source()
    }

    /// The track time drawn `seconds` after the preview opened, looping (module doc); a still
    /// moment while `is_still` (reduced motion).
    pub fn at_ms(seconds: f64, is_still: bool) -> u32 {
        if is_still {
            return HISTORY_MS + STILL_MS;
        }
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "one period")]
        let phase = (seconds.max(0.0) * 1_000.0 % f64::from(PERIOD_MS)) as u32;
        HISTORY_MS + phase.min(PERIOD_MS - 1)
    }
}

#[cfg(test)]
mod tests {
    use bsp_input::keys::{self, CapState};
    use bsp_model::clip::overlay::{CapKey, CapPreset};

    use super::*;

    #[test]
    fn the_demo_reads_as_a_clip_with_mouse_keys_and_depth_and_loops_without_a_seam() {
        let demo = Demo::new().expect("made in memory");
        let source = demo.source();
        let overview = source.overview;
        assert!(overview.has_mouse && overview.has_keys && overview.has_depth, "{overview:?}");
        for seconds in [0.0, 1.0, 3.999, 4.0, 123.4] {
            let at_ms = Demo::at_ms(seconds, false);
            assert!(source.span_at(at_ms).is_some(), "drawn at {seconds} s ({at_ms} ms)");
        }
        assert_eq!(Demo::at_ms(0.0, false), Demo::at_ms(4.0, false), "one period loops");
        assert_eq!(Demo::at_ms(0.3, true), Demo::at_ms(2.7, true), "reduced motion stands");
        // The caps Left hand shows go down: W while it is held, Space as it taps.
        let span = source.span_at(Demo::at_ms(1.25, false)).expect("covered");
        let caps: Vec<CapKey> = CapPreset::LeftHand.caps().into_iter().map(|cap| cap.key).collect();
        let mut states: Vec<CapState> = Vec::new();
        keys::state(&mut states, span, &caps, 0, HISTORY_MS + 1_220);
        let down = |key: KeyPos| {
            caps.iter().position(|cap| *cap == CapKey::Key(key)).is_some_and(|at| states[at].down)
        };
        assert!(down(KeyPos::W) && down(KeyPos::SPACE) && !down(KeyPos::D));
        assert!(states.iter().any(|state| state.live), "the press depth is live");
    }

    #[test]
    fn a_held_key_strokes_in_and_out_and_feathers() {
        let w = &HOLDS[0];
        assert_eq!(depth(w, w.down), 0);
        assert!((600..=1_000).contains(&depth(w, w.down + STROKE_MS)), "fully in, feathered");
        assert!((600..=1_000).contains(&depth(w, w.down + 300)));
        assert_eq!(depth(w, w.down + 250), 600, "the swing's foot");
        assert_eq!(depth(w, w.up + STROKE_MS), 0, "out again");
        assert_eq!(place(0), place(PERIOD_MS), "the eight closes");
        assert_eq!(phase(HISTORY_MS), 0, "drawing starts at the period's start");
    }
}
