//! The press depth of a keyboard with analog keys, from its report's bytes to a key position
//! and a depth.
//!
//! The recorder's `bsp-analog` thread reads the keyboard's own vendor-defined HID collection,
//! opened for reading only (rule `anticheat`, AC-03), and hands each input report here. This
//! module is pure: it holds no handle and no Windows type, so every decoder tests on bytes.
//!
//! - **Which keyboards.** [`support`] names what a HID collection is by its ids: one of the
//!   boards that send their depth unasked (Wooting's two interfaces, the Razer Huntsman analog
//!   boards, `NuPhy` HE), which are read, or one that answers only when asked (`DrunkDeer`,
//!   Keychron, Lemokey, Madlions, Redragon), which is named in the settings and never read:
//!   nothing is ever sent to a keyboard.
//! - **Decoders.** A [`Decoder`] turns one input report into the keys it names and their depths
//!   ([`Decoder::decode`]). Wooting and Razer reports list every key that is not at rest, so a
//!   key that leaves the report goes to 0; a `NuPhy` report names one key. A report's bytes are
//!   the ones after its report id: Windows' `ReadFile` puts the id (0 for a device without ids)
//!   in the first byte, which the reader passes apart.
//! - **Positions.** A report names a key by its HID usage on the keyboard page. [`position`] is the
//!   documented translation to the scan code Raw Input reports for it \[docs: Microsoft's HID to
//!   PS/2 scan code translation table; not checked against the page\], so the depth and the key
//!   track name a key alike.
//! - **Depth.** A `u16` from 0 (at rest) to [`FULL`] (bottomed out): [`depth_of`] is
//!   `round(value * 65535 / full scale)`, which gives every source value back exactly
//!   ([`value_of`]), 8 bit and 10 bit alike.
//! - **Dead band.** A key's new value is stored when it differs from its last stored one by at
//!   least [`DEAD_BAND`] (1/255 of the travel, 0.016 mm of 4 mm), or when it is 0 or [`FULL`],
//!   so a release and a bottom-out are always exact ([`stores`]). Without it a Hall sensor's
//!   noise would write a sample per report for every finger resting on a half-pressed key
//!   \[untested\]. The band is ours and untuned.
//! - **Live.** [`LiveRule`]: the depth is live from the first report the keyboard sends until it
//!   is lost or found silent, which is [`SILENT_PRESSES`] presses of capture-set keys in the key
//!   track without a report since the first of them (a Razer board without Synapse). Where the
//!   track is not live the caps are drawn from the key track alone.
//!
//! The ids, the report layouts and the Razer and `NuPhy` key tables are written new from
//! `AnalogSense.js` (the `AnalogSense` JavaScript SDK, branch `senpai`), MIT, "Copyright (c) 2024
//! Calamity, Inc.". That the bytes of a real board match is \[untested\].

use bsp_model::clip::overlay::{KeyPos, KeySet};

/// The depth of a key that is bottomed out.
pub const FULL: u16 = u16::MAX;
/// The least change of a key's depth that is stored (module doc, Dead band).
pub const DEAD_BAND: u16 = FULL / 255;
/// The presses without a report after which a keyboard is silent (module doc, Live); ours.
pub const SILENT_PRESSES: u8 = 3;

/// A source value of `full_scale` steps as a depth.
pub fn depth_of(value: u32, full_scale: u32) -> u16 {
    if full_scale == 0 {
        return 0;
    }
    let (value, scale) = (u64::from(value.min(full_scale)), u64::from(full_scale));
    u16::try_from((value * u64::from(FULL) + scale / 2) / scale).unwrap_or(FULL)
}

/// The source value of `full_scale` steps a depth was made from.
pub fn value_of(depth: u16, full_scale: u32) -> u32 {
    let full = u64::from(FULL);
    let value = (u64::from(depth) * u64::from(full_scale) + full / 2) / full;
    u32::try_from(value).unwrap_or(full_scale)
}

