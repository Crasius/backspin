//! A profile's digits laid onto the cells of a tick: which cells each number would light at one
//! place, size and stretch ([`Laid`]), and which number the lit cells are ([`Laid::read`]).

use bsp_model::detect::ClassMasks;

use crate::profile::{Align, CountsForm, CountsSide, CountsSpec, TextMask};

/// Rows and columns of the window around a number at most: the columns are the bits of a word, the
/// rows hold the tallest digit a profile's scales make (the loader checks both).
pub const ROWS: usize = 36;
pub const COLUMNS: i32 = 64;
/// The numbers a form is read as: 0 to 10, the most players a side of a match the profile is for.
pub const VALUES: usize = 11;
/// The brightness levels at most: every class a profile may have.
pub const LEVELS: usize = bsp_model::detect::MAX_CLASSES;
/// The free cells kept around the digits: they are dark when the digits are what is lit.
const RING: i32 = 1;

/// Scores this close to each other, in percent, do not tell two numbers apart: a cell or two.
const CLOSE: i32 = 5;

/// How much of a cell a glyph covers, in four steps. A cell at least `CORE` covered is lit by the
/// glyph, one at most `TRACE` covered is dark; what lies between depends on the picture's
/// smoothing and is asked for nothing.
const TRACE: f32 = 0.10;
const QUARTER: f32 = 0.25;
const CORE: f32 = 0.60;
const MOST: f32 = 0.75;

/// A mask as bit rows, `x = 0` in bit 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glyph {
    width: i32,
    rows: Vec<u64>,
}

impl Glyph {
    /// The mask's bits; `None` for one wider than a word.
    pub fn of(mask: &TextMask) -> Option<Self> {
        if mask.width() > 64 || mask.width() == 0 || mask.height() == 0 {
            return None;
        }
        let row =
            |y| (0..mask.width()).filter(|x| mask.get(*x, y)).fold(0_u64, |row, x| row | 1 << x);
        Some(Self { width: i32::from(mask.width()), rows: (0..mask.height()).map(row).collect() })
    }

    /// The mask's columns.
    pub const fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        i32::try_from(self.rows.len()).unwrap_or(i32::MAX)
    }

    /// Whether the mask's cell is lit; false outside it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_lit(&self, x: i32, y: i32) -> bool {
        let row = usize::try_from(y).ok().and_then(|y| self.rows.get(y));
        (0..self.width).contains(&x) && row.is_some_and(|row| row >> x & 1 == 1)
    }

    /// The lit share of the box of mask cells `[x0, x1) x [y0, y1)`, of which a part may lie
    /// outside the mask.
    fn cover(&self, x: [i32; 2], y: [i32; 2]) -> f32 {
        let whole = (x[1] - x[0]) * (y[1] - y[0]);
        let (left, right) = (x[0].max(0), x[1].min(self.width));
        if whole <= 0 || left >= right {
            return 0.0;
        }
        let bits = (u64::MAX >> (64 - (right - left))) << left;
        let inside = usize::try_from(y[0].max(0)).unwrap_or(0)
            ..usize::try_from(y[1].max(0)).unwrap_or(0).min(self.rows.len());
        let lit: u32 =
            self.rows.get(inside).unwrap_or_default().iter().map(|r| (r & bits).count_ones()).sum();
        #[expect(clippy::cast_precision_loss, reason = "at most the few thousand cells of a mask")]
        {
            lit as f32 / whole as f32
        }
    }
}

/// Where a form stands: its size, its stretch and the row of its digits' upper edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Cells per unit of the form, across and down.
    pub across: f32,
    pub down: f32,
    /// The row of the digits' upper edge.
    pub top: i32,
    /// The column of the frame's middle.
    pub middle: f32,
}

/// The nearest whole cell; the coordinates stay within a few grid widths.
#[expect(clippy::cast_possible_truncation, reason = "a cell of a grid of at most 2048")]
const fn cell(at: f32) -> i32 {
    at.round() as i32
}

/// The columns of a number, by the units from its pen: the lead, then the digits.
struct Pieces<'a> {
    glyphs: [Option<(&'a Glyph, f32)>; 3],
    width: f32,
}

/// The glyphs of `value` in `form`.
fn pieces(form: &CountsForm, value: usize) -> Pieces<'_> {
    let mut found = Pieces { glyphs: [None; 3], width: 0.0 };
    if let Some(lead) = &form.lead {
        found.glyphs[0] = Some((&lead.glyph, 0.0));
        found.width = lead.advance;
    }
    let digits =
        if value < 10 { [Some(value), None] } else { [Some(value / 10), Some(value % 10)] };
    for (slot, digit) in found.glyphs.iter_mut().skip(1).zip(digits) {
        let glyph = digit.and_then(|digit| form.digits.get(digit));
        *slot = glyph.map(|glyph| (glyph, found.width));
        found.width += glyph.map_or(0.0, |glyph| form.units(glyph.width()));
    }
    found
}

