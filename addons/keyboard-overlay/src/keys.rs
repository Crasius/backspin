//! The keyboard's model: what every shown cap looks like at a time.
//!
//! [`state`] gives each cap whether it is down and the time since it last went down and up,
//! from the stretch's start and its samples up to that time. The press ramp is a function
//! of those times only ([`press`]), so it is as seekable as a trail. The times saturate at
//! [`SETTLED_MS`], after which every ramp is over: a cap's state does not depend on how far back
//! the stretch reaches, as long as it reaches that far.
//!
//! How far a key is pressed is its last depth sample at or before the time, with no smoothing,
//! where the clip's depth is live then; where it is not (no keyboard with analog keys, depth off,
//! the keyboard lost or silent) and for the mouse's caps the depth is the press itself, so such a
//! cap shows full or empty and ramps between the two.
//!
//! Keys come from the key samples; the mouse buttons and the wheel's two caps from the mouse
//! samples (a wheel cap flashes on a notch: a press of no length, which shows for the least time
//! a press shows). While the user typed the clip has no key down, so the caps are idle.

use backspin::input::{Buttons, Depth, Input, Key, Moved, Press};

use crate::board::Cap;

/// A cap reaches its pressed look this long after the press and leaves it over as long after
/// the release, in a straight line (60 ms, linear). It moves nothing: it is the ramp of the fill,
/// the outline and the colours of a key without live depth.
pub const RAMP_MS: u16 = 60;
/// A press shows for at least this long, so a tap shorter than a video frame is still seen.
pub const MIN_PRESS_MS: u16 = 50;
/// A cap's change older than this is settled: every ramp is long over. Times since a
/// change saturate here, which is what makes a cap's state independent of how far back the
/// stretch reaches.
pub const SETTLED_MS: u16 = 1000;

/// One cap at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapState {
    pub down: bool,
    /// The time since the cap last went down and since it last went up, in milliseconds,
    /// saturated at [`SETTLED_MS`]; a change the stretch does not hold is settled.
    pub since_down_ms: u16,
    pub since_up_ms: u16,
    /// The press the game got, `0..=1`, ramped ([`press`]).
    pub press: f32,
    /// How far the key is pressed, `0..=1` (module doc).
    pub depth: f32,
    /// The depth is the keyboard's own value, not the press.
    pub live: bool,
}

impl CapState {
    /// A cap at rest whose last change is long over.
    pub const SETTLED: Self = Self {
        down: false,
        since_down_ms: SETTLED_MS,
        since_up_ms: SETTLED_MS,
        press: 0.0,
        depth: 0.0,
        live: false,
    };
}

/// How pressed a cap looks, `0..=1`: `since_down_ms` and `since_up_ms` are the times since its
/// last press and release (saturated at [`SETTLED_MS`]), `ramp_ms` the ramp's length
/// ([`RAMP_MS`]; 0 under reduced motion, which is a step).
pub fn press(down: bool, since_down_ms: u16, since_up_ms: u16, ramp_ms: u16) -> f32 {
    let ramp = f32::from(ramp_ms);
    let along = |ms: f32| if ramp <= 0.0 { 1.0 } else { (ms / ramp).clamp(0.0, 1.0) };
    let since_down = f32::from(since_down_ms);
    if down {
        return along(since_down);
    }
    // The release shows from the real release, or from the least time a press shows.
    let shown = f32::from(since_down_ms.saturating_sub(since_up_ms).max(MIN_PRESS_MS));
    let released = since_down - shown;
    if released < 0.0 {
        return along(since_down);
    }
    along(shown) * (1.0 - along(released))
}

/// The states of `caps` at `at_ms` of the clip, in their order (module doc). `ramp_ms` is the
/// press ramp's length ([`RAMP_MS`]).
pub fn state(input: &Input, caps: &[Option<Cap>], ramp_ms: u16, at_ms: i64) -> Vec<CapState> {
    let mut out = vec![CapState::SETTLED; caps.len()];
    let since = |at: i32| {
        let ms = (at_ms - i64::from(at)).clamp(0, i64::from(SETTLED_MS));
        u16::try_from(ms).unwrap_or(SETTLED_MS)
    };
    let place = |key: Key| caps.iter().position(|cap| *cap == Some(Cap::Key(key)));
    for key in &input.start.down {
        if let Some(cap) = place(*key).and_then(|index| out.get_mut(index)) {
            cap.down = true;
        }
    }
    for sample in input.keys.iter().take_while(|sample| i64::from(sample.at) <= at_ms) {
        let Some(cap) = place(sample.key).and_then(|index| out.get_mut(index)) else { continue };
        match sample.press {
            Press::Down => (cap.down, cap.since_down_ms) = (true, since(sample.at)),
            Press::Up => (cap.down, cap.since_up_ms) = (false, since(sample.at)),
            Press::Hidden | Press::Shown => {}
        }
    }
    if caps.iter().flatten().any(|cap| !matches!(cap, Cap::Key(_))) {
        mouse_state(&mut out, input, caps, at_ms, &since);
    }
    let depths = depths(input, at_ms);
    for (cap, state) in caps.iter().zip(out.iter_mut()) {
        state.press = press(state.down, state.since_down_ms, state.since_up_ms, ramp_ms);
        match (cap, &depths) {
            (Some(Cap::Key(key)), Some(depths)) => {
                let known = depths.iter().find(|(known_key, _)| known_key == key);
                let depth = known.map_or(0, |(_, depth)| *depth);
                state.live = true;
                state.depth = f32::from(depth) / f32::from(u16::MAX);
            }
            _ => state.depth = state.press,
        }
    }
    out
}

