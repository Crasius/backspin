//! Made-up input for tests, here and in the crates above (feature `test-support`): reports
//! pushed through a real log, so a test's track went the way a recorded one goes.
//!
//! The input is a function of the time and a seed, so two runs give the same track. It has what
//! the models react to: movement at a thousand reports a second with two reports in some
//! milliseconds, flicks, rests of 400 ms, left and right clicks, wheel notches both ways, and
//! the keys W A S D and Space held and tapped. Every key is of the default capture set and no
//! Enter is pressed, so the typing guard stays quiet; a guard test feeds its own reports.
//!
//! The press depth is made up the same way ([`depths`], [`feed_with_depth`]): a keyboard that
//! reports a thousand times a second, with Shift held at 40 %, W pressed with the key track's W
//! and half released three times while it is held, and A feathered between 20 % and 60 %. No
//! keyboard is read for it; [`wooting_report`] makes the bytes one would send.

use bsp_model::clip::overlay::{CapKey, CapPreset, KeyPos, KeySet, MouseCap};
use bsp_model::time::{TimeSpan, Timestamp};

use crate::analog::depth_of;
use crate::file::{self, Header, LEAD_MS};
use crate::log::{Capture, DepthWriter, InputLog, LogWriter};
use crate::sample::{Buttons, KeyReport, MouseReport};
use crate::track::Track;

/// The log's time 0 on the recording clock.
pub const ORIGIN: Timestamp = Timestamp::from_hns(1_000_000_000);

/// The stamp `ms` milliseconds after [`ORIGIN`].
pub const fn at(ms: u32) -> Timestamp {
    Timestamp::from_hns(ORIGIN.as_hns() + ms as i64 * 10_000)
}

/// What a session with the default settings records: the mouse, the left-hand keys and their
/// press depth.
pub const CAPTURE: Capture = Capture { mouse: true, keys: KeySet::LEFT_HAND, depth: true };

/// The caps a keyboard part can show: the keys of Left hand and the mouse's.
pub fn caps() -> Vec<CapKey> {
    let keys = CapPreset::LeftHand.caps().into_iter().map(|cap| cap.key);
    keys.chain(MouseCap::ALL.into_iter().map(CapKey::Mouse)).collect()
}

/// A key that is pressed at `down` and released at `up` of every `period` milliseconds.
struct Press {
    key: KeyPos,
    vkey: u16,
    period: u32,
    down: u32,
    up: u32,
}

const PRESSES: [Press; 5] = [
    Press { key: KeyPos::W, vkey: 0x57, period: 1300, down: 0, up: 700 },
    Press { key: KeyPos::A, vkey: 0x41, period: 1100, down: 300, up: 450 },
    Press { key: KeyPos::S, vkey: 0x53, period: 2900, down: 1000, up: 1900 },
    Press { key: KeyPos::D, vkey: 0x44, period: 1700, down: 600, up: 1400 },
    // A tap shorter than a video frame.
    Press { key: KeyPos::SPACE, vkey: 0x20, period: 2000, down: 900, up: 915 },
];

/// A number in `-20..=20` from `state`, which it steps (xorshift).
fn jitter(state: &mut u64) -> i32 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    i32::try_from((*state >> 33) % 41).unwrap_or(20) - 20
}

/// Pushes the made-up input of the millisecond `t` into `writer` and returns the counts it
/// moved the mouse by.
fn feed_ms(writer: &mut LogWriter, t: u32, seed: u64) -> [i64; 2] {
    let mut sum = [0i64; 2];
    let button = |pressed, released| MouseReport { pressed, released, ..MouseReport::moved(0, 0) };
    // The seed and the time alone decide a millisecond, wherever the feed started.
    let mut state = (seed ^ 0x9E37_79B9_7F4A_7C15)
        .wrapping_add(u64::from(t))
        .wrapping_mul(0x2545_F491_4F6C_DD1D)
        | 1;
    let stamp = at(t);
    if (t / 400) % 5 != 4 {
        let flick = if t % 1700 < 60 { 150 } else { 0 };
        let reports = if t.is_multiple_of(7) { 2 } else { 1 };
        for _ in 0..reports {
            let (dx, dy) = (jitter(&mut state) + 6 + flick, jitter(&mut state) - 3);
            writer.mouse(stamp, MouseReport::moved(dx, dy));
            sum = [sum[0] + i64::from(dx), sum[1] + i64::from(dy)];
        }
    }
    match t % 900 {
        100 => writer.mouse(stamp, button(Buttons::LEFT, Buttons::NONE)),
        220 => writer.mouse(stamp, button(Buttons::NONE, Buttons::LEFT)),
        _ => {}
    }
    match t % 2300 {
        500 => writer.mouse(stamp, button(Buttons::RIGHT, Buttons::NONE)),
        560 => writer.mouse(stamp, button(Buttons::NONE, Buttons::RIGHT)),
        _ => {}
    }
    match t % 3100 {
        40 => writer.mouse(stamp, MouseReport { wheel: 120, ..MouseReport::moved(0, 0) }),
        1500 => writer.mouse(stamp, MouseReport { wheel: -120, ..MouseReport::moved(0, 0) }),
        _ => {}
    }
    for press in &PRESSES {
        let phase = t % press.period;
        if phase == press.down || phase == press.up {
            writer.key(stamp, KeyReport::of(press.key, press.vkey, phase == press.down));
        }
    }
    if t.is_multiple_of(100) {
        writer.tick(stamp);
    }
    sum
}