/// The column the pen of a number `width` units wide starts at.
pub fn pen(side: CountsSide, width: f32, place: &Place) -> f32 {
    let start = match side.align {
        Align::Start => side.at,
        Align::Middle => side.at - width / 2.0,
        Align::End => side.at - width,
    };
    place.middle + start * place.across
}

/// The column the lead of `value` starts at.
pub fn lead_column(form: &CountsForm, side: CountsSide, value: usize, place: &Place) -> f32 {
    pen(side, pieces(form, value).width, place)
}

/// The cells one number lights, by how much of each it covers.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    trace: [u64; ROWS],
    quarter: [u64; ROWS],
    core: [u64; ROWS],
    most: [u64; ROWS],
    lit: u32,
    dark: u32,
}

impl Shape {
    const EMPTY: Self = Self {
        trace: [0; ROWS],
        quarter: [0; ROWS],
        core: [0; ROWS],
        most: [0; ROWS],
        lit: 0,
        dark: 0,
    };

    /// Adds `glyph` with its upper left corner at `at` (column, row) of the window's cells.
    fn draw(&mut self, form: &CountsForm, glyph: &Glyph, at: [f32; 2], place: &Place) {
        // Mask cells per grid cell.
        let step = [form.density / place.across, form.density / place.down];
        let first = [cell(at[0] - 0.5), cell(at[1] - 0.5)];
        let size = [glyph.width(), glyph.height()];
        #[expect(clippy::cast_precision_loss, reason = "a mask is at most a few hundred cells")]
        let span = [cell(size[0] as f32 / step[0] + 1.5), cell(size[1] as f32 / step[1] + 1.5)];
        #[expect(clippy::cast_precision_loss, reason = "a cell of a window of at most 64")]
        let bound = |axis: usize, cells: i32| cell((cells as f32 - at[axis]) * step[axis]);
        for row in first[1].max(0)..=first[1] + span[1] {
            let Some(at_row) = usize::try_from(row).ok().filter(|row| *row < ROWS) else { break };
            let y = [bound(1, row), bound(1, row + 1)];
            for column in first[0].max(0)..=(first[0] + span[0]).min(COLUMNS - 1) {
                let cover = glyph.cover([bound(0, column), bound(0, column + 1)], y);
                let bit = 1_u64 << column;
                for (least, plane) in [
                    (TRACE, &mut self.trace),
                    (QUARTER, &mut self.quarter),
                    (CORE, &mut self.core),
                    (MOST, &mut self.most),
                ] {
                    if cover > least {
                        plane[at_row] |= bit;
                    }
                }
            }
        }
    }

    /// Counts its lit and dark cells within the columns `mask` of `rows` rows.
    fn count(&mut self, mask: u64, rows: usize) {
        self.lit = self.core.iter().map(|row| (row & mask).count_ones()).sum();
        self.dark = self.trace.iter().take(rows).map(|row| (!row & mask).count_ones()).sum();
    }

    /// How well the lit cells `cells` are the shape: the lit share of the cells it lights minus
    /// that of the cells it leaves dark, in percent; `shift` moves the shape to the right. The
    /// dark cells count as at most twice as many as it lights: a window is wide enough for two
    /// digits, and what a thin 1 leaves over of another digit would weigh nothing in it.
    fn score(&self, cells: &[u64], mask: u64, shift: u32) -> i32 {
        let (mut hits, mut stray) = (0, 0);
        for ((cells, core), trace) in cells.iter().zip(&self.core).zip(&self.trace) {
            let cells = cells >> shift & mask;
            hits += (cells & core).count_ones();
            stray += (cells & !trace).count_ones();
        }
        percent(hits, self.lit) - percent(stray, self.dark.min(2 * self.lit))
    }

    /// Whether the shape's lit cells are at least `least` percent lit: the cheap first look.
    fn has_core(&self, cells: &[u64], shift: u32, least: i32) -> bool {
        let hits =
            cells.iter().zip(&self.core).map(|(row, core)| (row >> shift & core).count_ones());
        percent(hits.sum(), self.lit) >= least
    }