/// Whether `new` is stored after `stored` (module doc, Dead band).
pub const fn stores(stored: u16, new: u16) -> bool {
    new != stored && (new == 0 || new == FULL || new.abs_diff(stored) >= DEAD_BAND)
}

/// Whether a depth track is live (module doc, Live).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveRule {
    live: bool,
    /// The presses since the last report, and the time of the first of them.
    presses: u8,
    first_press_ms: u32,
}

impl LiveRule {
    pub const fn is_live(self) -> bool {
        self.live
    }

    /// The keyboard sent a report. `true` when the track is live from here.
    pub const fn on_report(&mut self) -> bool {
        self.presses = 0;
        let was = self.live;
        self.live = true;
        !was
    }

    /// The key track stored a press of a capture-set key at `t_ms`. `Some(from)` when that
    /// finds the keyboard silent: the track is not live from `from`, the first press it did not
    /// answer.
    pub const fn on_press(&mut self, t_ms: u32) -> Option<u32> {
        if !self.live {
            return None;
        }
        if self.presses == 0 {
            self.first_press_ms = t_ms;
        }
        self.presses += 1;
        if self.presses < SILENT_PRESSES {
            return None;
        }
        (self.live, self.presses) = (false, 0);
        Some(self.first_press_ms)
    }

    /// The keyboard is gone. `true` when the track was live.
    pub const fn on_lost(&mut self) -> bool {
        let was = self.live;
        (self.live, self.presses) = (false, 0);
        was
    }
}

/// How a keyboard reports its depth: the layout of its input report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Protocol {
    /// Wooting's interface 2 (usage page `0xFF53`): four bytes a key, 10 bit.
    WootingV2,
    /// Wooting's interface 1 (usage page `0xFF54`): three bytes a key, 8 bit.
    WootingV1,
    /// Razer Huntsman V2 Analog and Mini Analog: report 7, two bytes a key, 8 bit.
    RazerV2,
    /// Razer Huntsman V3 Pro, Tenkeyless and Mini: report 11, three bytes a key, 8 bit.
    RazerV3,
    /// `NuPhy` HE: one key a report, 0 to 200.
    Nuphy,
    /// `NuPhy` Field75 HE V2: one key a report, its travel over the board's longest.
    NuphyTravel,
}

impl Protocol {
    /// The id of the input reports that carry the depth; `None` when the collection's reports
    /// have no id. The reader opens the collection that sends them and passes each report's id
    /// to [`Decoder::decode`].
    pub const fn report_id(self) -> Option<u8> {
        match self {
            Self::RazerV2 => Some(7),
            Self::RazerV3 => Some(11),
            Self::WootingV2 | Self::WootingV1 | Self::Nuphy | Self::NuphyTravel => None,
        }
    }

    /// Whether the board sends its depth only while Razer Synapse runs.
    pub const fn needs_synapse(self) -> bool {
        matches!(self, Self::RazerV2 | Self::RazerV3)
    }

    /// The order in which the reader takes one of several collections: the lowest first, so
    /// Wooting's interface 2 before its interface 1.
    pub const fn rank(self) -> u8 {
        match self {
            Self::WootingV2 => 0,
            Self::WootingV1 => 1,
            Self::RazerV2 | Self::RazerV3 | Self::Nuphy | Self::NuphyTravel => 2,
        }
    }
}

/// What identifies a HID collection: the device's ids and the collection's top-level usage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HidId {
    pub vendor: u16,
    pub product: u16,
    pub usage_page: u16,
    pub usage: u16,
}

/// What the recorder does with a keyboard's collection (module doc, Which keyboards).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Support {
    /// It sends its depth unasked: read it with this protocol's decoder.
    Read(Protocol),
    /// It answers only when asked: named in the settings, never opened for reports.
    AskedOnly,
}

