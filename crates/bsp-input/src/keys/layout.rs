//! Where the caps sit: one fixed board on a grid of quarter key units.
//!
//! - **Fixed places.** Every key has one home: its place on an ANSI board by position (the
//!   function row, the main block with its row stagger, the bottom row and the arrow keys), and
//!   every mouse cap one in the mouse's group right of the arrows. A cap never moves against the
//!   others: hiding a key leaves its place free, and showing it again puts it back there.
//! - **Own places.** The user can give any cap a place and size of their own
//!   (`KeysPart::places`), which wins over its home ([`cell_of`]) and holds just as firmly.
//!   [`set_place`] keeps only the places that differ from the home. Two shown caps never share
//!   room: the editor refuses a drop onto another cap ([`is_free`]), and a cap that comes to show
//!   on room a shown cap has, by any way (the key picker, a preset, a file of an older build),
//!   goes to the nearest free spot ([`resolved`], [`free_spot`]) while that room is taken. That
//!   spot is drawn, never stored: an own place exists only for a key the user moved or sized,
//!   so a preset shows its keys at their homes and a key pushed aside goes home again
//!   once its room is free. Storing such spots made each one an own
//!   place that outranked the next key's home, and edit by edit the whole board wandered off.
//! - **The part's extent** is the box around the caps it shows: the board is cut to it, so W A S D
//!   alone is a small part without an empty margin, and the caps keep their places inside it.
//! - A key the board has no place for (the numpad, the navigation block) is not drawn: the
//!   capture set offers only the board's keys (`ui_widgets::controls::keyboard::board_keys`).

pub use bsp_model::clip::overlay::CapCell;
use bsp_model::clip::overlay::{Cap, CapKey, CapPlace, KeyPos, MouseCap};

use super::label::{KeyNames, label};

/// A usual key's side in quarter units.
const KEY: u8 = 4;
/// Where the mouse's group starts: two quarter units right of the arrow keys, which end at 74.
const MOUSE_X: u16 = 76;

/// One cap with its cell and what it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedCap {
    pub key: CapKey,
    pub cell: CapCell,
    pub label: String,
}

/// The caps of a keyboard part on their grid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub caps: Vec<PlacedCap>,
    /// The width and height of the box around the caps in quarter units; the part's aspect.
    pub width: u16,
    pub height: u16,
    /// Where the box's top left corner stands on the whole board, in quarter units: what a
    /// caller keeps a part's caps in place on screen with while caps come and go.
    pub origin: (u16, u16),
}

impl Layout {
    /// The part's width over its height.
    pub fn aspect(&self) -> f32 {
        f32::from(self.width.max(1)) / f32::from(self.height.max(1))
    }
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

/// The cell of a mouse cap in the mouse's group: the three buttons in a row, the side buttons
/// under the outer two and the wheel's two half-high caps between them.
const fn mouse(cap: MouseCap) -> CapCell {
    let (x, y, h) = match cap {
        MouseCap::Left => (0, 8, KEY),
        MouseCap::Middle => (4, 8, KEY),
        MouseCap::Right => (8, 8, KEY),
        MouseCap::X1 => (0, 12, KEY),
        MouseCap::WheelUp => (4, 12, KEY / 2),
        MouseCap::WheelDown => (4, 14, KEY / 2),
        MouseCap::X2 => (8, 12, KEY),
    };
    CapCell { x: MOUSE_X + x, y, w: KEY, h }
}

/// The fixed place of `key` on the whole board (module doc, Fixed places).
pub fn home(key: CapKey) -> Option<CapCell> {
    match key {
        CapKey::Key(key) => board(key),
        CapKey::Mouse(cap) => Some(mouse(cap)),
    }
}

/// The side of a key the board has twice (Shift, Ctrl, Alt, Win), for a name that tells the two
/// apart: "Left" or "Right"; `None` for every other key.
pub fn side(key: KeyPos) -> Option<&'static str> {
    match (key.make_code(), key.is_extended()) {
        (0x2A | 0x1D | 0x38, false) | (0x5B, true) => Some("Left"),
        (0x36, false) | (0x1D | 0x38 | 0x5C, true) => Some("Right"),
        _ => None,
    }
}

/// Every cap the board has a place for: its keys in the order of the key table, then the mouse's.
pub fn every_cap() -> impl Iterator<Item = CapKey> {
    let keys = (0..=u8::MAX).map(KeyPos::from_index).filter(|key| board(*key).is_some());
    keys.map(CapKey::Key).chain(MouseCap::ALL.map(CapKey::Mouse))
}

