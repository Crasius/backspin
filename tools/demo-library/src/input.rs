//! What the hands did in an invented clip: its `.bspinput`, so the overlays of mouse and keyboard
//! have something to show and "Remove input data" something to remove.
//!
//! It is made up from the clip itself: the player walks, and the aim jumps and the button goes
//! down where the clip has a kill. League is played with right clicks and Q W E R, an aim trainer
//! without keys. It goes through the recorder's own log and writer, so the file is one of theirs.

use std::f64::consts::PI;
use std::io;

use backspin_contract::clip::Clip;
use bsp_input::file::{self, Header, LEAD_MS};
use bsp_input::log::{Capture, InputLog};
use bsp_input::sample::{Buttons, KeyReport, MouseReport};
use bsp_input::track::Track;
use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::time::{TimeSpan, Timestamp};

/// Between two reports of the mouse.
const REPORT_MS: u32 = 2;
/// How long a finger stays on a key it only taps, and on a mouse button.
const TAP_MS: u32 = 110;

type Key = (KeyPos, u16);
const Q: Key = (KeyPos::Q, 0x51);
const W: Key = (KeyPos::W, 0x57);
const E: Key = (KeyPos::E, 0x45);
const R: Key = (KeyPos::R, 0x52);
const A: Key = (KeyPos::A, 0x41);
const D: Key = (KeyPos::D, 0x44);
const SHIFT: Key = (KeyPos::LEFT_SHIFT, 0x10);
const CTRL: Key = (KeyPos::LEFT_CTRL, 0x11);
const SPACE: Key = (KeyPos::SPACE, 0x20);

#[derive(Clone, Copy)]
enum What {
    Key(Key),
    Button(Buttons),
}

/// What is held, from when to when.
type Held = (What, u32, u32);

/// The bytes of the file beside a video of `length_ms`; `seed` tells two clips apart.
pub(crate) fn file(clip: &Clip, length_ms: u32, seed: u32) -> io::Result<Vec<u8>> {
    let end = LEAD_MS + length_ms;
    let shots = shots(clip, end);
    let mut held = match clip.game.as_str() {
        "league-of-legends" => casts(&shots, end),
        "kovaaks" => Vec::new(),
        _ => steps(&shots, end),
    };
    held.extend(shots.iter().map(|&at| (What::Button(Buttons::LEFT), at, at + TAP_MS)));
    let track = track(&held, &shots, end, seed);
    let header = Header {
        lead_ms: LEAD_MS,
        keys_recorded: track.keys_recorded,
        auto_counts: None,
        depth_recorded: track.depth_recorded,
    };
    file::write(Vec::new(), header, &track)
}

/// When the player hits, in the track's time; a clip that names no kill gets a steady row.
fn shots(clip: &Clip, end: u32) -> Vec<u32> {
    let is_hit = |kind: &str| kind.contains("kill") || matches!(kind, "headshot" | "one_tap");
    let hits = clip.moments.iter().filter(|own| is_hit(&own.kind));
    let hits: Vec<u32> =
        hits.filter_map(|own| u32::try_from(own.at.0).ok()).map(|at| LEAD_MS + at).collect();
    if hits.is_empty() { (900..end).step_by(900).collect() } else { hits }
}

/// Walking and sprinting, crouched for a shot, loading after it.
fn steps(shots: &[u32], end: u32) -> Vec<Held> {
    let mut held = Vec::new();
    for (round, from) in (0..end).step_by(2600).enumerate() {
        held.push((What::Key(W), from, from + 1700));
        let side = if round % 2 == 0 { A } else { D };
        held.push((What::Key(side), from + 1500, from + 2100));
        // Nobody sprints crouched.
        if !shots.iter().any(|&at| (from..from + 1600).contains(&at)) {
            held.push((What::Key(SHIFT), from + 300, from + 1300));
        }
        if round % 3 == 1 {
            held.push((What::Key(SPACE), from + 2200, from + 2200 + TAP_MS));
        }
    }
    for &at in shots {
        held.push((What::Key(CTRL), at.saturating_sub(250), at + 350));
        held.push((What::Key(R), at + 900, at + 900 + TAP_MS));
    }
    held
}

/// A click for every step, and all four spells before a kill.
fn casts(shots: &[u32], end: u32) -> Vec<Held> {
    let steps = (200..end).step_by(620);
    let mut held: Vec<Held> =
        steps.map(|at| (What::Button(Buttons::RIGHT), at, at + TAP_MS)).collect();
    held.extend((1500..end).step_by(3400).map(|at| (What::Key(Q), at, at + TAP_MS)));
    for &at in shots {
        for (key, before) in [(Q, 700), (W, 500), (E, 300), (R, 100)] {
            let from = at.saturating_sub(before);
            held.push((What::Key(key), from, from + TAP_MS));
        }
    }
    held
}

/// Has the recorder's log hear all of it.
fn track(held: &[Held], shots: &[u32], end: u32, seed: u32) -> Track {
    let zero = Timestamp::from_hns(0);
    let at = |ms: u32| zero + TimeSpan::from_millis(i64::from(ms));
    let (mut log, reader) = InputLog::start(zero, TimeSpan::from_millis(i64::from(end)));
    log.set_capture(zero, Capture { mouse: true, keys: KeySet::LEFT_HAND, depth: false });
    log.set_focus(zero, true);
    let mut changes: Vec<(u32, What, bool)> = held
        .iter()
        .flat_map(|&(what, from, to)| [(from, what, true), (to, what, false)])
        .filter(|(when, ..)| *when < end)
        .collect();
    changes.sort_by_key(|(when, ..)| *when);
    let mut changes = changes.into_iter().peekable();
    let mut last = aim(0, shots, seed);
    for ms in (0..end).step_by(REPORT_MS as usize) {
        while let Some((when, what, is_down)) = changes.next_if(|(when, ..)| *when <= ms) {
            match what {
                What::Key((key, vkey)) => log.key(at(when), KeyReport::of(key, vkey, is_down)),
                What::Button(button) => {
                    let (pressed, released) =
                        if is_down { (button, Buttons::NONE) } else { (Buttons::NONE, button) };
                    let report = MouseReport { pressed, released, ..MouseReport::moved(0, 0) };
                    log.mouse(at(when), report);
                }
            }
        }
        let now = aim(ms, shots, seed);
        log.mouse(at(ms), MouseReport::moved(now[0] - last[0], now[1] - last[1]));
        last = now;
    }
    log.tick(at(end));
    let mut track = Track::default();
    reader.copy(zero, zero, at(end), &mut track);
    track
}

/// Where the mouse is, in its counts: it sways, and jumps to the target just before a shot.
fn aim(ms: u32, shots: &[u32], seed: u32) -> [i32; 2] {
    let now = f64::from(ms);
    let sway = |size: f64, period: f64| size * (now / period + f64::from(seed)).sin();
    let mut spot = [sway(620.0, 1500.0) + sway(140.0, 370.0), sway(170.0, 1100.0)];
    for (side, &shot) in [1.0, -1.0].into_iter().cycle().zip(shots) {
        let way = ((now - f64::from(shot) + 210.0) / 120.0).clamp(0.0, 1.0);
        let way = (1.0 - (way * PI).cos()) / 2.0;
        spot[0] += side * 420.0 * way;
        spot[1] -= side * 90.0 * way;
    }
    #[expect(clippy::cast_possible_truncation, reason = "a few thousand counts at most")]
    let counts = spot.map(|along| along.round() as i32);
    counts
}
