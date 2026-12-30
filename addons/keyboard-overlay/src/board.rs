//! Where the caps sit: one fixed board on a grid of quarter key units.
//!
//! - **Fixed places.** Every key has one home: its place on an ANSI board by position (the
//!   function row, the main block with its row stagger, the bottom row and the arrow keys), and
//!   every mouse cap one in the mouse's group right of the arrows. Where the user puts a cap, and
//!   that no two share room, is the app's ([`backspin::layer`]).
//! - A key the board has no place for (the numpad, the navigation block) is no piece of it.
//! - **Groups.** Where the user picks keys they stand in groups a player looks for: letters,
//!   numbers, function keys, control keys, arrows, the mouse. The letters stand in the board's rows
//!   (Q to P, A to L, Z to M), each on a line of its own, and the digits 1 to 0 on one line before
//!   the symbols, so a key is found where the hand knows it.
//! - **Sets.** Minimal, Movement, Shooter, MOBA, MMO, Racing and Left hand: the keys of a kind of
//!   game.

use backspin::input::{Buttons, Key};
use backspin::layer::{Cell, Piece, PieceGroup, PieceSet};
use backspin::prelude::*;

/// What a cap of the keyboard shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Key(Key),
    Button(Buttons),
    WheelUp,
    WheelDown,
}

/// The bit of the second key of a scan code.
const SECOND: u16 = 0x8000;
pub const SPACE: Key = Key(0x39);
/// A usual key's side in quarter units.
const KEY: u8 = 4;
/// The same, for lengths.
pub const CELLS_PER_KEY: f32 = 4.0;
/// Where the mouse's group starts: two quarter units right of the arrow keys, which end at 74.
const MOUSE_X: u16 = 76;
/// The mouse's caps in the order they are listed: three buttons in a row, the side buttons under the
/// outer two and the wheel's two half-high caps between them.
const MOUSE: [(&str, Cap, Cell); 7] = [
    ("left", Cap::Button(Buttons::LEFT), Cell(MOUSE_X, 8, KEY, KEY)),
    ("right", Cap::Button(Buttons::RIGHT), Cell(MOUSE_X + 8, 8, KEY, KEY)),
    ("middle", Cap::Button(Buttons::MIDDLE), Cell(MOUSE_X + 4, 8, KEY, KEY)),
    ("x1", Cap::Button(Buttons::BACK), Cell(MOUSE_X, 12, KEY, KEY)),
    ("x2", Cap::Button(Buttons::FORWARD), Cell(MOUSE_X + 8, 12, KEY, KEY)),
    ("wheel_up", Cap::WheelUp, Cell(MOUSE_X + 4, 12, KEY, KEY / 2)),
    ("wheel_down", Cap::WheelDown, Cell(MOUSE_X + 4, 14, KEY, KEY / 2)),
];

/// What a piece's id stands for: `k17` is the key with the scan code 17.
pub fn cap_of(id: &str) -> Option<Cap> {
    if let Some((_, cap, _)) = MOUSE.iter().find(|(cap_id, ..)| *cap_id == id) {
        return Some(*cap);
    }
    id.strip_prefix('k')?.parse().ok().map(|code| Cap::Key(Key(code)))
}

fn id_of(key: Key) -> String {
    format!("k{}", key.0)
}

/// The board's cell of `key`: its row and its place in it; `None` for a key it does not have.
fn home(key: Key) -> Option<Cell> {
    let code = key.0 & !SECOND;
    // Keys of one row whose codes follow each other: the first one stands at `left`.
    let run = |first: u16, left: u16| left + u16::from(KEY) * (code - first);
    let (row, left, width) = if key.0 & SECOND != 0 {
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
    Some(Cell(left, row * u16::from(KEY), width, KEY))
}

/// Every key the board has a place for, by scan code, the second keys after the first ones.
fn keys() -> impl Iterator<Item = (Key, Cell)> {
    let codes = (0..0x80).chain(SECOND..SECOND + 0x80);
    codes.filter_map(|code| Some((Key(code), home(Key(code))?)))
}

/// The side of a key the board has twice (Shift, Ctrl, Alt, Win), for a name that tells the two
/// apart.
const fn side(key: Key) -> Option<&'static str> {
    const RIGHT: [u16; 3] = [0x1D | SECOND, 0x38 | SECOND, 0x5C | SECOND];
    match key.0 {
        0x2A | 0x1D | 0x38 | 0x805B => Some("left"),
        0x36 => Some("right"),
        code if code == RIGHT[0] || code == RIGHT[1] || code == RIGHT[2] => Some("right"),
        _ => None,
    }
}

