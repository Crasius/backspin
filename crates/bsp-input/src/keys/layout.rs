//! Where the keys stand: one fixed board on a grid of quarter key units. Every key has its place on
//! an ANSI board by position: the function row, the main block with its row stagger, the bottom row
//! and the arrow keys. A key the board has no place for (the numpad, the navigation block) is not on
//! it: the keys to record are the board's (`ui_widgets::controls::keyboard::board_keys`).

use bsp_model::clip::overlay::{CapCell, KeyPos};

use super::label::{KeyNames, label};

/// A usual key's side in quarter units.
const KEY: u8 = 4;

/// One key with its cell and what it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub key: KeyPos,
    pub cell: CapCell,
    pub label: String,
}

/// Keys at their places, the first column and the first row being theirs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub keys: Vec<Placed>,
    /// The width and height of the box around the keys in quarter units.
    pub width: u16,
    pub height: u16,
}

/// The board's cell of `key`: its row and its place in it; `None` for a key it does not have.
fn board(key: KeyPos) -> Option<CapCell> {
    let code = u16::from(key.make_code());
    let run = |first: u16, x: u16| x + u16::from(KEY) * (code - first);
    let (row, x, w) = if key.is_extended() {
        match code {
            0x5B => (5, 5, 5),
            0x38 => (5, 40, 5),
            0x5C => (5, 45, 5),
            0x5D => (5, 50, 5),
            0x1D => (5, 55, 5),
            0x48 => (4, 66, KEY),
            0x4B => (5, 62, KEY),
            0x50 => (5, 66, KEY),
            0x4D => (5, 70, KEY),
            _ => return None,
        }
    } else {
        match code {
            0x01 => (0, 0, KEY),
            0x3B..=0x3E => (0, run(0x3B, 8), KEY),
            0x3F..=0x42 => (0, run(0x3F, 26), KEY),
            0x43 | 0x44 => (0, run(0x43, 44), KEY),
            0x57 | 0x58 => (0, run(0x57, 52), KEY),
            0x29 => (1, 0, KEY),
            0x02..=0x0D => (1, run(0x02, 4), KEY),
            0x0E => (1, 52, 8),
            0x0F => (2, 0, 6),
            0x10..=0x1B => (2, run(0x10, 6), KEY),
            0x2B => (2, 54, 6),
            0x3A => (3, 0, 7),
            0x1E..=0x28 => (3, run(0x1E, 7), KEY),
            0x1C => (3, 51, 9),
            0x2A => (4, 0, 9),
            0x2C..=0x35 => (4, run(0x2C, 9), KEY),
            0x36 => (4, 49, 11),
            0x1D => (5, 0, 5),
            0x38 => (5, 10, 5),
            0x39 => (5, 15, 25),
            _ => return None,
        }
    };
    Some(CapCell { x, y: row * u16::from(KEY), w, h: KEY })
}

/// Every key the board has a place for, in the order of the key table.
pub fn every_key() -> impl Iterator<Item = KeyPos> {
    (0..=u8::MAX).map(KeyPos::from_index).filter(|key| board(*key).is_some())
}

/// Places `keys` on the board, named as on a US one, cut to the box around them.
pub fn arrange(keys: impl IntoIterator<Item = KeyPos>) -> Layout {
    let names = KeyNames::default();
    let placed = |key| Some(Placed { key, cell: board(key)?, label: label(key, &names) });
    let mut keys: Vec<Placed> = keys.into_iter().filter_map(placed).collect();
    let left = keys.iter().map(|key| key.cell.x).min().unwrap_or(0);
    let top = keys.iter().map(|key| key.cell.y).min().unwrap_or(0);
    let (mut width, mut height) = (0, 0);
    for Placed { cell, .. } in &mut keys {
        (cell.x, cell.y) = (cell.x - left, cell.y - top);
        (width, height) = (width.max(cell.right()), height.max(cell.bottom()));
    }
    Layout { keys, width, height }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_keep_their_places_on_the_board_inside_the_box_around_them() {
        let numpad = KeyPos::new(0x47, false);
        let few = arrange([KeyPos::W, KeyPos::A, KeyPos::S, KeyPos::D, numpad]);
        let at: Vec<_> = few.keys.iter().map(|key| (&*key.label, key.cell.x, key.cell.y)).collect();
        assert_eq!(at, [("W", 3, 0), ("A", 0, 4), ("S", 4, 4), ("D", 8, 4)], "no numpad on it");
        assert_eq!((few.width, few.height), (12, 8));
        let whole = arrange(every_key());
        assert_eq!((whole.keys.len(), whole.width, whole.height), (78, 74, 24));
    }
}