/// What the collection `id` is; `None` for anything that is no keyboard with analog keys we
/// know. A Razer board is known by its device ids alone: its depth is in the collection whose
/// input reports carry [`Protocol::report_id`].
pub fn support(id: HidId) -> Option<Support> {
    const WOOTING: u16 = 0x31E3;
    const RAW_HID: (u16, u16) = (0xFF60, 0x61);
    let raw_hid = id.usage_page == RAW_HID.0 && id.usage == RAW_HID.1;
    let read = |protocol| Some(Support::Read(protocol));
    match (id.vendor, id.product) {
        (WOOTING, _) if id.usage_page == 0xFF53 => read(Protocol::WootingV2),
        // The Wooting One and Two under their old firmware have Atmel's vendor id.
        (WOOTING, _) | (0x03EB, 0xFF01 | 0xFF02) if id.usage_page == 0xFF54 => {
            read(Protocol::WootingV1)
        }
        (0x1532, 0x0266 | 0x0282) => read(Protocol::RazerV2),
        (0x1532, 0x02A6 | 0x02A7 | 0x02B0) => read(Protocol::RazerV3),
        (0x19F5, product) if id.usage_page == 1 && id.usage == 0 => {
            read(if product == 0x6132 { Protocol::NuphyTravel } else { Protocol::Nuphy })
        }
        // DrunkDeer; Redragon K709 HE.
        (0x352D, _) | (0x372E, 0x105B) if id.usage_page == 0xFF00 => Some(Support::AskedOnly),
        // Keychron Q1, Q3, Q5 and K2 HE; Lemokey P1 HE; Madlions MAD60HE, MAD68HE and MAD68R.
        (0x3434, 0x0B10..=0x0B12 | 0x0B30 | 0x0B50 | 0x0E20..=0x0E22)
        | (0x362D, 0x0610)
        | (0x373B, 0x1053..=0x1056 | 0x1058..=0x105A | 0x105C | 0x105D | 0x10A7)
            if raw_hid =>
        {
            Some(Support::AskedOnly)
        }
        _ => None,
    }
}

/// The key position of a HID usage on the keyboard page (module doc, Positions); `None` for a
/// usage without a scan code of its own (Pause) and for one that is no key.
pub fn position(usage: u16) -> Option<KeyPos> {
    /// The scan codes of the usages `0x04..=0x39`: the letters, the digits and the main block.
    const MAIN: [u8; 54] = [
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18,
        0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C, 0x02, 0x03, 0x04, 0x05,
        0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x1C, 0x01, 0x0E, 0x0F, 0x39, 0x0C, 0x0D, 0x1A, 0x1B,
        0x2B, 0x2B, 0x27, 0x28, 0x29, 0x33, 0x34, 0x35, 0x3A,
    ];
    let (code, extended) = match usage {
        0x04..=0x39 => (u16::from(*MAIN.get(usize::from(usage - 0x04))?), false),
        // F1 to F10, F11 and F12.
        0x3A..=0x43 => (0x3B + (usage - 0x3A), false),
        0x44 | 0x45 => (0x57 + (usage - 0x44), false),
        0x46 => (0x37, true),
        0x47 => (0x46, false),
        // Insert, Home, Page Up, Delete, End, Page Down, and the arrows right, left, down, up.
        0x49 => (0x52, true),
        0x4A => (0x47, true),
        0x4B => (0x49, true),
        0x4C => (0x53, true),
        0x4D => (0x4F, true),
        0x4E => (0x51, true),
        0x4F => (0x4D, true),
        0x50 => (0x4B, true),
        0x51 => (0x50, true),
        0x52 => (0x48, true),
        // The numpad: Num Lock, / * - + Enter, 1 to 9, 0 and the point.
        0x53 => (0x45, false),
        0x54 => (0x35, true),
        0x55 => (0x37, false),
        0x56 => (0x4A, false),
        0x57 => (0x4E, false),
        0x58 => (0x1C, true),
        0x59..=0x5B => (0x4F + (usage - 0x59), false),
        0x5C..=0x5E => (0x4B + (usage - 0x5C), false),
        0x5F..=0x61 => (0x47 + (usage - 0x5F), false),
        0x62 => (0x52, false),
        0x63 => (0x53, false),
        // The key right of the left Shift on an ISO board, and the menu key.
        0x64 => (0x56, false),
        0x65 => (0x5D, true),
        // The modifiers: left Ctrl, Shift, Alt, Meta, then the right ones.
        0xE0 => (0x1D, false),
        0xE1 => (0x2A, false),
        0xE2 => (0x38, false),
        0xE3 => (0x5B, true),
        0xE4 => (0x1D, true),
        0xE5 => (0x36, false),
        0xE6 => (0x38, true),
        0xE7 => (0x5C, true),
        _ => return None,
    };
    Some(KeyPos::new(code, extended))
}