    /// How surely the lit cells are this shape and not `other`: of the cells only one of the two
    /// lights, those that speak for this one (its own lit, the other's dark) minus those that
    /// speak against it, in percent. Every cell weighs the same: a few cells on the edge of a 1's
    /// stroke say less than a whole 0 that is not beside it.
    fn apart(&self, other: &Self, cells: &[u64]) -> i32 {
        let own = |a: &Self, b: &Self, row: usize| {
            a.most[row] & !b.quarter[row] | a.core[row] & !b.trace[row]
        };
        let (mut all, mut speak) = (0, 0);
        for (row, cells) in cells.iter().enumerate() {
            let (mine, theirs) = (own(self, other, row), own(other, self, row));
            all += mine.count_ones() + theirs.count_ones();
            speak += (mine & cells).count_ones() + (theirs & !cells).count_ones();
        }
        2 * percent(speak, all) - 100
    }
}

/// `part` of `whole` in percent; nothing of nothing is 0.
fn percent(part: u32, whole: u32) -> i32 {
    i32::try_from((part * 100).checked_div(whole).unwrap_or(0)).unwrap_or(0)
}

/// What the cells of one side read as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub value: u8,
    /// How well the cells are the number, in percent ([`Shape::score`]).
    pub score: i32,
    /// How surely they are it and no other number, in percent ([`Shape::apart`]).
    pub apart: i32,
}

impl Read {
    /// How good a place is that reads so: the score, and a quarter as much how surely it is no
    /// other number. Where a digit is cut a little too small, another one often scores as well.
    pub const fn rank(self) -> i32 {
        4 * self.score + self.apart
    }
}

/// Every number of a form on one side, at one place.
#[derive(Clone, Debug)]
pub struct Laid {
    shapes: Box<[Shape; VALUES]>,
    /// The window: its first column and row of the grid, its columns as bits and its rows.
    column: i32,
    row: i32,
    mask: u64,
    rows: usize,
}

impl Laid {
    /// The buffers, with nothing laid yet.
    pub fn empty() -> Self {
        Self { shapes: Box::new([Shape::EMPTY; VALUES]), column: 0, row: 0, mask: 0, rows: 0 }
    }

    /// Lays the numbers of `form` on `side` at `place`, moved by `shift` cells. False when a
    /// window that large does not fit the buffers.
    pub fn lay(
        &mut self,
        form: &CountsForm,
        side: CountsSide,
        place: &Place,
        shift: [f32; 2],
    ) -> bool {
        let (mut left, mut right) = (f32::MAX, f32::MIN);
        for value in 0..VALUES {
            let width = pieces(form, value).width;
            let start = pen(side, width, place) + shift[0];
            (left, right) = (left.min(start), right.max(start + width * place.across));
        }
        self.column = cell(left - 0.5) - RING;
        self.row = place.top - RING;
        let columns = cell(right + 0.5) + RING - self.column;
        let rows = cell(form.height * place.down + 0.5) + 2 * RING;
        let Some(rows) = usize::try_from(rows).ok().filter(|rows| *rows <= ROWS) else {
            return false;
        };
        if !(1..=COLUMNS).contains(&columns) {
            return false;
        }
        (self.mask, self.rows) = (u64::MAX >> (64 - columns), rows);
        for (value, shape) in self.shapes.iter_mut().enumerate() {
            *shape = Shape::EMPTY;
            let number = pieces(form, value);
            let start = pen(side, number.width, place) + shift[0];
            for (glyph, offset) in number.glyphs.into_iter().flatten() {
                #[expect(clippy::cast_precision_loss, reason = "a cell of a grid of at most 2048")]
                let column = start + offset * place.across - self.column as f32;
                #[expect(clippy::cast_precision_loss, reason = "the ring is one cell")]
                let row = shift[1] + RING as f32;
                shape.draw(form, glyph, [column, row], place);
            }
            shape.count(self.mask, rows);
        }
        true
    }

    /// The cells laid: those of the window, once per number.
    pub fn cells(&self) -> usize {
        self.rows * usize::try_from(self.mask.count_ones()).unwrap_or(0) * VALUES
    }