/// Every cap: the keys, then the mouse's.
pub fn pieces() -> Vec<Piece> {
    let of_key = |(key, home): (Key, Cell)| {
        // What stands on the key is the clip's own.
        let label = "{key}";
        let (name, chip) = match side(key) {
            Some(side) => {
                (t!("cap.sided", side, key = label), t!("cap.sided_short", side, key = label))
            }
            None if key == SPACE => (t!("cap.space").to_owned(), t!("cap.space").to_owned()),
            None => (label.to_owned(), label.to_owned()),
        };
        Piece { id: id_of(key), key: Some(key), label: label.to_owned(), name, chip, home }
    };
    let of_mouse = |&(id, cap, home): &(&str, Cap, Cell)| {
        let (label, name) = match cap {
            Cap::Button(Buttons::LEFT) => ("LMB", "LMB"),
            Cap::Button(Buttons::RIGHT) => ("RMB", "RMB"),
            Cap::Button(Buttons::MIDDLE) => ("MMB", "MMB"),
            Cap::Button(Buttons::BACK) => ("M4", "M4"),
            Cap::Button(_) | Cap::Key(_) => ("M5", "M5"),
            // An arrow drawn as a shape.
            Cap::WheelUp => ("", t!("overlay.mouse.up")),
            Cap::WheelDown => ("", t!("overlay.mouse.down")),
        };
        let (label, name) = (label.to_owned(), name.to_owned());
        Piece { id: id.to_owned(), key: None, label, chip: name.clone(), name, home }
    };
    keys().map(of_key).chain(MOUSE.iter().map(of_mouse)).collect()
}

/// The group of a key where the user picks keys: letters, numbers, function keys, control keys,
/// arrows.
const fn group(key: Key) -> usize {
    match key.0 {
        0x10..=0x19 | 0x1E..=0x26 | 0x2C..=0x32 => 0,
        0x02..=0x0D | 0x1A | 0x1B | 0x27 | 0x28 | 0x29 | 0x2B | 0x33..=0x35 => 1,
        0x01 | 0x3B..=0x44 | 0x57 | 0x58 => 2,
        0x8048 | 0x804B | 0x804D | 0x8050 => 4,
        _ => 3,
    }
}

/// The groups the user picks keys from (module doc), each in the reading order of the board, the
/// mouse in its own.
pub fn groups() -> Vec<PieceGroup> {
    let mut members: Vec<Vec<(Key, Cell)>> = vec![Vec::new(); 5];
    for (key, home) in keys() {
        members[group(key)].push((key, home));
    }
    for caps in &mut members {
        caps.sort_by_key(|(_, home)| (home.1, home.0));
    }
    let ids = |caps: &[(Key, Cell)]| caps.iter().map(|(key, _)| id_of(*key)).collect::<Vec<_>>();
    let [letters, numbers, function, control, arrows] =
        [0, 1, 2, 3, 4].map(|at| std::mem::take(&mut members[at]));
    let rows = letters.chunk_by(|(_, cell), (_, next)| cell.1 == next.1).map(ids).collect();
    let is_digit = |(key, _): &(Key, Cell)| (0x02..=0x0B).contains(&key.0);
    let (digits, symbols): (Vec<_>, Vec<_>) = numbers.into_iter().partition(is_digit);
    let mouse = MOUSE.iter().map(|(id, ..)| (*id).to_owned()).collect();
    let group = |label: &str, lines| PieceGroup { label: label.to_owned(), lines };
    vec![
        group(t!("picker.letters"), rows),
        group(t!("picker.numbers"), vec![ids(&digits), ids(&symbols)]),
        group(t!("picker.function"), vec![ids(&function)]),
        group(t!("picker.control"), vec![ids(&control)]),
        group(t!("picker.arrows"), vec![ids(&arrows)]),
        group(t!("picker.mouse"), vec![mouse]),
    ]
}

