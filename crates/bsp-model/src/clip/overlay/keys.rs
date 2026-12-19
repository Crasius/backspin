//! The keys of the input overlay: a key by its position on the board, the caps a keyboard part
//! shows and where each one sits.
//!
//! - **By position.** A [`KeyPos`] is a key's scan code (set 1, the make code Raw Input reports)
//!   with its E0 bit, so "WASD" is the same four keys on a QWERTZ or an AZERTY board. What the
//!   cap reads comes from the virtual key the clip's track kept beside it (`bsp-input`).
//! - **Sets.** A [`KeySet`] is a fixed 256-bit set of positions: the capture set of the recording
//!   settings and the tables of the capture. It is a `Copy` value, so the recording settings stay
//!   `Copy`, and it is a sorted list of numbers in a file.
//! - **Caps.** A [`CapKey`] is what one cap shows: a key, a mouse button or a wheel direction
//!   (the last two come from the mouse track). A [`Cap`] adds the user's label. Every key has
//!   one home on the board (`bsp_input::keys::layout`), so hiding a key and showing it again
//!   puts it back where it was.
//! - **Places.** The user can give any cap a place and a size of their own on the board's
//!   grid of quarter key units ([`CapPlace`], [`CapCell`]): Space as wide as they like, Q one
//!   key further right. Such a place belongs to the key, not to the caps shown, so it holds
//!   while the key is hidden and shown again and while another preset is picked. Only places
//!   that differ from the home are kept (the UI drops one that goes back home), and only for a
//!   key the user moved or sized: picking a preset, showing a key or loading an older file
//!   never writes one.
//! - **Presets.** A [`CapPreset`] is a set of shown keys for a kind of game (Minimal, Movement,
//!   Shooter, MOBA, MMO, Racing, Left hand, the default). A preset is apart from the look: a
//!   look's preset never changes which caps show.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A key by its position: the scan code's low seven bits and the E0 prefix as bit 15, the form
/// the companion file stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KeyPos(u16);

impl KeyPos {
    /// The E0 prefix in [`KeyPos::bits`].
    pub const E0: u16 = 0x8000;

    pub const ESCAPE: Self = Self(0x01);
    pub const DIGIT_1: Self = Self(0x02);
    pub const DIGIT_2: Self = Self(0x03);
    pub const DIGIT_3: Self = Self(0x04);
    pub const DIGIT_4: Self = Self(0x05);
    pub const DIGIT_5: Self = Self(0x06);
    pub const DIGIT_6: Self = Self(0x07);
    pub const TAB: Self = Self(0x0F);
    pub const Q: Self = Self(0x10);
    pub const W: Self = Self(0x11);
    pub const E: Self = Self(0x12);
    pub const R: Self = Self(0x13);
    pub const T: Self = Self(0x14);
    pub const ENTER: Self = Self(0x1C);
    pub const LEFT_CTRL: Self = Self(0x1D);
    pub const A: Self = Self(0x1E);
    pub const S: Self = Self(0x1F);
    pub const D: Self = Self(0x20);
    pub const F: Self = Self(0x21);
    pub const G: Self = Self(0x22);
    pub const LEFT_SHIFT: Self = Self(0x2A);
    pub const Z: Self = Self(0x2C);
    pub const X: Self = Self(0x2D);
    pub const C: Self = Self(0x2E);
    pub const V: Self = Self(0x2F);
    pub const B: Self = Self(0x30);
    pub const RIGHT_SHIFT: Self = Self(0x36);
    pub const LEFT_ALT: Self = Self(0x38);
    pub const SPACE: Self = Self(0x39);
    pub const CAPS_LOCK: Self = Self(0x3A);
    pub const ARROW_UP: Self = Self(0x48 | Self::E0);
    pub const ARROW_LEFT: Self = Self(0x4B | Self::E0);
    pub const ARROW_RIGHT: Self = Self(0x4D | Self::E0);
    pub const ARROW_DOWN: Self = Self(0x50 | Self::E0);

    /// The key of a Raw Input report: its `MakeCode` and whether `RI_KEY_E0` is set.
    pub const fn new(make_code: u16, e0: bool) -> Self {
        Self((make_code & 0x7f) | if e0 { Self::E0 } else { 0 })
    }