    /// The number the cells of its window read as at the best of the profile's levels; `None` when
    /// a row of the window lies outside the grid, where nothing is known to be dark. How surely it
    /// is no other is asked for a score of at least `least` only, at every level that reads the
    /// same number: the surest of them counts, since the level that shows the whole number best
    /// need not be the one that shows its few own cells. Where a level reads another number as
    /// well and surely, neither is sure.
    pub fn read(&self, masks: &ClassMasks, spec: &CountsSpec, least: i32) -> Option<Read> {
        let first = u16::try_from(self.row).ok()?;
        if usize::from(first) + self.rows > usize::from(masks.grid_h()) {
            return None;
        }
        let mut reads = [Read { score: i32::MIN, ..Read::default() }; LEVELS];
        for (class, read) in spec.levels.iter().zip(reads.iter_mut()) {
            let mut cells = [0_u64; ROWS];
            for (y, row) in (first..).zip(cells.iter_mut().take(self.rows)) {
                *row = bits_of(masks.row(*class, y), self.column);
            }
            *read = self.read_level(&cells[..self.rows], least);
        }
        let best = reads.iter().copied().rev().max_by_key(|read| read.score)?;
        // A level that scores less has no `apart` ([`Self::read_level`]).
        let apart = reads.iter().filter(|read| read.value == best.value).map(|read| read.apart);
        let is_disputed = reads.iter().any(|read| {
            read.value != best.value
                && read.score >= best.score - CLOSE
                && read.apart >= spec.min_apart
        });
        let apart = if is_disputed { 0 } else { apart.max().unwrap_or(0) };
        Some(Read { apart, ..best })
    }

    /// The number the cells of one level read as. Of numbers that score [`CLOSE`] to each other
    /// the cells only one of them lights decide.
    fn read_level(&self, cells: &[u64], least: i32) -> Read {
        let scores = self.shapes.each_ref().map(|shape| shape.score(cells, self.mask, 0));
        let most = scores.into_iter().max().unwrap_or(i32::MIN);
        let is_worth_a_look = most >= least;
        let near = if is_worth_a_look { CLOSE } else { 0 };
        let close = (0_u8..).zip(scores).filter(|(_, score)| *score >= most - near);
        let reads = close.map(|(value, score)| {
            let apart = if is_worth_a_look { self.apart(value, cells) } else { 0 };
            Read { value, score, apart }
        });
        reads.max_by_key(|read| read.rank()).unwrap_or_default()
    }

    /// How surely `cells` are `value` and none of the others.
    fn apart(&self, value: u8, cells: &[u64]) -> i32 {
        let own = &self.shapes[usize::from(value)];
        let others = (0_u8..).zip(self.shapes.iter()).filter(|(other, _)| *other != value);
        others.map(|(_, other)| own.apart(other, cells)).min().unwrap_or(0)
    }
}

/// The lead of a form at one size, looked for on every row.
#[derive(Clone, Copy, Debug)]
pub struct Lead {
    shape: Shape,
    mask: u64,
    pub rows: usize,
}

impl Lead {
    /// The form's lead with its left edge `inset` cells into its window; `None` for a form
    /// without one.
    pub fn new(form: &CountsForm, place: &Place, inset: f32) -> Option<Self> {
        let lead = form.lead.as_ref()?;
        let mut shape = Shape::EMPTY;
        #[expect(clippy::cast_precision_loss, reason = "the ring is one cell")]
        shape.draw(form, &lead.glyph, [inset, RING as f32], place);
        let columns = cell(inset + form.units(lead.glyph.width()) * place.across + 0.5) + RING;
        let rows = usize::try_from(cell(form.height * place.down + 0.5) + 2 * RING).ok()?;
        let mask = u64::MAX >> (64 - columns.clamp(1, COLUMNS));
        (rows <= ROWS).then_some(())?;
        shape.count(mask, rows);
        Some(Self { shape, mask, rows })
    }

    /// How well the rows from a top on hold the lead, `shift` columns further right; `None`
    /// below `least`.
    pub fn score(&self, rows: &[u64], shift: u32, least: i32) -> Option<i32> {
        let rows = rows.get(..self.rows)?;
        if !self.shape.has_core(rows, shift, least) {
            return None;
        }
        Some(self.shape.score(rows, self.mask, shift)).filter(|score| *score >= least)
    }
}

/// 64 cells of a row from column `from` on; a column outside the row is dark.
pub fn bits_of(row: &[u32], from: i32) -> u64 {
    let (word, bit) = (from.div_euclid(32), from.rem_euclid(32));
    let at = |k: i32| {
        let word = usize::try_from(word + k).ok().and_then(|word| row.get(word));
        u64::from(word.copied().unwrap_or(0))
    };
    let low = (at(0) | at(1) << 32) >> bit;
    if bit == 0 { low } else { low | at(2) << (64 - bit) }
}
