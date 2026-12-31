//! A few seconds of made-up input that begin again without a seam, for a layer that is shown while
//! there is no clip: the pad draws its trail and the caps go down and up while the user arranges
//! them.
//!
//! - **What it holds.** The mouse traces a figure eight with a left click twice and a right
//!   click once; W is held and feathered, A and D are tapped, Space taps, Shift is held half
//!   way. Every key is of the default capture set, and the press depth is recorded, so everything a
//!   layer can be set to has something to show.
//! - **It loops without a seam.** Every value is a function of the time within [`PERIOD_MS`], and
//!   the track holds one period more than its lead ([`LEAD_MS`]), so the time drawn runs from the
//!   clip's first picture through one period and starts over on the same one.
//! - **It goes the way a recorded track goes**: the reports are pushed through a real input log
//!   ([`InputLog`]) and its copy is written as a companion file, so the overview and the automatic
//!   sensitivity are a clip's.
//! - **Cost.** Made each time it is asked for, about 9 s of a 1 kHz mouse: some 110 KB
//!   \[untested\].

use std::f64::consts::TAU;

use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::time::{TimeSpan, Timestamp};

use crate::analog::depth_of;
use crate::file::{self, Header, LEAD_MS};
use crate::log::{Capture, InputLog};
use crate::sample::{Buttons, KeyReport, MouseReport};
use crate::track::Track;

/// One loop of the demo, in milliseconds (ours).
pub const PERIOD_MS: u32 = 4_000;
/// The time shown under reduced motion: W held, Space just tapped, the trail long.
pub const STILL_MS: u32 = 1_250;
/// The track's length: the lead before its first picture, one period and a little room past its end.
const LENGTH_MS: u32 = LEAD_MS + PERIOD_MS + 100;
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

/// Where the track time `t` falls in the period: the clip's first picture is the period's start.
const fn phase(t: u32) -> u32 {
    (t + PERIOD_MS - LEAD_MS % PERIOD_MS) % PERIOD_MS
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

/// The track as a companion file (module doc); `None` only if its writer failed in memory.
pub fn file() -> Option<Vec<u8>> {
    let track = track();
    let header = Header {
        lead_ms: LEAD_MS,
        keys_recorded: track.keys_recorded,
        auto_counts: None,
        depth_recorded: track.depth_recorded,
    };
    file::write(Vec::new(), header, &track).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_key_strokes_in_and_out_and_feathers() {
        let w = &HOLDS[0];
        assert_eq!(depth(w, w.down), 0);
        assert!((600..=1_000).contains(&depth(w, w.down + STROKE_MS)), "fully in, feathered");
        assert!((600..=1_000).contains(&depth(w, w.down + 300)));
        assert_eq!(depth(w, w.down + 250), 600, "the swing's foot");
        assert_eq!(depth(w, w.up + STROKE_MS), 0, "out again");
    }
}
