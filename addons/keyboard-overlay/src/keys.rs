//! How far each key is down at a time: a function of the recorded input and that time alone, so a
//! jump, a pause and an export show the same picture.
//!
//! A press is what the game got, on or off, and ramps over [`RAMP`]. How far a key is down is what
//! the keyboard measured, where it does; everywhere else, and for the mouse, it is the press.

use backspin::input::{Buttons, Depth, Input, Key, Moved, Press};
use backspin::prelude::*;

use crate::board::Cap;

/// How long a press takes to show and to go, in milliseconds.
const RAMP: i64 = 60;
/// A press shows for at least this long, so a tap shorter than a picture is seen.
const LEAST: i64 = 50;
/// After this long a change is over, in milliseconds.
pub const SETTLED: Span = millis(1000);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    /// The press the game got, 0 to 1.
    pub press: f32,
    /// How far it is down, 0 to 1.
    pub depth: f32,
    /// The keyboard measured it.
    pub is_measured: bool,
}

/// The last changes of a cap.
#[derive(Clone, Copy)]
struct Changes {
    is_down: bool,
    /// How long ago it went down and up last, in milliseconds.
    down: i64,
    up: i64,
}

impl Changes {
    const NONE: Self = Self { is_down: false, down: SETTLED.0, up: SETTLED.0 };

    fn went(&mut self, is_down: bool, since: i64) {
        self.is_down = is_down;
        *(if is_down { &mut self.down } else { &mut self.up }) = since.min(SETTLED.0);
    }

    fn press(self) -> f32 {
        #[expect(clippy::cast_precision_loss, reason = "at most a second")]
        let ramp = |since: i64| (since as f32 / RAMP as f32).clamp(0.0, 1.0);
        let shown = (self.down - self.up).max(LEAST);
        if self.is_down || self.down < shown {
            return ramp(self.down);
        }
        ramp(shown) * (1.0 - ramp(self.down - shown))
    }
}

/// The states of `caps` at `at`, in their order.
pub fn states(input: &Input, caps: &[Cap], at: Span) -> Vec<State> {
    let is_past = |own: i32| i64::from(own) <= at.0;
    let since = |own: i32| at.0 - i64::from(own);
    let place = |key: Key| caps.iter().position(|cap| *cap == Cap::Key(key));
    let mut changes = vec![Changes::NONE; caps.len()];
    for place in input.start.down.iter().filter_map(|key| place(*key)) {
        changes[place].is_down = true;
    }
    for own in input.keys.iter().take_while(|own| is_past(own.at)) {
        let is_down = match own.press {
            Press::Down => true,
            Press::Up => false,
            Press::Hidden | Press::Shown => continue,
        };
        if let Some(place) = place(own.key) {
            changes[place].went(is_down, since(own.at));
        }
    }
    let rows = &input.mouse[..input.mouse.partition_point(|own| is_past(own.at))];
    let of_mouse = caps.iter().zip(&mut changes).filter(|(cap, _)| !matches!(cap, Cap::Key(_)));
    for (cap, own) in of_mouse {
        follow(*cap, own, (input.start.buttons, rows), since);
    }
    let measured = depths(input, at);
    let with_depth = |(cap, own): (&Cap, Changes)| {
        let press = own.press();
        match (cap, &measured) {
            (Cap::Key(key), Some(depths)) => {
                let depth = depths.iter().find(|(own, _)| own == key).map_or(0, |own| own.1);
                State { press, depth: f32::from(depth) / f32::from(u16::MAX), is_measured: true }
            }
            _ => State { press, depth: press, is_measured: false },
        }
    };
    caps.iter().zip(changes).map(with_depth).collect()
}

/// Follows a mouse button or the wheel. A notch is a press of no length.
fn follow(
    cap: Cap,
    own: &mut Changes,
    (held, rows): (Buttons, &[Moved]),
    since: impl Fn(i32) -> i64,
) {
    if let Cap::Button(button) = cap {
        own.is_down = held.has(Buttons(button));
    }
    for row in rows {
        let is_notch = match cap {
            Cap::WheelUp => row.wheel > 0,
            Cap::WheelDown => row.wheel < 0,
            Cap::Button(_) | Cap::Key(_) => false,
        };
        if is_notch {
            own.went(true, since(row.at));
            own.went(false, since(row.at));
        }
        if let Cap::Button(button) = cap {
            let is_down = row.buttons.has(Buttons(button));
            if is_down != own.is_down {
                own.went(is_down, since(row.at));
            }
        }
    }
}

/// How far the keys that are not at rest are down, where the keyboard measures it then.
fn depths(input: &Input, at: Span) -> Option<Vec<(Key, u16)>> {
    let mut depths = input.start.depth.clone();
    let mut is_measured = input.start.is_deep;
    for own in input.depth.iter().take_while(|own| i64::from(own.at) <= at.0) {
        if own.key == Depth::LIVE {
            is_measured = own.depth != 0;
        } else if let Some(known) = depths.iter_mut().find(|(key, _)| *key == own.key) {
            known.1 = own.depth;
        } else {
            depths.push((own.key, own.depth));
        }
    }
    is_measured.then_some(depths)
}