/// The HID usage of a key code in a Razer report (`AnalogSense`'s table); 0 for none.
fn razer_usage(code: u8) -> u16 {
    /// The usages of the codes `0x01..=0x40`; 0 where the board has no key.
    const MAIN: [u8; 64] = [
        0x35, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2D, 0x2E, 0x00, 0x2A,
        0x2B, 0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13, 0x2F, 0x30, 0x00, 0x39,
        0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x31, 0x28, 0xE1, 0x64,
        0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38, 0x00, 0xE5, 0xE0, 0x00, 0xE2,
        0x2C, 0xE6, 0x00, 0xE4,
    ];
    match code {
        0x01..=0x40 => MAIN.get(usize::from(code - 0x01)).map_or(0, |usage| u16::from(*usage)),
        // Insert, Delete; Left; Home, End; Up, Down; Page Up, Page Down; Right.
        0x4B => 0x49,
        0x4C => 0x4C,
        0x4F => 0x50,
        0x50 => 0x4A,
        0x51 => 0x4D,
        0x53 => 0x52,
        0x54 => 0x51,
        0x55 => 0x4B,
        0x56 => 0x4E,
        0x59 => 0x4F,
        // The numpad, in the board's columns.
        0x5A => 0x53,
        0x5B => 0x5F,
        0x5C => 0x5C,
        0x5D => 0x59,
        0x5F => 0x54,
        0x60 => 0x60,
        0x61 => 0x5D,
        0x62 => 0x5A,
        0x63 => 0x62,
        0x64 => 0x55,
        0x65 => 0x61,
        0x66 => 0x5E,
        0x67 => 0x5B,
        0x68 => 0x63,
        0x69 => 0x56,
        0x6A => 0x57,
        0x6C => 0x58,
        // Escape; F1 to F12; Print Screen, Pause, Scroll Lock; left Meta; the menu key.
        0x6E => 0x29,
        0x70..=0x7B => 0x3A + u16::from(code - 0x70),
        0x7C => 0x46,
        0x7D => 0x48,
        0x7E => 0x47,
        0x7F => 0xE3,
        0x81 => 0x65,
        _ => 0,
    }
}

/// The HID usage of a key code in a `NuPhy` report: a modifier is one bit of the high byte,
/// every other key its usage (`AnalogSense`'s table); 0 for none.
const fn nuphy_usage(code: u16) -> u16 {
    match code {
        0x0100 => 0xE0,
        0x0200 => 0xE1,
        0x0400 => 0xE2,
        0x0800 => 0xE3,
        0x1000 => 0xE4,
        0x2000 => 0xE5,
        0x4000 => 0xE6,
        0x8000 => 0xE7,
        0x0001..=0x00FF => code,
        _ => 0,
    }
}

/// A big-endian `u16` at `at` of `data`; `None` past its end.
fn be_u16(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes(bytes.try_into().ok()?))
}

/// Decodes one keyboard's input reports (module doc, Decoders). One per opened device; it
/// allocates nothing.
#[derive(Clone, Copy, Debug)]
pub struct Decoder {
    protocol: Protocol,
    /// The keys the last report had not at rest.
    pressed: KeySet,
}

impl Decoder {
    pub const fn new(protocol: Protocol) -> Self {
        Self { protocol, pressed: KeySet::EMPTY }
    }

