//! Where the keys stand: every key has one place on one board, measured in quarters of a key, until
//! the user gives it another (`crate::arranged`). What is shown never moves a key against the
//! others; the layer is cut to the box around its keys.

use backspin::input::{Buttons, Key};

/// What one cap shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cap {
    Key(Key),
    /// A mouse button, by its bit.
    Button(u8),
    WheelUp,
    WheelDown,
}

/// A place on the board: from the left, from the top, how wide and how high.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub x: u8,
    pub y: u8,
    pub wide: u8,
    pub high: u8,
}

const SECOND: u16 = 0x8000;
/// A row of keys of the usual size that stand side by side: the first code, how many, and where the
/// first stands.
const RUNS: [(u16, u16, u8, u8); 9] = [
    (0x3B, 4, 8, 0),
    (0x3F, 4, 26, 0),
    (0x43, 2, 44, 0),
    (0x57, 2, 52, 0),
    (0x02, 12, 4, 4),
    (0x10, 12, 6, 8),
    (0x1E, 11, 7, 12),
    (0x2C, 10, 9, 16),
    (0x01, 1, 0, 0),
];
/// The others: the code, the place and the width.
const OTHERS: [(u16, u8, u8, u8); 21] = [
    (0x29, 0, 4, 4),
    (0x0E, 52, 4, 8),
    (0x0F, 0, 8, 6),
    (0x2B, 54, 8, 6),
    (0x3A, 0, 12, 7),
    (0x1C, 51, 12, 9),
    (0x2A, 0, 16, 9),
    (0x36, 49, 16, 11),
    (0x1D, 0, 20, 5),
    (0x5B | SECOND, 5, 20, 5),
    (0x38, 10, 20, 5),
    (0x39, 15, 20, 25),
    (0x38 | SECOND, 40, 20, 5),
    (0x5C | SECOND, 45, 20, 5),
    (0x5D | SECOND, 50, 20, 5),
    (0x1D | SECOND, 55, 20, 5),
    (0x48 | SECOND, 66, 16, 4),
    (0x4B | SECOND, 62, 20, 4),
    (0x50 | SECOND, 66, 20, 4),
    (0x4D | SECOND, 70, 20, 4),
    // No key: it ends the list at an even number of rows.
    (0, 0, 0, 0),
];
pub const SPACE: Key = Key(0x39);
/// The mouse stands right of the arrows.
const MOUSE: [(Cap, u8, u8, u8); 7] = [
    (Cap::Button(Buttons::LEFT.0), 76, 8, 4),
    (Cap::Button(Buttons::MIDDLE.0), 80, 8, 4),
    (Cap::Button(Buttons::RIGHT.0), 84, 8, 4),
    (Cap::Button(Buttons::BACK.0), 76, 12, 4),
    (Cap::WheelUp, 80, 12, 2),
    (Cap::WheelDown, 80, 14, 2),
    (Cap::Button(Buttons::FORWARD.0), 84, 12, 4),
];

/// Every cap with its place, row by row.
pub fn all() -> Vec<(Cap, Cell)> {
    let runs = RUNS.iter().flat_map(|&(first, count, x, y)| {
        (0_u8..).zip(first..first + count).map(move |(at, code)| {
            (Cap::Key(Key(code)), Cell { x: x + 4 * at, y, wide: 4, high: 4 })
        })
    });
    let others = OTHERS.iter().filter(|own| own.3 > 0);
    let others =
        others.map(|&(code, x, y, wide)| (Cap::Key(Key(code)), Cell { x, y, wide, high: 4 }));
    let mouse = MOUSE.iter().map(|&(cap, x, y, high)| (cap, Cell { x, y, wide: 4, high }));
    let mut all: Vec<_> = runs.chain(others).chain(mouse).collect();
    all.sort_by_key(|(_, cell)| (cell.y, cell.x));
    all
}

/// Where a cap stands on a keyboard, or beside it.
pub fn home(cap: Cap) -> Option<Cell> {
    all().into_iter().find(|(own, _)| *own == cap).map(|(_, cell)| cell)
}

/// What a mouse cap reads; the wheel's show an arrow.
pub const fn button_name(button: u8) -> &'static str {
    match Buttons(button) {
        Buttons::LEFT => "LMB",
        Buttons::RIGHT => "RMB",
        Buttons::MIDDLE => "MMB",
        Buttons::BACK => "M4",
        _ => "M5",
    }
}

const MINIMAL: &[u16] = &[0x11, 0x1E, 0x1F, 0x20];
const MOVEMENT: &[u16] = &[0x11, 0x1E, 0x1F, 0x20, 0x2A, 0x1D, 0x39];
const SHOOTER: &[u16] = &[
    0x02, 0x03, 0x04, 0x05, 0x06, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x2A,
    0x2E, 0x2F, 0x1D, 0x39,
];
const MOBA: &[u16] =
    &[0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x10, 0x11, 0x12, 0x13, 0x20, 0x21, 0x30, 0x39];
const MMO: &[u16] = &[
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x14, 0x1E, 0x1F, 0x20, 0x21,
    0x2A, 0x39,
];
const RACING: &[u16] = &[0x11, 0x1E, 0x1F, 0x20, 0x2A, 0x1D, 0x39, 0x8048, 0x804B, 0x8050, 0x804D];
const LEFT_HAND: &[u16] = &[
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x14, 0x3A, 0x1E, 0x1F, 0x20,
    0x21, 0x22, 0x2A, 0x2C, 0x2D, 0x2E, 0x2F, 0x1D, 0x38, 0x39,
];

/// The keys of a set the user can pick; none for the user's own.
pub const fn set(own: crate::look::Keys) -> Option<&'static [u16]> {
    use crate::look::Keys;
    Some(match own {
        Keys::LeftHand => LEFT_HAND,
        Keys::Minimal => MINIMAL,
        Keys::Movement => MOVEMENT,
        Keys::Shooter => SHOOTER,
        Keys::Moba => MOBA,
        Keys::Mmo => MMO,
        Keys::Racing => RACING,
        Keys::Own => return None,
    })
}