/// Pushes the made-up input of `[from_ms, to_ms)` into `writer`, which records and has the game
/// in front, and returns the counts it moved the mouse by.
pub fn feed(writer: &mut LogWriter, from_ms: u32, to_ms: u32, seed: u64) -> [i64; 2] {
    let mut sum = [0i64; 2];
    for t in from_ms..to_ms {
        let moved = feed_ms(writer, t, seed);
        sum = [sum[0] + moved[0], sum[1] + moved[1]];
    }
    writer.tick(at(to_ms));
    sum
}

/// How far a key is in or out of a stroke that takes [`STROKE_MS`], in thousandths.
const fn stroke(ms: u32) -> u32 {
    if ms >= STROKE_MS { 1000 } else { ms * 1000 / STROKE_MS }
}

/// A made-up key goes down and comes up in this long.
const STROKE_MS: u32 = 40;

/// What the made-up keyboard reports in the millisecond `t`: Shift, W and A with their depths
/// (module doc). A key at rest is in the list with 0, as a decoder hands it out when the key
/// leaves the report.
pub fn depths(t: u32) -> [(KeyPos, u16); 3] {
    // Shift goes down once, to 40 %, and stays.
    let shift = stroke(t.saturating_sub(200)) * 400 / 1000;
    // W goes down and up with the key track's W; while it is held it comes half way up and
    // goes down again at 200, 350 and 500 ms.
    let phase = t % 1300;
    let w = if phase < 700 {
        let dip = [200u32, 350, 500]
            .into_iter()
            .map(|centre| 500u32.saturating_sub(phase.abs_diff(centre) * 500 / STROKE_MS))
            .max()
            .unwrap_or(0);
        stroke(phase) - dip.min(stroke(phase))
    } else {
        1000 - stroke(phase - 700)
    };
    // A is feathered: from 250 to 500 ms of its period it swings between 20 % and 60 %.
    let phase = t % 1100;
    let a = if (250..500).contains(&phase) { 200 + (phase % 50).abs_diff(25) * 16 } else { 0 };
    [
        (KeyPos::LEFT_SHIFT, depth_of(shift, 1000)),
        (KeyPos::W, depth_of(w, 1000)),
        (KeyPos::A, depth_of(a, 1000)),
    ]
}

/// [`feed`] with the made-up keyboard's depth of every millisecond pushed into `depth`.
pub fn feed_with_depth(
    writer: &mut LogWriter,
    depth: &mut DepthWriter,
    from_ms: u32,
    to_ms: u32,
    seed: u64,
) -> [i64; 2] {
    let mut sum = [0i64; 2];
    for t in from_ms..to_ms {
        let moved = feed_ms(writer, t, seed);
        sum = [sum[0] + moved[0], sum[1] + moved[1]];
        depth.push(at(t), &depths(t));
    }
    writer.tick(at(to_ms));
    sum
}

/// A clip's track of `seconds`, time 0 at its start, as the log hands it to the file writer.
pub fn track(seconds: u32, seed: u64) -> Track {
    let (mut writer, reader) = InputLog::start(ORIGIN, TimeSpan::from_secs(i64::from(seconds)));
    writer.set_capture(ORIGIN, CAPTURE);
    writer.set_focus(ORIGIN, true);
    let end_ms = seconds.saturating_mul(1000);
    feed(&mut writer, 0, end_ms, seed);
    let mut track = Track::default();
    reader.copy(ORIGIN, ORIGIN, at(end_ms), &mut track);
    track
}

/// [`track`] from a session with a keyboard with analog keys: the same mouse and keys, and the
/// press depth of [`depths`].
pub fn track_with_depth(seconds: u32, seed: u64) -> Track {
    let buffer = TimeSpan::from_secs(i64::from(seconds));
    let (mut writer, mut depth, reader) = InputLog::start_with_depth(ORIGIN, buffer);
    writer.set_capture(ORIGIN, CAPTURE);
    writer.set_focus(ORIGIN, true);
    let end_ms = seconds.saturating_mul(1000);
    feed_with_depth(&mut writer, &mut depth, 0, end_ms, seed);
    let mut track = Track::default();
    reader.copy(ORIGIN, ORIGIN, at(end_ms), &mut track);
    track
}

/// The header of the companion file of `track`, with the usual lead.
pub const fn header(track: &Track) -> Header {
    Header {
        lead_ms: LEAD_MS,
        keys_recorded: track.keys_recorded,
        auto_counts: None,
        depth_recorded: track.depth_recorded,
    }
}

/// The bytes of the companion file of [`track`], with the usual lead.
pub fn file(seconds: u32, seed: u64) -> Vec<u8> {
    let track = track(seconds, seed);
    file::write(Vec::new(), header(&track), &track).unwrap_or_default()
}

/// The bytes of the companion file of [`track_with_depth`], with the usual lead.
pub fn file_with_depth(seconds: u32, seed: u64) -> Vec<u8> {
    let track = track_with_depth(seconds, seed);
    file::write(Vec::new(), header(&track), &track).unwrap_or_default()
}

/// The bytes after the report id of a Wooting interface 2 input report
/// ([`crate::analog::Protocol::WootingV2`]) that names `keys`: each a HID usage of the keyboard
/// page with its 10 bit value.
pub fn wooting_report(keys: &[(u8, u16)]) -> Vec<u8> {
    let mut data = Vec::with_capacity(keys.len() * 4 + 4);
    for &(usage, value) in keys {
        let [low, high] = (value.min(1023) << 6).to_le_bytes();
        data.extend([0, usage, low, high]);
    }
    // The report ends with a key of no usage.
    data.extend([0; 4]);
    data
}