/// How far the keys that are not at rest are pressed at `at_ms`, where the clip's depth is live then.
fn depths(input: &Input, at_ms: i64) -> Option<Vec<(Key, u16)>> {
    let mut depths = input.start.depth.clone();
    let mut is_live = input.start.is_deep;
    for sample in input.depth.iter().take_while(|sample| i64::from(sample.at) <= at_ms) {
        if sample.key == Depth::LIVE {
            is_live = sample.depth != 0;
        } else if let Some(known) = depths.iter_mut().find(|(key, _)| *key == sample.key) {
            known.1 = sample.depth;
        } else {
            depths.push((sample.key, sample.depth));
        }
    }
    is_live.then_some(depths)
}

/// The states of the mouse's caps: the buttons held and their last changes, and the wheel's
/// last notch each way.
fn mouse_state(
    out: &mut [CapState],
    input: &Input,
    caps: &[Option<Cap>],
    at_ms: i64,
    since: &impl Fn(i32) -> u16,
) {
    // Changes older than the settled time only matter through the buttons held after them.
    let index = |ms: i64| input.mouse.partition_point(|sample| i64::from(sample.at) < ms);
    let (first, last) = (index(at_ms - i64::from(SETTLED_MS)), index(at_ms + 1));
    let before = first.checked_sub(1).and_then(|index| input.mouse.get(index));
    let mut held = before.map_or(input.start.buttons, |sample| sample.buttons);
    for (cap, state) in caps.iter().zip(out.iter_mut()) {
        if let Some(Cap::Button(button)) = cap {
            state.down = held.has(*button);
        }
    }
    for sample in input.mouse.get(first..last).unwrap_or(&[]) {
        for (cap, state) in caps.iter().zip(out.iter_mut()) {
            take_mouse(state, *cap, held, sample, since(sample.at));
        }
        held = sample.buttons;
    }
}

fn take_mouse(state: &mut CapState, cap: Option<Cap>, held: Buttons, sample: &Moved, since: u16) {
    let is_notch = match cap {
        Some(Cap::WheelUp) => sample.wheel > 0,
        Some(Cap::WheelDown) => sample.wheel < 0,
        _ => false,
    };
    if is_notch {
        (state.since_down_ms, state.since_up_ms) = (since, since);
    }
    let Some(Cap::Button(button)) = cap else { return };
    match (held.has(button), sample.buttons.has(button)) {
        (false, true) => (state.down, state.since_down_ms) = (true, since),
        (true, false) => (state.down, state.since_up_ms) = (false, since),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_ramps_in_a_straight_line_shows_its_shortest_time_and_ramps_back() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(near(press(true, 0, SETTLED_MS, RAMP_MS), 0.0));
        assert!(near(press(true, 30, SETTLED_MS, RAMP_MS), 0.5), "linear");
        assert!(near(press(true, 60, SETTLED_MS, RAMP_MS), 1.0));
        assert!(near(press(true, 0, SETTLED_MS, 0), 1.0), "0 is a step");
        // A tap of 10 ms still rises for the least time a press shows, 50 ms, then ramps back.
        assert!(near(press(false, 45, 35, RAMP_MS), 0.75));
        assert!(near(press(false, 80, 70, RAMP_MS), 50.0 / 60.0 * 0.5));
        assert!(near(press(false, 110, 100, RAMP_MS), 0.0));
        // A long hold released 30 ms ago is half way back.
        assert!(near(press(false, SETTLED_MS, 30, RAMP_MS), 0.5));
        assert!(near(press(false, SETTLED_MS, SETTLED_MS, RAMP_MS), 0.0), "settled");
        assert!(near(press(false, 300, 290, 0), 0.0), "a step both ways");
    }
}