    /// The key a file or a settings list names; bits that are no part of a position are dropped.
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits & (Self::E0 | 0x7f))
    }

    pub const fn bits(self) -> u16 {
        self.0
    }

    /// The scan code without its prefix.
    pub const fn make_code(self) -> u8 {
        (self.0 & 0x7f) as u8
    }

    pub const fn is_extended(self) -> bool {
        self.0 & Self::E0 != 0
    }

    /// The key's place in a table of 256: the scan code, plus 128 with the E0 prefix.
    pub const fn index(self) -> u8 {
        self.make_code() | if self.is_extended() { 0x80 } else { 0 }
    }

    /// The key at `index` of such a table.
    pub const fn from_index(index: u8) -> Self {
        Self::new(index as u16 & 0x7f, index & 0x80 != 0)
    }
}

/// A set of key positions (module doc, Sets).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct KeySet([u64; 4]);

impl KeySet {
    pub const EMPTY: Self = Self([0; 4]);

    /// The left-hand game keys by position (ours): the number row 1 to 6, Tab Q W E R T,
    /// Caps Lock A S D F G, left Shift Z X C V, left Ctrl, left Alt and Space; 26 keys.
    pub const LEFT_HAND: Self = Self::of(&[
        KeyPos::DIGIT_1,
        KeyPos::DIGIT_2,
        KeyPos::DIGIT_3,
        KeyPos::DIGIT_4,
        KeyPos::DIGIT_5,
        KeyPos::DIGIT_6,
        KeyPos::TAB,
        KeyPos::Q,
        KeyPos::W,
        KeyPos::E,
        KeyPos::R,
        KeyPos::T,
        KeyPos::CAPS_LOCK,
        KeyPos::A,
        KeyPos::S,
        KeyPos::D,
        KeyPos::F,
        KeyPos::G,
        KeyPos::LEFT_SHIFT,
        KeyPos::Z,
        KeyPos::X,
        KeyPos::C,
        KeyPos::V,
        KeyPos::LEFT_CTRL,
        KeyPos::LEFT_ALT,
        KeyPos::SPACE,
    ]);

    /// The set of `keys`.
    pub const fn of(keys: &[KeyPos]) -> Self {
        let mut set = Self::EMPTY;
        let mut at = 0;
        while at < keys.len() {
            set = set.with(keys[at]);
            at += 1;
        }
        set
    }

    /// The set with `key` in it.
    #[must_use]
    pub const fn with(mut self, key: KeyPos) -> Self {
        let index = key.index();
        self.0[(index >> 6) as usize] |= 1 << (index & 63);
        self
    }

    pub const fn contains(&self, key: KeyPos) -> bool {
        let index = key.index();
        self.0[(index >> 6) as usize] & (1 << (index & 63)) != 0
    }

    pub fn insert(&mut self, key: KeyPos) {
        *self = self.with(key);
    }

    pub fn remove(&mut self, key: KeyPos) {
        let index = key.index();
        self.0[usize::from(index >> 6)] &= !(1 << (index & 63));
    }

    pub fn clear(&mut self) {
        *self = Self::EMPTY;
    }

    pub fn len(&self) -> usize {
        self.0.iter().map(|word| word.count_ones() as usize).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0 == [0; 4]
    }

    /// The keys of the set, by their place in the table.
    pub fn iter(&self) -> impl Iterator<Item = KeyPos> + '_ {
        (0..=u8::MAX).map(KeyPos::from_index).filter(|key| self.contains(*key))
    }
}

impl Serialize for KeySet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de> Deserialize<'de> for KeySet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let keys = Vec::<u16>::deserialize(deserializer)?;
        Ok(keys.into_iter().fold(Self::EMPTY, |set, bits| set.with(KeyPos::from_bits(bits))))
    }
}

/// What a cap shows beside a key: a mouse button or a direction of the wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseCap {
    Left,
    Right,
    Middle,
    /// Mouse button 4 (back).
    X1,
    /// Mouse button 5 (forward).
    X2,
    WheelUp,
    WheelDown,
}

