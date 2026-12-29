//! Where the pieces of a layer stand (`backspin_contract::layer::Pieces`: the caps of a keyboard):
//! on one fixed board with a grid of quarter units.
//!
//! - **Fixed places.** Every piece has one home, which the add-on says. A piece never moves against
//!   the others: hiding one leaves its place free, and showing it again puts it back there.
//! - **Own places.** The user can give any piece a place and size of their own ([`Shows::places`]),
//!   which wins over its home ([`cell_of`]) and holds just as firmly. [`set_place`] keeps only the
//!   places that differ from the home. Two shown pieces never share room: the editor refuses a drop
//!   onto another one ([`is_free`]), and a piece that comes to show on room a shown one has, by any
//!   way (the picker, a set, a file of an older build), goes to the nearest free spot ([`resolved`],
//!   [`free_spot`]) while that room is taken. That spot is drawn, never stored: an own place exists
//!   only for a piece the user moved or sized, so a set shows its pieces at their homes and one
//!   pushed aside goes home again once its room is free. Storing such spots made each one an own
//!   place that outranked the next one's home, and edit by edit the whole board wandered off.
//! - **The layer's extent** is the box around the pieces it shows: the board is cut to it, so four
//!   keys alone are a small layer without an empty margin, and the pieces keep their places in it.
//! - A piece the add-on does not have (any more) is not drawn.

use backspin_contract::layer::{Cell, Pieces};
use bsp_model::clip::overlay::{CapCell, LayerLook, Piece, PiecePlace};

/// A piece of a layer: its place in [`Pieces::all`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PieceKey(u16);

impl PieceKey {
    pub(crate) fn new(index: usize) -> Self {
        Self(u16::try_from(index).unwrap_or(u16::MAX))
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// The piece `id` of `all`.
    pub fn of(all: &Pieces, id: &str) -> Option<Self> {
        all.all.iter().position(|own| own.id == id).map(Self::new)
    }

    /// Its id in `all`.
    pub fn id(self, all: &Pieces) -> &str {
        all.all.get(self.index()).map_or("", |own| own.id.as_str())
    }
}

/// A shown piece with the user's label; `None` reads the add-on's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub key: PieceKey,
    pub label: Option<String>,
}

impl Named {
    /// A label's most characters.
    const MAX_LABEL_CHARS: usize = 12;

    pub const fn of(key: PieceKey) -> Self {
        Self { key, label: None }
    }
}

/// The user's own place and size of a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    pub key: PieceKey,
    pub cell: CapCell,
}

/// What a layer of pieces shows, as the user chose it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shows {
    /// The pieces the user chose ("Custom"); `None` while a set shows.
    pub own: Option<Vec<Named>>,
    pub places: Vec<Moved>,
    /// The set's, for while the user chose none.
    set: Vec<Named>,
}

impl Shows {
    /// Reads `look`.
    pub fn of(all: &Pieces, look: &LayerLook) -> Self {
        let named = |own: &Piece| {
            Some(Named { key: PieceKey::of(all, &own.id)?, label: own.label.clone() })
        };
        let moved =
            |own: &PiecePlace| Some(Moved { key: PieceKey::of(all, &own.id)?, cell: own.cell });
        let set = set_of(all, look).and_then(|at| all.sets.get(at));
        let in_set = set.into_iter().flat_map(|set| &set.pieces);
        Self {
            own: look.pieces.as_ref().map(|own| own.iter().filter_map(named).collect()),
            places: look.places.iter().filter_map(moved).collect(),
            set: in_set.filter_map(|id| PieceKey::of(all, id)).map(Named::of).collect(),
        }
    }

    /// The pieces that show: the user's own, else the set's.
    pub fn shown(&self) -> &[Named] {
        self.own.as_ref().unwrap_or(&self.set)
    }

    /// The user's own place of `key`; `None` while it stands at home.
    pub fn place_of(&self, key: PieceKey) -> Option<CapCell> {
        self.places.iter().find(|place| place.key == key).map(|place| place.cell)
    }