/// The set for who chose none: the keys a default recording has.
pub const LEFT_HAND: &str = "left_hand";

/// W A S D.
const MINIMAL: &[u16] = &[0x11, 0x1E, 0x1F, 0x20];
/// W A S D, Shift, Ctrl and Space.
const MOVEMENT: &[u16] = &[0x11, 0x1D, 0x1E, 0x1F, 0x20, 0x2A, 0x39];
/// Movement with Q E R F G C V, 1 to 5 and Tab.
const SHOOTER: &[u16] = &[
    0x02, 0x03, 0x04, 0x05, 0x06, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x1D, 0x1E, 0x1F, 0x20, 0x21, 0x22,
    0x2A, 0x2E, 0x2F, 0x39,
];
/// Q W E R D F, 1 to 6, B and Space.
const MOBA: &[u16] =
    &[0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x10, 0x11, 0x12, 0x13, 0x20, 0x21, 0x30, 0x39];
/// 1 to 6, Q E R F T, W A S D, Shift, Tab and Space.
const MMO: &[u16] = &[
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x14, 0x1E, 0x1F, 0x20, 0x21,
    0x2A, 0x39,
];
/// W A S D, the arrows, Shift, Ctrl and Space.
const RACING: &[u16] = &[0x11, 0x1D, 0x1E, 0x1F, 0x20, 0x2A, 0x39, 0x8048, 0x804B, 0x804D, 0x8050];
/// The number row 1 to 6, Tab Q W E R T, Caps Lock A S D F G, left Shift Z X C V, left Ctrl, left
/// Alt and Space.
const LEFT: &[u16] = &[
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x14, 0x1D, 0x1E, 0x1F, 0x20,
    0x21, 0x22, 0x2A, 0x2C, 0x2D, 0x2E, 0x2F, 0x38, 0x39, 0x3A,
];

/// The sets of keys, each by scan code.
pub fn sets() -> Vec<PieceSet> {
    let set = |(id, label, keys): (&str, &str, &[u16])| PieceSet {
        id: id.to_owned(),
        label: label.to_owned(),
        pieces: keys.iter().map(|code| id_of(Key(*code))).collect(),
    };
    let sets = [
        ("minimal", t!("overlay.keys.minimal"), MINIMAL),
        ("movement", t!("overlay.keys.movement"), MOVEMENT),
        ("shooter", t!("overlay.keys.shooter"), SHOOTER),
        ("moba", "MOBA", MOBA),
        ("mmo", "MMO", MMO),
        ("racing", t!("overlay.keys.racing"), RACING),
        (LEFT_HAND, t!("overlay.keys.left_hand"), LEFT),
    ];
    sets.into_iter().map(set).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_is_known_by_its_id_and_every_set_and_group_names_pieces() {
        let pieces = pieces();
        assert_eq!(pieces.len(), 78 + MOUSE.len(), "the board's keys and the mouse's");
        for piece in &pieces {
            let cap = cap_of(&piece.id).unwrap();
            assert_eq!(piece.key, if let Cap::Key(key) = cap { Some(key) } else { None });
        }
        let is_piece = |id: &String| pieces.iter().any(|piece| piece.id == *id);
        for set in sets() {
            assert!(set.pieces.iter().all(is_piece), "{}", set.id);
        }
        let mut picked: Vec<String> =
            groups().into_iter().flat_map(|group| group.lines).flatten().collect();
        assert_eq!(picked.len(), pieces.len());
        picked.sort();
        picked.dedup();
        assert!(picked.len() == pieces.len() && picked.iter().all(is_piece), "each in one group");
        assert_eq!((cap_of("k"), cap_of("k99999"), cap_of("up")), (None, None, None));
    }
}