/// Where `key` stands: its own place in `places`, else its home; `None` for a key the board
/// has no place for.
pub fn cell_of(key: CapKey, places: &[CapPlace]) -> Option<CapCell> {
    let home = home(key)?;
    Some(places.iter().find(|place| place.key == key).map_or(home, |place| place.cell))
}

/// Gives `key` the cell `cell`: an own place in `places`, or none when `cell` is its home (module
/// doc, Own places).
pub fn set_place(places: &mut Vec<CapPlace>, key: CapKey, cell: CapCell) {
    places.retain(|place| place.key != key);
    if home(key).is_some_and(|home| home != cell) {
        places.push(CapPlace { key, cell });
    }
}

/// Whether `cell` shares no room with any of `taken`.
pub fn is_free(cell: CapCell, taken: &[CapCell]) -> bool {
    !taken.iter().any(|other| cell.overlaps(*other))
}

/// The free spot nearest `cell` for a cap of its size in [`CapCell::ROOM`], by rings of quarter
/// steps around it; `cell` itself when it is free, and when the room has no free spot.
pub fn free_spot(cell: CapCell, taken: &[CapCell]) -> CapCell {
    if is_free(cell, taken) {
        return cell;
    }
    let (most_x, most_y) =
        (CapCell::ROOM.0 - u16::from(cell.w), CapCell::ROOM.1 - u16::from(cell.h));
    let reach = i32::from(CapCell::ROOM.0.max(CapCell::ROOM.1));
    let mut best: Option<(i32, CapCell)> = None;
    for ring in 1..=reach {
        for dy in -ring..=ring {
            for dx in -ring..=ring {
                if dx.abs() != ring && dy.abs() != ring {
                    continue;
                }
                let (Ok(x), Ok(y)) =
                    (u16::try_from(i32::from(cell.x) + dx), u16::try_from(i32::from(cell.y) + dy))
                else {
                    continue;
                };
                let spot = CapCell { x, y, ..cell };
                let way = dx * dx + dy * dy;
                if x <= most_x
                    && y <= most_y
                    && is_free(spot, taken)
                    && best.is_none_or(|(known, _)| way < known)
                {
                    best = Some((way, spot));
                }
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map_or(cell, |(_, spot)| spot)
}

/// The cells of `caps` (the shown ones) with no two on the same room (module doc, Own places):
/// the caps with a place of the user's own claim their room first, then those at home whose home
/// is free, each in the order of `caps`; a cap whose room is taken goes to the nearest spot no
/// other cap has. In the order of `caps`; a key the board has no place for is left out.
pub fn resolved(caps: &[Cap], places: &[CapPlace]) -> Vec<(CapKey, CapCell)> {
    let is_own = |key: CapKey| places.iter().any(|place| place.key == key);
    let cells: Vec<(CapKey, CapCell)> =
        caps.iter().filter_map(|cap| Some((cap.key, cell_of(cap.key, places)?))).collect();
    let mut found: Vec<Option<CapCell>> = vec![None; cells.len()];
    let mut taken: Vec<CapCell> = Vec::with_capacity(cells.len());
    // Own places first, then free homes; what is left moves.
    for pass in [true, false] {
        for (index, (key, cell)) in cells.iter().enumerate() {
            if found[index].is_none() && is_own(*key) == pass && is_free(*cell, &taken) {
                found[index] = Some(*cell);
                taken.push(*cell);
            }
        }
    }
    for (index, (_, cell)) in cells.iter().enumerate() {
        if found[index].is_none() {
            let spot = free_spot(*cell, &taken);
            found[index] = Some(spot);
            taken.push(spot);
        }
    }
    cells.iter().zip(found).map(|((key, cell), spot)| (*key, spot.unwrap_or(*cell))).collect()
}

/// Places `caps` at their places (`places`, else their homes, none on another's room:
/// [`resolved`]) on the whole board, without cutting; `names` gives the keys their labels.
pub fn on_board(caps: &[Cap], places: &[CapPlace], names: &KeyNames) -> Vec<PlacedCap> {
    resolved(caps, places)
        .into_iter()
        .map(|(key, cell)| {
            let own = caps.iter().find(|cap| cap.key == key).and_then(|cap| cap.label.clone());
            PlacedCap { key, cell, label: own.unwrap_or_else(|| label(key, names)) }
        })
        .collect()
}

/// Places `caps` at their places (`places`, else their homes), cut to the box around them
/// (module doc); `names` gives the keys their labels.
pub fn arrange(caps: &[Cap], places: &[CapPlace], names: &KeyNames) -> Layout {
    let found = on_board(caps, places, names);
    let left = found.iter().map(|cap| cap.cell.x).min().unwrap_or(0);
    let top = found.iter().map(|cap| cap.cell.y).min().unwrap_or(0);
    let mut layout = Layout { origin: (left, top), ..Layout::default() };
    for mut cap in found {
        cap.cell.x -= left;
        cap.cell.y -= top;
        layout.width = layout.width.max(cap.cell.right());
        layout.height = layout.height.max(cap.cell.bottom());
        layout.caps.push(cap);
    }
    layout
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::overlay::{CapPreset, KeysPart};

    use super::*;

    /// A cap's cell as x, y, width and height.
    type Cell = (u16, u16, u8, u8);

    fn at(layout: &Layout, key: KeyPos) -> Cell {
        let cap = layout.caps.iter().find(|cap| cap.key == CapKey::Key(key)).unwrap();
        (cap.cell.x, cap.cell.y, cap.cell.w, cap.cell.h)
    }

    fn of(preset: CapPreset) -> Layout {
        arrange(&preset.caps(), &[], &KeyNames::default())
    }

    /// Each preset's extent is the box around its keys on the real board: Minimal is W over
    /// A S D and nothing else, Racing reaches over to the arrows.
    #[test]
    fn each_presets_extent_is_the_box_around_its_keys_on_the_board() {
        let extent = |preset| {
            let layout = of(preset);
            (layout.caps.len(), layout.width, layout.height)
        };
        assert_eq!(extent(CapPreset::Minimal), (4, 12, 8));
        assert_eq!(extent(CapPreset::Movement), (7, 40, 16));
        assert_eq!(extent(CapPreset::Shooter), (20, 40, 20));
        assert_eq!(extent(CapPreset::Moba), (14, 36, 20));
        assert_eq!(extent(CapPreset::Mmo), (18, 40, 20));
        assert_eq!(extent(CapPreset::Racing), (11, 74, 16));
        assert_eq!(extent(CapPreset::LeftHand), (26, 40, 20));
        let minimal = of(CapPreset::Minimal);
        assert_eq!(at(&minimal, KeyPos::W), (3, 0, 4, 4), "W over the gap of A and S");
        assert_eq!(at(&minimal, KeyPos::A), (0, 4, 4, 4));
        assert_eq!(minimal.origin, (7, 8), "A's left edge and W's row on the board");
        // Shift added to Minimal: at its place left of and under A's row, the others stay.
        let mut caps = CapPreset::Minimal.caps();
        caps.push(Cap::of(CapKey::Key(KeyPos::LEFT_SHIFT)));
        let more = arrange(&caps, &[], &KeyNames::default());
        assert_eq!(at(&more, KeyPos::LEFT_SHIFT), (0, 8, 9, 4));
        assert_eq!(at(&more, KeyPos::A), (7, 4, 4, 4));
        assert_eq!(at(&more, KeyPos::W), (10, 0, 4, 4));
    }

    /// Regression: hiding Tab and showing it again put it in a free cell. Now no
    /// cap moves against another, whatever shows.
    #[test]
    fn a_hidden_key_shown_again_is_back_at_its_place_and_no_cap_moves_against_another() {
        let all = CapPreset::LeftHand.caps();
        let before = arrange(&all, &[], &KeyNames::default());
        let hidden: Vec<Cap> =
            all.iter().filter(|cap| cap.key != CapKey::Key(KeyPos::TAB)).cloned().collect();
        let without = arrange(&hidden, &[], &KeyNames::default());
        assert_eq!((without.width, without.height), (before.width, before.height), "Caps holds");
        let mut again = hidden;
        again.push(Cap::of(CapKey::Key(KeyPos::TAB)));
        let after = arrange(&again, &[], &KeyNames::default());
        assert_eq!(at(&after, KeyPos::TAB), at(&before, KeyPos::TAB));
        for cap in &before.caps {
            let CapKey::Key(key) = cap.key else { continue };
            assert_eq!(at(&after, key), at(&before, key), "{key:?}");
        }
    }

    /// The user's own places: a wide Space widens the part's extent, Q moved
    /// one key right stays there while it is hidden and shown again and under another preset,
    /// and a place set back to the home is no place of its own.
    #[test]
    fn an_own_place_wins_over_the_home_and_holds_through_hide_show_and_presets() {
        let (space, q) = (CapKey::Key(KeyPos::SPACE), CapKey::Key(KeyPos::Q));
        let mut places = Vec::new();
        set_place(&mut places, space, CapCell { x: 15, y: 20, w: 45, h: 4 });
        set_place(&mut places, q, CapCell { x: 10, y: 8, w: 4, h: 4 });
        assert_eq!(places.len(), 2);
        let all = CapPreset::LeftHand.caps();
        let layout = arrange(&all, &places, &KeyNames::default());
        assert_eq!((layout.width, layout.height), (60, 20), "Space reaches 15 + 45 quarters");
        assert_eq!(at(&layout, KeyPos::SPACE), (15, 16, 45, 4));
        assert_eq!(at(&layout, KeyPos::Q), (10, 4, 4, 4), "one key right");
        let hidden: Vec<Cap> = all.iter().filter(|cap| cap.key != q).cloned().collect();
        let mut again = hidden;
        again.push(Cap::of(q));
        let after = arrange(&again, &places, &KeyNames::default());
        assert_eq!(at(&after, KeyPos::Q), (10, 4, 4, 4), "hidden and shown: it stays");
        let shooter = arrange(&CapPreset::Shooter.caps(), &places, &KeyNames::default());
        assert_eq!(at(&shooter, KeyPos::Q), (10, 4, 4, 4), "another preset: it stays");
        // Back home: the place is dropped, so only places that differ are stored.
        set_place(&mut places, q, home(q).unwrap());
        assert_eq!(places.iter().map(|place| place.key).collect::<Vec<_>>(), [space]);
    }

    /// Two shown caps never share room: a cell onto another is not free, and a key shown again
    /// whose place is taken goes to the nearest free spot.
    #[test]
    fn a_taken_place_is_not_free_and_the_nearest_free_spot_is_beside_it() {
        let w = home(CapKey::Key(KeyPos::W)).unwrap();
        let q = home(CapKey::Key(KeyPos::Q)).unwrap();
        assert!(!is_free(CapCell { x: q.x + 1, ..q }, &[w]), "a quarter right of Q is on W");
        assert!(is_free(q, &[w]), "Q and W touch");
        let spot = free_spot(w, &[w, q]);
        assert!(is_free(spot, &[w, q]) && spot != w, "{spot:?}");
        let way =
            (i32::from(spot.x) - i32::from(w.x)).abs() + (i32::from(spot.y) - i32::from(w.y)).abs();
        assert_eq!(way, 4, "a key's side away: {spot:?}");
        assert_eq!(free_spot(q, &[w]), q, "a free place stays");
    }

    /// Regression: D placed on F's home, then Shooter, which shows F, put two shown caps on one
    /// room. D keeps the place the user gave it, F goes to the nearest free spot, and no two caps
    /// share room. F's spot is drawn, not stored.
    #[test]
    fn a_cap_shown_on_a_taken_room_goes_to_the_nearest_free_spot() {
        let (d, f) = (CapKey::Key(KeyPos::D), CapKey::Key(KeyPos::F));
        let mut places = Vec::new();
        set_place(&mut places, d, home(f).unwrap());
        let caps = CapPreset::Shooter.caps();
        let found = resolved(&caps, &places);
        assert_eq!(found.len(), caps.len());
        for (index, (key, cell)) in found.iter().enumerate() {
            for (other, room) in &found[index + 1..] {
                assert!(!cell.overlaps(*room), "{key:?} {cell:?} on {other:?} {room:?}");
            }
        }
        let at = |key| found.iter().find(|(known, _)| *known == key).unwrap().1;
        assert_eq!(at(d), home(f).unwrap(), "D stays where the user put it");
        assert_ne!(at(f), home(f).unwrap(), "F moves off D");
        assert_eq!(
            at(f),
            free_spot(
                home(f).unwrap(),
                &found
                    .iter()
                    .filter(|(key, _)| *key != f)
                    .map(|(_, cell)| *cell)
                    .collect::<Vec<_>>()
            )
        );
        let drawn = arrange(&caps, &places, &KeyNames::default());
        assert_eq!(drawn.caps.len(), caps.len(), "the drawing takes the same cells");
        assert_eq!(places.len(), 1, "only D, the key the user moved, has a place");
        assert_eq!(resolved(&caps, &places), found, "the same spots every time they are drawn");
        let without_d: Vec<Cap> = caps.iter().filter(|cap| cap.key != d).cloned().collect();
        let freed = resolved(&without_d, &places);
        assert!(freed.contains(&(f, home(f).unwrap())), "D hidden: F is back home");
    }

    /// Regression: Shooter after Left hand showed Tab
    /// over the digits, W half a row under Q and E, C V and X stacked aside. Picking a preset
    /// stores no place, and with none every key of every preset stands at its home on the board:
    /// Q W E R on one row, A S D F G on the next, C V on Z's row.
    #[test]
    fn a_preset_picked_after_another_shows_every_key_at_home_and_stores_no_place() {
        let mut part = KeysPart::default();
        assert_eq!(part.preset, CapPreset::LeftHand);
        for preset in
            [CapPreset::Shooter, CapPreset::LeftHand, CapPreset::Racing, CapPreset::Shooter]
        {
            part.preset = preset;
            part.caps = None;
            assert!(part.places.is_empty(), "{preset:?}: picking it stores no place");
            for (key, cell) in resolved(&part.shown(), &part.places) {
                assert_eq!(Some(cell), home(key), "{preset:?}: {key:?} at home");
            }
        }
        let row = |keys: &[KeyPos]| -> Vec<u16> {
            let found = resolved(&part.shown(), &part.places);
            let y = |key: KeyPos| found.iter().find(|cap| cap.0 == CapKey::Key(key)).unwrap().1.y;
            keys.iter().map(|key| y(*key)).collect()
        };
        assert_eq!(row(&[KeyPos::Q, KeyPos::W, KeyPos::E, KeyPos::R]), [8; 4]);
        assert_eq!(row(&[KeyPos::A, KeyPos::S, KeyPos::D, KeyPos::F, KeyPos::G]), [12; 5]);
        let z_row = home(CapKey::Key(KeyPos::Z)).unwrap().y;
        assert_eq!(row(&[KeyPos::C, KeyPos::V]), [z_row; 2]);
        assert_eq!(row(&[KeyPos::TAB]), [8], "Tab on Q's row, not over the digits");
        assert_eq!(row(&[KeyPos::DIGIT_1]), [4]);
    }

    /// One key the user moved stays the one place through every preset: the keys it pushes aside
    /// are drawn at the nearest free spot under each preset and never become places of their own,
    /// so they cannot push the next key aside in turn.
    #[test]
    fn one_moved_key_stays_the_only_place_through_preset_changes() {
        let (d, f) = (CapKey::Key(KeyPos::D), CapKey::Key(KeyPos::F));
        let mut part = KeysPart::default();
        set_place(&mut part.places, d, home(f).unwrap());
        let moved = part.places.clone();
        for preset in CapPreset::ALL.into_iter().chain(CapPreset::ALL) {
            part.preset = preset;
            part.caps = None;
            assert_eq!(part.places, moved, "{preset:?}: only D");
            let found = resolved(&part.shown(), &part.places);
            for (index, (key, cell)) in found.iter().enumerate() {
                for (other, room) in &found[index + 1..] {
                    assert!(!cell.overlaps(*room), "{preset:?}: {key:?} on {other:?}");
                }
                let pushed =
                    found.iter().any(|(other, room)| *other == d && home(*key) == Some(*room));
                if *key != d && !pushed {
                    assert_eq!(Some(*cell), home(*key), "{preset:?}: {key:?} at home");
                }
            }
        }
    }

    #[test]
    fn the_mouse_sits_right_of_the_arrows_and_a_key_off_the_board_is_not_drawn() {
        let caps = [
            Cap::of(CapKey::Key(KeyPos::W)),
            Cap { key: CapKey::Mouse(MouseCap::Left), label: Some("Fire".to_owned()) },
            Cap::of(CapKey::Key(KeyPos::new(0x47, false))),
        ];
        let layout = arrange(&caps, &[], &KeyNames::default());
        let found: Vec<_> =
            layout.caps.iter().map(|cap| (cap.label.as_str(), cap.cell.x, cap.cell.y)).collect();
        assert_eq!(found, [("W", 0, 0), ("Fire", 66, 0)], "the numpad's 7 has no place");
        assert_eq!((layout.width, layout.height), (70, 4));
        let every: Vec<CapKey> = every_cap().collect();
        assert_eq!(every.len(), 78 + MouseCap::ALL.len(), "the board's keys and the mouse's");
        assert!(every.iter().all(|key| home(*key).is_some()));
        assert_eq!(
            (side(KeyPos::LEFT_SHIFT), side(KeyPos::RIGHT_SHIFT)),
            (Some("Left"), Some("Right"))
        );
        assert_eq!((side(KeyPos::new(0x1D, true)), side(KeyPos::W)), (Some("Right"), None));
        let board =
            arrange(&every.into_iter().map(Cap::of).collect::<Vec<_>>(), &[], &KeyNames::default());
        assert_eq!((board.width, board.height), (88, 24), "the whole board");
    }
}
