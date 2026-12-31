//! What the mouse and the keyboard did while a clip was recorded, for a layer over its picture.
//!
//! A clip has it when the user has their input recorded. An add-on asks twice: for [`About`] once
//! per clip, and for an [`Input`] per stretch it paints. A stretch says what was true at its
//! start, so nothing before it is needed. Both want [`Permission::Input`].
//!
//! Times are milliseconds of the clip, 0 at its first picture. The recording begins up to
//! [`LEAD`] earlier, so what the first picture shows has its past: those times are below 0.
//!
//! [`Permission::Input`]: crate::package::Permission::Input

#![expect(clippy::many_single_char_names, reason = "the bytes of a row, one letter each")]

use serde::{Deserialize, Serialize};

use crate::clip::Span;
use crate::is_default;
use crate::packed::{Packed, Row};

/// How long before a clip's first picture its input begins.
pub const LEAD: Span = Span(5_000);

/// The longest stretch an answer holds; one asked for longer ends there, as [`Input::to`] says. A
/// mouse of a thousand reports a second fills 600 KB with it.
pub const MOST: Span = Span(60_000);

/// A key by its place on the board: its scan code, with `0x8000` for the second key of a code
/// (the arrows, the right Ctrl). `W` is the same key on every layout; what stands on it says
/// [`About::names`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Key(pub u16);

/// The mouse buttons that are held, one bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Buttons(pub u8);

impl Buttons {
    pub const LEFT: Self = Self(1);
    pub const RIGHT: Self = Self(2);
    pub const MIDDLE: Self = Self(4);
    /// The two at the side.
    pub const BACK: Self = Self(8);
    pub const FORWARD: Self = Self(16);

    pub const fn has(self, button: Self) -> bool {
        self.0 & button.0 == button.0
    }
}

/// What a clip's input is, for the whole clip.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    pub has_mouse: bool,
    pub has_keys: bool,
    /// Whether the keyboard said how far its keys were pressed.
    pub has_depth: bool,
    /// How far the mouse moves in this clip, in its own steps: a drawing this many steps wide has
    /// room for its quick moves, which fill two fifths of it.
    pub reach: u32,
    /// What stands on the keys of the board, in the layout the clip was recorded with. The space
    /// bar's is empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<(Key, String)>,
}

impl About {
    /// What stands on a key; nothing for one the board does not have.
    pub fn name(&self, key: Key) -> Option<&str> {
        self.names.iter().find(|(own, _)| *own == key).map(|(_, name)| name.as_str())
    }
}

/// The input of a stretch of a clip.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Input {
    pub from: Span,
    /// The first millisecond that is no longer in it.
    pub to: Span,
    /// What was true just before `from`.
    pub start: Start,
    pub mouse: Packed<Moved>,
    pub keys: Packed<Pressed>,
    /// How far keys were pressed, one row per change.
    pub depth: Packed<Depth>,
}

/// What was true where a stretch begins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Start {
    /// The mouse's steps since the recording began, right and down.
    pub mouse: [i64; 2],
    #[serde(skip_serializing_if = "is_default")]
    pub buttons: Buttons,
    /// The keys that are down.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub down: Vec<Key>,
    /// The user types, and no key is recorded ([`Press::Hidden`]).
    #[serde(skip_serializing_if = "is_default")]
    pub is_hidden: bool,
    /// The keyboard says how far its keys are pressed ([`Depth::LIVE`]).
    #[serde(skip_serializing_if = "is_default")]
    pub is_deep: bool,
    /// The keys that are not at rest, and how far each is down, of 65,535.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub depth: Vec<(Key, u16)>,
}

/// What the mouse did within a millisecond.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    /// The millisecond of the clip.
    pub at: i32,
    /// Its steps to the right and down.
    pub x: i16,
    pub y: i16,
    /// The buttons held after it.
    pub buttons: Buttons,
    /// The wheel's notches, up above 0.
    pub wheel: i8,
}

impl Row for Moved {
    type Bytes = [u8; 10];
    const LEN: usize = 10;

    fn to_bytes(self) -> [u8; 10] {
        let ([a, b, c, d], [e, f], [g, h]) =
            (self.at.to_le_bytes(), self.x.to_le_bytes(), self.y.to_le_bytes());
        [a, b, c, d, e, f, g, h, self.buttons.0, self.wheel.cast_unsigned()]
    }

    fn from_bytes([a, b, c, d, e, f, g, h, buttons, wheel]: [u8; 10]) -> Option<Self> {
        Some(Self {
            at: i32::from_le_bytes([a, b, c, d]),
            x: i16::from_le_bytes([e, f]),
            y: i16::from_le_bytes([g, h]),
            buttons: Buttons(buttons),
            wheel: wheel.cast_signed(),
        })
    }
}

/// What happened to a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Press {
    #[default]
    Up,
    Down,
    /// The user began to type: every key counts as up, and none is recorded until `Shown`.
    Hidden,
    Shown,
}

/// A change of a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pressed {
    /// The millisecond of the clip.
    pub at: i32,
    /// None for `Hidden` and `Shown`.
    pub key: Key,
    pub press: Press,
}

impl Row for Pressed {
    type Bytes = [u8; 7];
    const LEN: usize = 7;

    fn to_bytes(self) -> [u8; 7] {
        let ([a, b, c, d], [e, f]) = (self.at.to_le_bytes(), self.key.0.to_le_bytes());
        let press = match self.press {
            Press::Up => 0,
            Press::Down => 1,
            Press::Hidden => 2,
            Press::Shown => 3,
        };
        [a, b, c, d, e, f, press]
    }

    fn from_bytes([a, b, c, d, e, f, press]: [u8; 7]) -> Option<Self> {
        let press = match press {
            0 => Press::Up,
            1 => Press::Down,
            2 => Press::Hidden,
            3 => Press::Shown,
            _ => return None,
        };
        let (at, key) = (i32::from_le_bytes([a, b, c, d]), Key(u16::from_le_bytes([e, f])));
        Some(Self { at, key, press })
    }
}

/// How far a key is down from a time on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Depth {
    /// The millisecond of the clip.
    pub at: i32,
    pub key: Key,
    /// Of 65,535.
    #[expect(clippy::struct_field_names, reason = "the depth of a key is a depth")]
    pub depth: u16,
}

impl Depth {
    /// In the place of a key: from here on the keyboard says how far its keys are down, or, with a
    /// depth of 0, no longer does.
    pub const LIVE: Key = Key(0);
}

impl Row for Depth {
    type Bytes = [u8; 8];
    const LEN: usize = 8;

    fn to_bytes(self) -> [u8; 8] {
        let ([a, b, c, d], [e, f], [g, h]) =
            (self.at.to_le_bytes(), self.key.0.to_le_bytes(), self.depth.to_le_bytes());
        [a, b, c, d, e, f, g, h]
    }

    fn from_bytes([a, b, c, d, e, f, g, h]: [u8; 8]) -> Option<Self> {
        Some(Self {
            at: i32::from_le_bytes([a, b, c, d]),
            key: Key(u16::from_le_bytes([e, f])),
            depth: u16::from_le_bytes([g, h]),
        })
    }
}
