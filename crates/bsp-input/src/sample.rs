//! The samples of an input track and the reports they are made from.
//!
//! - **Mouse.** A [`MouseSample`] is one bin of 1 ms: the summed movement of every report in
//!   that millisecond, the buttons held after it and the wheel's notches. A millisecond without
//!   a report makes no sample. The sum is exact, so a position summed from samples never drifts;
//!   what is lost is the path's shape inside one millisecond.
//! - **Keys.** A [`KeySample`] is one change of one key, by position, with the virtual key the
//!   report named beside it (the cap's label under the user's layout). Two more states mark
//!   where the typing guard starts and ends ([`crate::guard`]).
//! - **Depth.** A [`DepthSample`] is how far one key is pressed from its time on, from 0 (at
//!   rest) to 65,535 (bottomed out), on a keyboard with analog keys
//!   ([`crate::analog`]). A sample without a key is a mark: the depth is live from there, or it
//!   is not ([`DepthSample::mark`]).
//! - **Reports.** [`MouseReport`] and [`KeyReport`] are what the capture hands the log: the
//!   fields of one Raw Input report as plain numbers, so this crate holds no Windows type. The
//!   `from_raw` constructors read the documented bit values of `RAWMOUSE` and `RAWKEYBOARD`
//!   \[docs\].
//!
//! Times are whole milliseconds as `u32`: in the log from the log's origin, in a track from the
//! track's start. That is 49 days, longer than any session.

use bsp_model::clip::overlay::KeyPos;

/// The mouse buttons that are held, as bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Buttons(u8);

impl Buttons {
    pub const NONE: Self = Self(0);
    pub const LEFT: Self = Self(1);
    pub const RIGHT: Self = Self(2);
    pub const MIDDLE: Self = Self(4);
    /// Mouse button 4 (back).
    pub const X1: Self = Self(8);
    /// Mouse button 5 (forward).
    pub const X2: Self = Self(16);

    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & 0x1f)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The buttons a report's `usButtonFlags` says went down and went up: each button has a down
    /// bit and the up bit above it, from `RI_MOUSE_BUTTON_1_DOWN` (0x0001) to
    /// `RI_MOUSE_BUTTON_5_UP` (0x0200) \[docs\].
    pub const fn transitions(button_flags: u16) -> (Self, Self) {
        let (mut pressed, mut released) = (0u8, 0u8);
        let mut button = 0;
        while button < 5 {
            if button_flags & (1 << (2 * button)) != 0 {
                pressed |= 1 << button;
            }
            if button_flags & (2 << (2 * button)) != 0 {
                released |= 1 << button;
            }
            button += 1;
        }
        (Self(pressed), Self(released))
    }
}

/// One bin of mouse input (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MouseSample {
    pub t_ms: u32,
    /// The summed counts of the bin; a sum beyond `i16` saturates and is counted.
    pub dx: i16,
    pub dy: i16,
    /// The buttons held after the bin.
    pub buttons: Buttons,
    /// Wheel notches in the bin, away from the user positive.
    pub wheel: i8,
}

/// What a key sample says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum KeyState {
    Up = 0,
    Down = 1,
    /// The typing guard starts to hold: no key is stored until it ends.
    GuardStart = 2,
    GuardEnd = 3,
}

impl KeyState {
    /// The state a file's byte names; an unknown byte reads as none.
    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::Up),
            1 => Some(Self::Down),
            2 => Some(Self::GuardStart),
            3 => Some(Self::GuardEnd),
            _ => None,
        }
    }
}

/// One change of one key, or a mark of the typing guard (its key and vkey are zero).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeySample {
    pub t_ms: u32,
    pub key: KeyPos,
    /// The virtual key the report named, for the cap's label; 0 when none is known.
    pub vkey: u8,
    pub state: KeyState,
}

impl KeySample {
    /// A mark of the typing guard at `t_ms`.
    pub const fn mark(t_ms: u32, state: KeyState) -> Self {
        Self { t_ms, key: KeyPos::from_bits(0), vkey: 0, state }
    }
}

/// How far one key is pressed from `t_ms` on, or a mark (module doc, Depth).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DepthSample {
    pub t_ms: u32,
    pub key: KeyPos,
    /// 0 at rest, 65,535 bottomed out. On a mark: 1 the depth is live from here, 0 it is not.
    pub depth: u16,
}

impl DepthSample {
    /// A mark at `t_ms`: the depth is live from there, or it is not.
    pub const fn mark(t_ms: u32, live: bool) -> Self {
        Self { t_ms, key: KeyPos::from_bits(0), depth: if live { 1 } else { 0 } }
    }

    /// What a mark says; `None` for a key's sample.
    pub const fn live(self) -> Option<bool> {
        if self.key.bits() == 0 { Some(self.depth != 0) } else { None }
    }
}

/// One mouse report as the capture reads it (module doc, Reports).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseReport {
    pub dx: i32,
    pub dy: i32,
    pub pressed: Buttons,
    pub released: Buttons,
    /// The wheel's delta, 120 per notch.
    pub wheel: i16,
    /// The report carries a position instead of a movement (a tablet, a remote desktop): it is
    /// counted and skipped.
    pub absolute: bool,
}