impl MouseCap {
    pub const ALL: [Self; 7] =
        [Self::Left, Self::Right, Self::Middle, Self::X1, Self::X2, Self::WheelUp, Self::WheelDown];

    /// The words on the cap; a wheel cap has none, it shows an arrow drawn as a shape.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "LMB",
            Self::Right => "RMB",
            Self::Middle => "MMB",
            Self::X1 => "M4",
            Self::X2 => "M5",
            Self::WheelUp | Self::WheelDown => "",
        }
    }

    /// The name in a list or a tooltip.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Left => "Left mouse button",
            Self::Right => "Right mouse button",
            Self::Middle => "Middle mouse button",
            Self::X1 => "Mouse button 4",
            Self::X2 => "Mouse button 5",
            Self::WheelUp => "Wheel up",
            Self::WheelDown => "Wheel down",
        }
    }
}

/// What one cap of the keyboard part shows (module doc, Caps).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapKey {
    Key(KeyPos),
    Mouse(MouseCap),
}

/// One cap the user shows: what it shows and their label; `None` reads the key's name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cap {
    pub key: CapKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl Cap {
    /// The most characters of a user's label (ours): a cap is a few letters wide.
    pub const MAX_LABEL_CHARS: usize = 12;

    /// The cap of `key` under the key's name.
    pub const fn of(key: CapKey) -> Self {
        Self { key, label: None }
    }
}

/// A cap's cell on the board's grid of quarter key units: its top left corner and its size. A
/// usual key is four wide and four high. In a file it is the list `[x, y, w, h]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "(u16, u16, u8, u8)", into = "(u16, u16, u8, u8)")]
pub struct CapCell {
    pub x: u16,
    pub y: u16,
    pub w: u8,
    pub h: u8,
}

impl CapCell {
    /// The room a cap may stand in, in quarter units: the board (88 by 24 with the mouse's
    /// group), two key units more to its right and four below it (ours).
    pub const ROOM: (u16, u16) = (96, 40);
    /// A cap's narrowest side and its widest and highest, in quarter units (ours): half a key,
    /// sixteen keys across (wider than any Space) and four keys down.
    pub const MIN_SIDE: u8 = 2;
    pub const MAX_WIDTH: u8 = 64;
    pub const MAX_HEIGHT: u8 = 16;

    pub fn right(self) -> u16 {
        self.x + u16::from(self.w)
    }

    pub fn bottom(self) -> u16 {
        self.y + u16::from(self.h)
    }

    /// Whether the two cells share any room; touching edges do not.
    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// The cell with its sides in their bounds and the whole cell in [`CapCell::ROOM`].
    #[must_use]
    pub fn normalized(self) -> Self {
        let w = self.w.clamp(Self::MIN_SIDE, Self::MAX_WIDTH);
        let h = self.h.clamp(Self::MIN_SIDE, Self::MAX_HEIGHT);
        Self {
            x: self.x.min(Self::ROOM.0 - u16::from(w)),
            y: self.y.min(Self::ROOM.1 - u16::from(h)),
            w,
            h,
        }
    }
}

impl From<(u16, u16, u8, u8)> for CapCell {
    fn from((x, y, w, h): (u16, u16, u8, u8)) -> Self {
        Self { x, y, w, h }
    }
}

impl From<CapCell> for (u16, u16, u8, u8) {
    fn from(cell: CapCell) -> Self {
        (cell.x, cell.y, cell.w, cell.h)
    }
}

/// The user's own place and size of one cap (module doc, Places): it wins over the key's
/// home on the board, whether the cap shows or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CapPlace {
    pub key: CapKey,
    pub cell: CapCell,
}

/// A preset set of shown caps for a kind of game (module doc, Presets). Every preset shows its
/// keys at their places on the board; none moves a cap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapPreset {
    /// W A S D.
    Minimal,
    /// W A S D, Shift, Ctrl and Space. The first build's layout Compact showed these keys too.
    #[serde(alias = "compact")]
    Movement,
    /// Movement with Q E R F G C V, 1 to 5 and Tab.
    Shooter,
    /// Q W E R D F, 1 to 6, B and Space.
    Moba,
    /// 1 to 6, Q E R F T, W A S D, Shift, Tab and Space.
    Mmo,
    /// W A S D, the arrows, Shift, Ctrl and Space.
    Racing,
    /// The 26 keys of the default capture set.
    #[default]
    LeftHand,
}