    /// Writes it into `look`, in its bounds: each piece once, the labels trimmed and cut.
    pub(crate) fn write(self, all: &Pieces, look: &mut LayerLook) {
        let label = |label: Option<String>| {
            let label = label?;
            let cut: String = label.trim().chars().take(Named::MAX_LABEL_CHARS).collect();
            let cut = cut.trim_end();
            (!cut.is_empty()).then(|| cut.to_owned())
        };
        let mut seen = Vec::new();
        let mut fresh = |key: PieceKey| {
            let is_fresh = !seen.contains(&key);
            seen.push(key);
            is_fresh
        };
        look.pieces = self.own.map(|own| {
            let own = own.into_iter().filter(|own| fresh(own.key));
            own.map(|own| Piece { id: own.key.id(all).to_owned(), label: label(own.label) })
                .collect()
        });
        let places = self.places.into_iter();
        look.places = places
            .map(|own| PiecePlace { id: own.key.id(all).to_owned(), cell: own.cell.normalized() })
            .collect();
    }
}

/// The place in [`Pieces::sets`] of the set `look` shows, or would without the user's own pieces.
pub fn set_of(all: &Pieces, look: &LayerLook) -> Option<usize> {
    let at = |id: &str| all.sets.iter().position(|set| set.id == id);
    at(&look.set).or_else(|| at(&all.set))
}

/// A piece where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub key: PieceKey,
    pub cell: CapCell,
}

/// The pieces of a layer on their grid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub pieces: Vec<Placed>,
    /// The width and height of the box around the pieces in quarter units; the layer's aspect.
    pub width: u16,
    pub height: u16,
    /// Where the box's top left corner stands on the whole board, in quarter units: what a
    /// caller keeps a layer's pieces in place on screen with while pieces come and go.
    pub origin: (u16, u16),
}

pub(crate) const fn cell(Cell(x, y, w, h): Cell) -> CapCell {
    CapCell { x, y, w, h }
}

/// The fixed place of `key` on the whole board (module doc, Fixed places).
pub fn home(all: &Pieces, key: PieceKey) -> Option<CapCell> {
    all.all.get(key.index()).map(|own| cell(own.home))
}

/// Where `key` stands: its own place in `places`, else its home.
pub fn cell_of(all: &Pieces, key: PieceKey, places: &[Moved]) -> Option<CapCell> {
    let home = home(all, key)?;
    Some(places.iter().find(|place| place.key == key).map_or(home, |place| place.cell))
}

/// Gives `key` the cell `cell`: an own place in `places`, or none when `cell` is its home (module
/// doc, Own places).
pub fn set_place(all: &Pieces, places: &mut Vec<Moved>, key: PieceKey, cell: CapCell) {
    places.retain(|place| place.key != key);
    if home(all, key).is_some_and(|home| home != cell) {
        places.push(Moved { key, cell });
    }
}

/// Whether `cell` shares no room with any of `taken`.
pub fn is_free(cell: CapCell, taken: &[CapCell]) -> bool {
    !taken.iter().any(|other| cell.overlaps(*other))
}

/// The free spot nearest `cell` for a piece of its size in [`CapCell::ROOM`], by rings of quarter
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

/// The cells of `shown` with no two on the same room (module doc, Own places): the pieces with a
/// place of the user's own claim their room first, then those at home whose home is free, each in
/// the order of `shown`; a piece whose room is taken goes to the nearest spot no other one has. In
/// the order of `shown`.
pub fn resolved(all: &Pieces, shown: &[Named], places: &[Moved]) -> Vec<Placed> {
    let is_own = |key: PieceKey| places.iter().any(|place| place.key == key);
    let cells: Vec<(PieceKey, CapCell)> =
        shown.iter().filter_map(|own| Some((own.key, cell_of(all, own.key, places)?))).collect();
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
    let spots = cells.iter().zip(found);
    spots.map(|((key, cell), spot)| Placed { key: *key, cell: spot.unwrap_or(*cell) }).collect()
}

/// Places `shown` at their places (`places`, else their homes, none on another's room:
/// [`resolved`]), cut to the box around them (module doc).
pub fn arrange(all: &Pieces, shown: &[Named], places: &[Moved]) -> Layout {
    let found = resolved(all, shown, places);
    let left = found.iter().map(|own| own.cell.x).min().unwrap_or(0);
    let top = found.iter().map(|own| own.cell.y).min().unwrap_or(0);
    let mut layout = Layout { origin: (left, top), ..Layout::default() };
    for mut own in found {
        own.cell.x -= left;
        own.cell.y -= top;
        layout.width = layout.width.max(own.cell.right());
        layout.height = layout.height.max(own.cell.bottom());
        layout.pieces.push(own);
    }
    layout
}

#[cfg(test)]
#[path = "pieces_tests.rs"]
mod tests;