impl MouseReport {
    /// The report of a `RAWMOUSE`: `usFlags` (bit 0 is `MOUSE_MOVE_ABSOLUTE`), `usButtonFlags`,
    /// `usButtonData` (the wheel's signed delta when `RI_MOUSE_WHEEL`, 0x0400, is set), `lLastX`
    /// and `lLastY` \[docs\].
    pub const fn from_raw(
        flags: u16,
        button_flags: u16,
        button_data: u16,
        last_x: i32,
        last_y: i32,
    ) -> Self {
        const MOUSE_MOVE_ABSOLUTE: u16 = 0x01;
        const RI_MOUSE_WHEEL: u16 = 0x0400;
        let (pressed, released) = Buttons::transitions(button_flags);
        let wheel = if button_flags & RI_MOUSE_WHEEL != 0 { button_data.cast_signed() } else { 0 };
        Self {
            dx: last_x,
            dy: last_y,
            pressed,
            released,
            wheel,
            absolute: flags & MOUSE_MOVE_ABSOLUTE != 0,
        }
    }

    /// A movement without a button or the wheel.
    pub const fn moved(dx: i32, dy: i32) -> Self {
        Self { dx, dy, pressed: Buttons::NONE, released: Buttons::NONE, wheel: 0, absolute: false }
    }
}

/// One keyboard report as the capture reads it (module doc, Reports).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyReport {
    pub key: KeyPos,
    pub vkey: u16,
    pub down: bool,
    /// Whether a device sent it. A report without one is synthetic (injected input, the extra
    /// Ctrl of `AltGr`) and is never kept.
    pub from_device: bool,
}

impl KeyReport {
    /// `VK_RETURN`.
    pub const VK_ENTER: u16 = 0x0D;
    /// `VK_ESCAPE`.
    pub const VK_ESCAPE: u16 = 0x1B;

    /// The report of a `RAWKEYBOARD`: `MakeCode`, `Flags` (`RI_KEY_BREAK` is bit 0, `RI_KEY_E0`
    /// bit 1) and `VKey`, and whether the report's `hDevice` is set \[docs\].
    pub const fn from_raw(make_code: u16, flags: u16, vkey: u16, has_device: bool) -> Self {
        const RI_KEY_BREAK: u16 = 0x01;
        const RI_KEY_E0: u16 = 0x02;
        Self {
            key: KeyPos::new(make_code, flags & RI_KEY_E0 != 0),
            vkey,
            down: flags & RI_KEY_BREAK == 0,
            from_device: has_device,
        }
    }

    /// A press or a release of `key` by a device.
    pub const fn of(key: KeyPos, vkey: u16, down: bool) -> Self {
        Self { key, vkey, down, from_device: true }
    }

    /// Whether the report is no key the user pressed: one without a device, the fake Shift with
    /// the E0 prefix that Num Lock and the navigation keys add, or the virtual key 0xFF that
    /// marks such filler reports.
    pub const fn is_filler(self) -> bool {
        let fake_shift = self.key.is_extended() && matches!(self.key.make_code(), 0x2A | 0x36);
        !self.from_device || fake_shift || self.vkey == 0xFF || self.key.make_code() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_mouse_fields_become_movement_buttons_and_wheel() {
        // Left down (0x0001), right up (0x0008), button 5 down (0x0100).
        let (pressed, released) = Buttons::transitions(0x0001 | 0x0008 | 0x0100);
        assert_eq!(pressed, Buttons::LEFT.with(Buttons::X2));
        assert_eq!(released, Buttons::RIGHT);
        let wheel_back = MouseReport::from_raw(0, 0x0400, (-120i16).cast_unsigned(), 0, 0);
        assert_eq!(wheel_back.wheel, -120);
        let moved = MouseReport::from_raw(0, 0, 77, -3, 9);
        assert_eq!((moved.dx, moved.dy, moved.wheel, moved.absolute), (-3, 9, 0, false));
        assert!(MouseReport::from_raw(1, 0, 0, 100, 100).absolute);
    }

    #[test]
    fn raw_key_fields_become_a_position_and_filler_reports_are_told_apart() {
        let w = KeyReport::from_raw(0x11, 0, 0x57, true);
        assert_eq!((w.key, w.down, w.is_filler()), (KeyPos::W, true, false));
        let right_ctrl_up = KeyReport::from_raw(0x1D, 0x03, 0x11, true);
        assert_eq!((right_ctrl_up.key, right_ctrl_up.down), (KeyPos::new(0x1D, true), false));
        assert!(KeyReport::from_raw(0x2A, 0x02, 0xFF, true).is_filler(), "the fake Shift");
        assert!(KeyReport::from_raw(0x1D, 0, 0x11, false).is_filler(), "no device");
        assert!(!KeyReport::from_raw(0x2A, 0, 0x10, true).is_filler(), "the real left Shift");
    }
}