const MINIMAL: [KeyPos; 4] = [KeyPos::W, KeyPos::A, KeyPos::S, KeyPos::D];

const MOVEMENT: [KeyPos; 7] = [
    KeyPos::W,
    KeyPos::A,
    KeyPos::S,
    KeyPos::D,
    KeyPos::LEFT_SHIFT,
    KeyPos::LEFT_CTRL,
    KeyPos::SPACE,
];

const SHOOTER: [KeyPos; 20] = [
    KeyPos::DIGIT_1,
    KeyPos::DIGIT_2,
    KeyPos::DIGIT_3,
    KeyPos::DIGIT_4,
    KeyPos::DIGIT_5,
    KeyPos::TAB,
    KeyPos::Q,
    KeyPos::W,
    KeyPos::E,
    KeyPos::R,
    KeyPos::A,
    KeyPos::S,
    KeyPos::D,
    KeyPos::F,
    KeyPos::G,
    KeyPos::LEFT_SHIFT,
    KeyPos::C,
    KeyPos::V,
    KeyPos::LEFT_CTRL,
    KeyPos::SPACE,
];

const MOBA: [KeyPos; 14] = [
    KeyPos::DIGIT_1,
    KeyPos::DIGIT_2,
    KeyPos::DIGIT_3,
    KeyPos::DIGIT_4,
    KeyPos::DIGIT_5,
    KeyPos::DIGIT_6,
    KeyPos::Q,
    KeyPos::W,
    KeyPos::E,
    KeyPos::R,
    KeyPos::D,
    KeyPos::F,
    KeyPos::B,
    KeyPos::SPACE,
];

const MMO: [KeyPos; 18] = [
    KeyPos::DIGIT_1,
    KeyPos::DIGIT_2,
    KeyPos::DIGIT_3,
    KeyPos::DIGIT_4,
    KeyPos::DIGIT_5,
    KeyPos::DIGIT_6,
    KeyPos::TAB,
    KeyPos::Q,
    KeyPos::W,
    KeyPos::E,
    KeyPos::R,
    KeyPos::T,
    KeyPos::A,
    KeyPos::S,
    KeyPos::D,
    KeyPos::F,
    KeyPos::LEFT_SHIFT,
    KeyPos::SPACE,
];

const RACING: [KeyPos; 11] = [
    KeyPos::W,
    KeyPos::A,
    KeyPos::S,
    KeyPos::D,
    KeyPos::LEFT_SHIFT,
    KeyPos::LEFT_CTRL,
    KeyPos::SPACE,
    KeyPos::ARROW_UP,
    KeyPos::ARROW_LEFT,
    KeyPos::ARROW_DOWN,
    KeyPos::ARROW_RIGHT,
];

