//! What a cap reads: the user's label, else the key's name under the layout the clip was
//! recorded with, in the short forms a cap has room for.
//!
//! The track stores each key's position and, beside it, the virtual key the report named. The
//! position places the cap; the virtual key names it, so the key right of T reads "Z" on a
//! QWERTZ board. A key the track never saw changing (held through the whole clip, or shown but
//! never pressed) falls back to its name on a US board.

use bsp_i18n::t;
use bsp_model::clip::overlay::{CapKey, KeyPos};
use bsp_model::settings::vk_name;

/// The virtual key each key position was recorded with ([`crate::file::Overview`] collects it
/// in its one pass over a clip's track).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyNames([u8; 256]);

impl Default for KeyNames {
    fn default() -> Self {
        Self([0; 256])
    }
}

impl KeyNames {
    /// Notes that `key` was reported as the virtual key `vkey`; 0 is no name.
    pub fn note(&mut self, key: KeyPos, vkey: u8) {
        if vkey != 0
            && let Some(known) = self.0.get_mut(usize::from(key.index()))
        {
            *known = vkey;
        }
    }

    /// The virtual key `key` was recorded with, else the one a US board gives it.
    pub fn vkey(&self, key: KeyPos) -> Option<u8> {
        let recorded = self.0.get(usize::from(key.index())).copied().filter(|vkey| *vkey != 0);
        recorded.or_else(|| us_vkey(key))
    }
}

/// The virtual key of `key` on a US board, for the keys of its main block.
fn us_vkey(key: KeyPos) -> Option<u8> {
    const ROWS: [(u8, &[u8]); 4] =
        [(0x02, b"1234567890"), (0x10, b"QWERTYUIOP"), (0x1E, b"ASDFGHJKL"), (0x2C, b"ZXCVBNM")];
    let code = key.make_code();
    if key.is_extended() {
        return match code {
            0x1D => Some(0x11),
            0x38 => Some(0x12),
            0x48 => Some(0x26),
            0x4B => Some(0x25),
            0x4D => Some(0x27),
            0x50 => Some(0x28),
            0x5B | 0x5C => Some(0x5B),
            0x5D => Some(0x5D),
            _ => None,
        };
    }
    for (first, letters) in ROWS {
        if let Some(letter) = code.checked_sub(first).and_then(|at| letters.get(usize::from(at))) {
            return Some(*letter);
        }
    }
    match code {
        0x01 => Some(0x1B),
        0x0C => Some(0xBD),
        0x0D => Some(0xBB),
        0x0E => Some(0x08),
        0x0F => Some(0x09),
        0x1A => Some(0xDB),
        0x1B => Some(0xDD),
        0x1C => Some(0x0D),
        0x1D => Some(0x11),
        0x27 => Some(0xBA),
        0x28 => Some(0xDE),
        0x29 => Some(0xC0),
        0x2B => Some(0xDC),
        0x33 => Some(0xBC),
        0x34 => Some(0xBE),
        0x35 => Some(0xBF),
        0x2A | 0x36 => Some(0x10),
        0x38 => Some(0x12),
        0x39 => Some(0x20),
        0x3A => Some(0x14),
        0x3B..=0x44 => Some(0x70 + (code - 0x3B)),
        0x57 | 0x58 => Some(0x7A + (code - 0x57)),
        _ => None,
    }
}

/// What the cap of `key` reads without a label of the user's: a mouse cap's own word, a key's
/// short name; Space is a bar without a word.
pub fn label(key: CapKey, names: &KeyNames) -> String {
    let key = match key {
        CapKey::Mouse(cap) => return cap.label().to_owned(),
        CapKey::Key(key) => key,
    };
    let Some(vkey) = names.vkey(key) else { return "?".to_owned() };
    let short = match vkey {
        0x08 => t!("cap.backspace"),
        0x10 | 0xA0 | 0xA1 => t!("cap.shift"),
        0x11 | 0xA2 | 0xA3 => t!("cap.ctrl"),
        0x12 | 0xA4 | 0xA5 => "Alt",
        0x14 => t!("cap.caps_lock"),
        0x20 => "",
        0x21 => t!("cap.page_up"),
        0x22 => t!("cap.page_down"),
        0x2D => t!("cap.insert"),
        0x2E => t!("cap.delete"),
        0x5B | 0x5C => "Win",
        0x5D => t!("cap.menu"),
        _ => return vk_name(u16::from(vkey)),
    };
    short.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bsp_model::clip::overlay::MouseCap;

    #[test]
    fn a_cap_reads_the_recorded_layouts_name_else_the_us_boards() {
        let mut names = KeyNames::default();
        let key = |key| label(CapKey::Key(key), &names);
        assert_eq!(
            (key(KeyPos::W), key(KeyPos::Z), key(KeyPos::DIGIT_3)),
            ("W".into(), "Z".into(), "3".into())
        );
        assert_eq!((key(KeyPos::LEFT_SHIFT), key(KeyPos::SPACE)), ("Shift".into(), String::new()));
        assert_eq!((key(KeyPos::CAPS_LOCK), key(KeyPos::TAB)), ("Caps".into(), "Tab".into()));
        assert_eq!(key(KeyPos::new(0x1D, true)), "Ctrl", "the right Ctrl");
        assert_eq!(key(KeyPos::new(0x47, false)), "?", "no name known");
        let marks = [0x29, 0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x27, 0x28, 0x33, 0x34, 0x35];
        let read: String = marks.into_iter().map(|code| key(KeyPos::new(code, false))).collect();
        assert_eq!(read, r"`-=[]\;',./", "the main block's marks");
        assert_eq!(key(KeyPos::new(0x5D, true)), "Menu");
        // A QWERTZ board reports the key right of T as Z and the one left of X as Y.
        names.note(KeyPos::Z, b'Y');
        names.note(KeyPos::W, 0);
        assert_eq!(label(CapKey::Key(KeyPos::Z), &names), "Y");
        assert_eq!(label(CapKey::Key(KeyPos::W), &names), "W", "0 names nothing");
        assert_eq!(label(CapKey::Mouse(MouseCap::X1), &names), "M4");
        assert_eq!(label(CapKey::Mouse(MouseCap::WheelUp), &names), "");
    }
}
