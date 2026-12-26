//! The keyboard part's model: what every shown cap looks like at a time.
//!
//! [`state`] gives each cap whether it is down and the time since it last went down and up,
//! from the span's start state and its samples up to that time. The press ramp is a function
//! of those times only ([`crate::look::press`]), so it is as seekable as the trail. The times
//! saturate at [`SETTLED_MS`], after which every ramp is over: a cap's state does not depend
//! on how far back the loaded span reaches, as long as it reaches that far.
//!
//! How far a key is pressed is its last depth sample at or before the time, with no smoothing,
//! where the clip's depth is live then; where it is not (no keyboard with analog
//! keys, depth off, the keyboard lost or silent) and for the mouse's caps the depth is the
//! press itself, so such a cap shows full or empty and ramps between the two.
//!
//! Keys come from the key samples; the mouse buttons and the wheel's two caps from the mouse
//! samples (a wheel cap flashes on a notch: a press of no length, which shows for the least time
//! a press shows). While the typing guard holds the track has no key down, so the caps are idle;
//! [`guarded`] tells the editor to say why.
//!
//! - [`layout`]: where the caps sit.
//! - `label`: what they read.

mod label;
pub mod layout;

use bsp_model::clip::overlay::{CapKey, MouseCap};

pub use label::{KeyNames, label};
pub use layout::{CapCell, Layout, PlacedCap, Side, arrange, every_cap, home, side};

use crate::analog::FULL;
use crate::look::{self, SETTLED_MS};
use crate::sample::{Buttons, KeyState, MouseSample};
use crate::track::Track;

/// One cap at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapState {
    pub down: bool,
    /// The time since the cap last went down and since it last went up, in milliseconds,
    /// saturated at [`SETTLED_MS`]; a change the span does not hold is settled.
    pub since_down_ms: u16,
    pub since_up_ms: u16,
    /// The press the game got, `0..=1`, ramped ([`crate::look::press`]).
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

/// The states of `caps` at `at_ms`, in their order, into `out` (module doc). `ramp_ms` is the
/// press ramp's length ([`crate::look::RAMP_MS`]); the editor passes 0 under reduced motion.
pub fn state<'a>(
    out: &'a mut Vec<CapState>,
    track: &Track,
    caps: &[CapKey],
    ramp_ms: u16,
    at_ms: u32,
) -> &'a [CapState] {
    let settled = CapState::SETTLED;
    out.clear();
    out.resize(caps.len(), settled);
    let since =
        |t_ms: u32| u16::try_from(at_ms - t_ms.min(at_ms)).unwrap_or(u16::MAX).min(SETTLED_MS);

    // The cap of each key position, 255 for none.
    let mut cap_of = [u8::MAX; 256];
    let mut mouse_caps = false;
    for (index, cap) in caps.iter().enumerate().take(usize::from(u8::MAX)) {
        match cap {
            CapKey::Key(key) => {
                if let Some(slot) = cap_of.get_mut(usize::from(key.index())) {
                    *slot = u8::try_from(index).unwrap_or(u8::MAX);
                }
                if let Some(cap) = out.get_mut(index) {
                    cap.down = track.held.contains(key);
                }
            }
            CapKey::Mouse(_) => mouse_caps = true,
        }
    }
    for sample in track.keys.iter().take_while(|sample| sample.t_ms <= at_ms) {
        let slot = cap_of.get(usize::from(sample.key.index())).copied().unwrap_or(u8::MAX);
        let Some(cap) = out.get_mut(usize::from(slot)) else { continue };
        match sample.state {
            KeyState::Down => (cap.down, cap.since_down_ms) = (true, since(sample.t_ms)),
            KeyState::Up => (cap.down, cap.since_up_ms) = (false, since(sample.t_ms)),
            KeyState::GuardStart | KeyState::GuardEnd => {}
        }
    }
    if mouse_caps {
        mouse_state(out, track, caps, at_ms, &since);
    }
    let depths = track.depth_state(at_ms.saturating_add(1));
    let live = track.depth_recorded && depths.live;
    for (key, cap) in caps.iter().zip(out.iter_mut()) {
        cap.press = look::press(cap.down, cap.since_down_ms, cap.since_up_ms, ramp_ms);
        match key {
            CapKey::Key(key) if live => {
                cap.live = true;
                cap.depth = f32::from(depths.depth(*key)) / f32::from(FULL);
            }
            _ => cap.depth = cap.press,
        }
    }
    out
}

/// The states of the mouse's caps: the buttons held and their last changes, and the wheel's
/// last notch each way.
fn mouse_state(
    out: &mut [CapState],
    track: &Track,
    caps: &[CapKey],
    at_ms: u32,
    since: &impl Fn(u32) -> u16,
) {
    // Changes older than the settled time only matter through the buttons held after them.
    let first = track.mouse_index(at_ms.saturating_sub(u32::from(SETTLED_MS)));
    let last = track.mouse_index(at_ms.saturating_add(1));
    let before = first.checked_sub(1).and_then(|index| track.mouse.get(index));
    let mut held = before.map_or(track.buttons, |sample| sample.buttons);
    for (cap, state) in caps.iter().zip(out.iter_mut()) {
        if let CapKey::Mouse(cap) = cap {
            state.down = button(*cap).is_some_and(|button| held.contains(button));
        }
    }
    for sample in track.mouse.get(first..last).unwrap_or(&[]) {
        for (cap, state) in caps.iter().zip(out.iter_mut()) {
            let CapKey::Mouse(cap) = cap else { continue };
            take_mouse(state, *cap, held, sample, since(sample.t_ms));
        }
        held = sample.buttons;
    }
}

fn take_mouse(
    state: &mut CapState,
    cap: MouseCap,
    held: Buttons,
    sample: &MouseSample,
    since: u16,
) {
    let notch = match cap {
        MouseCap::WheelUp => sample.wheel > 0,
        MouseCap::WheelDown => sample.wheel < 0,
        _ => false,
    };
    if notch {
        (state.since_down_ms, state.since_up_ms) = (since, since);
    }
    let Some(button) = button(cap) else { return };
    match (held.contains(button), sample.buttons.contains(button)) {
        (false, true) => (state.down, state.since_down_ms) = (true, since),
        (true, false) => (state.down, state.since_up_ms) = (false, since),
        _ => {}
    }
}

/// The button a mouse cap shows; none for the wheel's caps.
const fn button(cap: MouseCap) -> Option<Buttons> {
    match cap {
        MouseCap::Left => Some(Buttons::LEFT),
        MouseCap::Right => Some(Buttons::RIGHT),
        MouseCap::Middle => Some(Buttons::MIDDLE),
        MouseCap::X1 => Some(Buttons::X1),
        MouseCap::X2 => Some(Buttons::X2),
        MouseCap::WheelUp | MouseCap::WheelDown => None,
    }
}

/// Whether the typing guard holds at `at_ms`: the caps are idle because the user typed.
pub fn guarded(track: &Track, at_ms: u32) -> bool {
    track.key_state(at_ms.saturating_add(1)).1
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