impl CapPreset {
    pub const ALL: [Self; 7] = [
        Self::Minimal,
        Self::Movement,
        Self::Shooter,
        Self::Moba,
        Self::Mmo,
        Self::Racing,
        Self::LeftHand,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Minimal => "Minimal",
            Self::Movement => "Movement",
            Self::Shooter => "Shooter",
            Self::Moba => "MOBA",
            Self::Mmo => "MMO",
            Self::Racing => "Racing",
            Self::LeftHand => "Left hand",
        }
    }

    /// The keys the preset shows.
    pub fn keys(self) -> KeySet {
        match self {
            Self::Minimal => KeySet::of(&MINIMAL),
            Self::Movement => KeySet::of(&MOVEMENT),
            Self::Shooter => KeySet::of(&SHOOTER),
            Self::Moba => KeySet::of(&MOBA),
            Self::Mmo => KeySet::of(&MMO),
            Self::Racing => KeySet::of(&RACING),
            Self::LeftHand => KeySet::LEFT_HAND,
        }
    }

    /// The preset's caps, by their place in the key table.
    pub fn caps(self) -> Vec<Cap> {
        self.keys().iter().map(|key| Cap::of(CapKey::Key(key))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each preset shows the user's chosen keys; Left hand is exactly the default capture set,
    /// and a file of the first build names its layouts the way this one reads them.
    #[test]
    fn each_preset_shows_its_genres_keys_and_old_layout_names_still_read() {
        let count = |preset: CapPreset| preset.keys().len();
        let counts = CapPreset::ALL.map(count);
        assert_eq!(counts, [4, 7, 20, 14, 18, 11, 26]);
        assert_eq!(CapPreset::LeftHand.keys(), KeySet::LEFT_HAND);
        assert!(CapPreset::Racing.keys().contains(KeyPos::ARROW_LEFT));
        assert!(CapPreset::Moba.keys().contains(KeyPos::B));
        let shooter = CapPreset::Shooter.keys();
        assert!(CapPreset::Movement.keys().iter().all(|key| shooter.contains(key)));
        assert_eq!(CapPreset::default(), CapPreset::LeftHand);
        assert_eq!(serde_json::to_string(&CapPreset::LeftHand).unwrap(), "\"left_hand\"");
        let read = |name: &str| serde_json::from_str::<CapPreset>(name).unwrap();
        assert_eq!(read("\"compact\""), CapPreset::Movement, "the first build's Compact");
        assert_eq!(read("\"movement\""), CapPreset::Movement);
        assert_eq!(CapPreset::Minimal.caps().len(), 4);
    }

    /// A place is four numbers in a file, and a hand-edited one comes back into its bounds.
    #[test]
    fn a_cell_is_a_short_list_and_keeps_its_sides_and_the_room() {
        let place = CapPlace {
            key: CapKey::Key(KeyPos::SPACE),
            cell: CapCell { x: 15, y: 20, w: 40, h: 4 },
        };
        let json = serde_json::to_string(&place).unwrap();
        assert_eq!(json, r#"{"key":{"key":57},"cell":[15,20,40,4]}"#);
        assert_eq!(serde_json::from_str::<CapPlace>(&json).unwrap(), place);
        let wild = CapCell { x: 500, y: 500, w: 200, h: 0 }.normalized();
        assert_eq!(wild, CapCell { x: 32, y: 38, w: 64, h: 2 });
        let a = CapCell { x: 0, y: 0, w: 4, h: 4 };
        assert!(!a.overlaps(CapCell { x: 4, ..a }), "touching edges");
        assert!(a.overlaps(CapCell { x: 3, y: 3, ..a }));
    }

    #[test]
    fn a_position_keeps_its_prefix_through_the_table_index_and_the_file_bits() {
        let right_ctrl = KeyPos::new(0x1D, true);
        assert_ne!(right_ctrl, KeyPos::LEFT_CTRL);
        assert_eq!((right_ctrl.index(), KeyPos::LEFT_CTRL.index()), (0x9D, 0x1D));
        assert_eq!(KeyPos::from_index(right_ctrl.index()), right_ctrl);
        assert_eq!(KeyPos::from_bits(right_ctrl.bits()), right_ctrl);
        assert_eq!(KeyPos::from_bits(0xFFFF), KeyPos::new(0x7F, true), "stray bits are dropped");
        assert_eq!(KeyPos::new(0x11D, false), KeyPos::LEFT_CTRL, "a make code is seven bits");
    }

    #[test]
    fn the_default_capture_set_holds_the_26_left_hand_keys_and_is_a_sorted_list_in_a_file() {
        let set = KeySet::LEFT_HAND;
        assert_eq!(set.len(), 26);
        assert!(set.contains(KeyPos::W) && set.contains(KeyPos::SPACE));
        assert!(!set.contains(KeyPos::ENTER) && !set.contains(KeyPos::RIGHT_SHIFT));
        let json = serde_json::to_string(&set).unwrap();
        assert!(json.starts_with("[2,3,4,5,6,7,15,"), "{json}");
        assert_eq!(serde_json::from_str::<KeySet>(&json).unwrap(), set);
        let mut own = KeySet::EMPTY;
        own.insert(KeyPos::new(0x1D, true));
        own.insert(KeyPos::W);
        own.remove(KeyPos::W);
        assert_eq!(own.iter().collect::<Vec<_>>(), [KeyPos::new(0x1D, true)]);
        assert_eq!(serde_json::to_string(&own).unwrap(), "[32797]");
    }
}