    pub const fn protocol(&self) -> Protocol {
        self.protocol
    }

    /// Decodes the input report with the id `report_id` (0 for a device without ids) and the
    /// bytes `data` after that id, and hands `key` every key the report says something about
    /// with its depth: the keys it names, and with 0 the keys the report before named and this
    /// one no longer does. `false` when the report carries no depth (another report id, a
    /// `NuPhy` report of another kind); nothing is handed out then.
    pub fn decode(&mut self, report_id: u8, data: &[u8], mut key: impl FnMut(KeyPos, u16)) -> bool {
        if self.protocol.report_id().is_some_and(|id| id != report_id) {
            return false;
        }
        let mut named = KeySet::EMPTY;
        let mut name = |usage: u16, depth: u16| {
            let Some(position) = position(usage) else { return };
            key(position, depth);
            if depth > 0 {
                named.insert(position);
            }
        };
        match self.protocol {
            Protocol::WootingV2 => {
                for &[_position, code, packed, high] in data.as_chunks::<4>().0 {
                    let namespace = u16::from((packed >> 2) & 0x0F);
                    let value = u32::from(high) << 2 | u32::from(packed >> 6);
                    if namespace == 0 && code == 0 {
                        break;
                    }
                    // A namespace other than 0 is a media key, which has no position.
                    if value != 0 && namespace == 0 {
                        name(u16::from(code), depth_of(value, 1023));
                    }
                }
            }
            Protocol::WootingV1 => {
                for &[high, low, value] in data.as_chunks::<3>().0 {
                    let usage = u16::from_be_bytes([high, low]);
                    if usage == 0 {
                        break;
                    }
                    name(usage, depth_of(u32::from(value), 255));
                }
            }
            Protocol::RazerV2 => {
                for &[code, value] in data.as_chunks::<2>().0 {
                    if code == 0 {
                        break;
                    }
                    name(razer_usage(code), depth_of(u32::from(value), 255));
                }
            }
            Protocol::RazerV3 => {
                // The third byte of a key is not understood; `AnalogSense` skips it too.
                for &[code, value, _unknown] in data.as_chunks::<3>().0 {
                    if code == 0 {
                        break;
                    }
                    name(razer_usage(code), depth_of(u32::from(value), 255));
                }
            }
            Protocol::Nuphy | Protocol::NuphyTravel => {
                return self.decode_nuphy(data, key);
            }
        }
        // A key that left the report is at rest.
        let before = self.pressed;
        self.pressed = named;
        for position in before.iter().filter(|position| !named.contains(*position)) {
            key(position, 0);
        }
        true
    }

    /// A `NuPhy` report: one key and its depth.
    fn decode_nuphy(&mut self, data: &[u8], mut key: impl FnMut(KeyPos, u16)) -> bool {
        if data.first() != Some(&0xA0) {
            return false;
        }
        let Some(position) = be_u16(data, 2).and_then(|code| position(nuphy_usage(code))) else {
            return false;
        };
        let depth = if self.protocol == Protocol::NuphyTravel {
            // The travel and the board's longest travel, in hundredths of a millimetre.
            let (Some(travel), Some(longest)) = (be_u16(data, 6), be_u16(data, 14)) else {
                return false;
            };
            depth_of(u32::from(travel), u32::from(longest))
        } else {
            let Some(value) = data.get(7) else { return false };
            depth_of(u32::from(*value), 200)
        };
        if depth > 0 {
            self.pressed.insert(position);
        } else {
            self.pressed.remove(position);
        }
        key(position, depth);
        true
    }

    /// The keyboard is gone: hands `key` every key the reports left not at rest, with 0.
    pub fn rest(&mut self, mut key: impl FnMut(KeyPos, u16)) {
        let pressed = std::mem::take(&mut self.pressed);
        for position in pressed.iter() {
            key(position, 0);
        }
    }
}

#[cfg(test)]
#[path = "analog_tests.rs"]
mod tests;
