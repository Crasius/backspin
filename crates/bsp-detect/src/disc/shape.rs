//! The disc rule's shapes, listed once per profile, and the column view of a mask plane the scan
//! reads them through (`super`, module doc, Cost).
//!
//! A shape is one centre row and one radius. Each of its columns holds, as row bits, the cells of
//! the fill, of the kinds' text and of the outside band, each split into the four quarters, and
//! the rim's cells split by sector. A cell belongs to a part by its distance from the centre and
//! to a quarter or sector by its angle, both taken between cell positions (the centre is a cell).

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use bsp_model::detect::ClassMasks;

use crate::profile::DiscSpec;

/// The rows a column holds at most: one `u128` (the loader's bound on the region's grid).
pub const MAX_ROWS: u16 = 128;
/// The quarters of a disc by the angle from its centre: right, below, left, above.
pub const QUARTERS: usize = 4;

/// One column of a shape: its offset from the centre and its rows in each part.
#[derive(Clone, Copy, Debug, Default)]
pub struct Column {
    pub dx: i16,
    /// `dx` plus the shape's reach: the column's index in a window of the plane around the
    /// centre.
    pub at: usize,
    /// Within `radius - fill_inset`, per quarter, and all of them.
    pub fill: [u128; QUARTERS],
    pub fill_all: u128,
    /// Within `radius - text_inset`.
    pub text: u128,
    /// From `radius + outside[0]` to `radius + outside[1]`, per quarter, and all of them.
    pub outside: [u128; QUARTERS],
    pub outside_all: u128,
    /// `fill_all` and `outside_all` as runs of rows (`Runs`): the fill is one run, the outside
    /// band at most two, above and below the disc.
    pub fill_runs: Runs,
    pub outside_runs: Runs,
}

/// Up to two runs of rows, each from its first row to the row after its last; an empty run
/// starts and ends on the same row.
pub type Runs = [(u8, u8); 2];

/// The runs of `rows`; a column of a disc or a ring holds at most two.
fn runs_of(rows: u128) -> Runs {
    let mut runs = [(0, 0); 2];
    let mut rest = rows;
    for run in &mut runs {
        if rest == 0 {
            break;
        }
        let first = rest.trailing_zeros();
        let end = first + (rest >> first).trailing_ones();
        *run = (u8::try_from(first).unwrap_or(u8::MAX), u8::try_from(end).unwrap_or(u8::MAX));
        rest &= u128::MAX.checked_shl(end).unwrap_or(0);
    }
    runs
}

/// The rim's rows of one column in one sector.
#[derive(Clone, Copy, Debug)]
pub struct Rim {
    pub dx: i16,
    /// The index in a window of the plane around the centre (`Column::at`).
    pub at: usize,
    pub sector: u8,
    pub rows: u128,
}

/// One rim sector of a shape: its parts in `Shape::rim`, the first and last window column they
/// lie in, and all their rows.
#[derive(Clone, Debug)]
pub struct Sector {
    pub parts: std::ops::Range<usize>,
    pub first: usize,
    pub last: usize,
    pub rows: u128,
}

/// One centre row and radius the rule tries.
#[derive(Clone, Debug)]
pub struct Shape {
    pub columns: Vec<Column>,
    /// The rim's parts ordered by sector, and each sector's span, so a scan skips a sector
    /// without a rim cell in reach, stops reading one at its first lit part and leaves a shape
    /// once too few sectors are left.
    pub rim: Vec<Rim>,
    pub sectors: Vec<Sector>,
    /// The cells of the fill and of the outside band, per quarter and all of them.
    pub fill_cells: [u32; QUARTERS],
    pub fill_total: u32,
    pub outside_cells: [u32; QUARTERS],
    pub outside_total: u32,
}

impl Shape {
    /// The shape of radius `radius` centred on row `row`, cut to the grid's rows; `reach` is the
    /// columns it spans either side of the centre.
    pub fn new(spec: &DiscSpec, row: u16, radius: u16, reach: u16) -> Self {
        let r = f32::from(radius);
        let fill_r = r - f32::from(spec.fill_inset);
        let text_r = r - f32::from(spec.text_inset);
        let [near, far] = spec.outside.map(|o| r + f32::from(o));
        let reach = i16::try_from(reach).unwrap_or(i16::MAX);
        let mut shape = Self {
            columns: Vec::new(),
            rim: Vec::new(),
            sectors: Vec::new(),
            fill_cells: [0; QUARTERS],
            fill_total: 0,
            outside_cells: [0; QUARTERS],
            outside_total: 0,
        };
        for dx in -reach..=reach {
            let at = usize::try_from(i32::from(dx) + i32::from(reach)).unwrap_or(0);
            let mut column = Column { dx, at, ..Column::default() };
            for y in 0..spec.region.grid_h.min(MAX_ROWS) {
                let dy = f32::from(i16::try_from(y).unwrap_or(i16::MAX))
                    - f32::from(i16::try_from(row).unwrap_or(i16::MAX));
                let x = f32::from(dx);
                let (distance, angle) = (x.hypot(dy), dy.atan2(x));
                let bit = 1_u128 << y;
                let quarter = quarter_of(angle);
                if distance <= fill_r {
                    column.fill[quarter] |= bit;
                    shape.fill_cells[quarter] += 1;
                }
                if distance <= text_r {
                    column.text |= bit;
                }
                if (near..=far).contains(&distance) {
                    column.outside[quarter] |= bit;
                    shape.outside_cells[quarter] += 1;
                }
                if (distance - r).abs() <= spec.rim_width {
                    let sector = sector_of(angle, spec.sectors);
                    match shape.rim.iter_mut().find(|rim| rim.dx == dx && rim.sector == sector) {
                        Some(rim) => rim.rows |= bit,
                        None => shape.rim.push(Rim { dx, at, sector, rows: bit }),
                    }
                }
            }
            column.fill_all = column.fill.iter().fold(0, |all, q| all | q);
            column.outside_all = column.outside.iter().fold(0, |all, q| all | q);
            (column.fill_runs, column.outside_runs) =
                (runs_of(column.fill_all), runs_of(column.outside_all));
            if column.fill_all | column.outside_all | column.text != 0 {
                shape.columns.push(column);
            }
        }
        shape.rim.sort_by_key(|rim| (rim.sector, rim.dx));
        let mut start = 0;
        while let Some(first) = shape.rim.get(start) {
            let parts = shape.rim.iter().skip(start).take_while(|r| r.sector == first.sector);
            let mut sector = Sector { parts: start..start, first: first.at, last: 0, rows: 0 };
            for part in parts {
                sector.parts.end += 1;
                sector.first = sector.first.min(part.at);
                sector.last = sector.last.max(part.at);
                sector.rows |= part.rows;
            }
            start = sector.parts.end;
            shape.sectors.push(sector);
        }
        shape.fill_total = shape.fill_cells.iter().sum();
        shape.outside_total = shape.outside_cells.iter().sum();
        shape
    }
}

/// The quarter of an angle from `atan2(dy, dx)`, rows counted downwards: 0 right, 1 below,
/// 2 left, 3 above.
fn quarter_of(angle: f32) -> usize {
    let turn = (angle + FRAC_PI_4).rem_euclid(TAU) / FRAC_PI_2;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a quarter turn count in 0..4"
    )]
    let quarter = turn as usize;
    quarter.min(QUARTERS - 1)
}

/// The sector of an angle from `atan2(dy, dx)` among `sectors` equal ones, counted from the left.
fn sector_of(angle: f32, sectors: u8) -> u8 {
    let turn = (angle + PI) / TAU * f32::from(sectors);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a sector count in 0..=sectors, at most 64"
    )]
    let sector = turn as u8;
    sector % sectors.max(1)
}

/// The cells of `class` as columns: bit `y` of `out[x]` is cell `(x, y)`. `out` holds one entry
/// per column of the grid, which has at most [`MAX_ROWS`] rows.
pub fn columns_of(masks: &ClassMasks, class: u8, out: &mut [u128]) {
    out.fill(0);
    let rows = masks.grid_h().min(MAX_ROWS);
    for word in 0..masks.words_per_row() {
        for block in 0..rows.div_ceil(32) {
            let mut bits = [0_u32; 32];
            for (r, slot) in bits.iter_mut().enumerate() {
                let y = block * 32 + u16::try_from(r).unwrap_or(u16::MAX);
                if y < rows {
                    *slot = masks.row(class, y).get(word).copied().unwrap_or(0);
                }
            }
            transpose32(&mut bits);
            let at = word * 32;
            for (column, bits) in out.iter_mut().skip(at).take(32).zip(bits) {
                *column |= u128::from(bits) << (u32::from(block) * 32);
            }
        }
    }
}

/// Fills `prefix` with each column's count of set rows below each row, for the grid's `rows`:
/// entry `x * (MAX_ROWS + 1) + y` holds the set rows of column `x` under row `y`, so the cells
/// of any run of rows are one difference.
pub fn prefix_of(columns: &[u128], rows: u16, prefix: &mut [u8]) {
    let stride = usize::from(MAX_ROWS) + 1;
    for (column, counts) in columns.iter().zip(prefix.chunks_exact_mut(stride)) {
        let mut count = 0;
        let mut rest = *column;
        for slot in counts.iter_mut().take(usize::from(rows.min(MAX_ROWS)) + 1) {
            *slot = count;
            count += u8::from(rest & 1 == 1);
            rest >>= 1;
        }
    }
}

/// The cells of the runs `runs` in the column whose counts `prefix_of` wrote to `counts`.
pub fn cells_in(counts: &[u8], runs: Runs) -> u32 {
    let at = |row: u8| counts.get(usize::from(row)).copied().unwrap_or(0);
    runs.iter().map(|&(first, end)| u32::from(at(end).saturating_sub(at(first)))).sum()
}

/// Transposes a 32 x 32 bit matrix in place: bit `c` of `a[r]` becomes bit `r` of `a[c]`. The
/// blocks off the diagonal swap, halving in size each round.
fn transpose32(a: &mut [u32; 32]) {
    let mut j = 16;
    let mut mask: u32 = 0x0000_FFFF;
    while j != 0 {
        let mut k = 0;
        while k < 32 {
            let t = ((a[k] >> j) ^ a[k + j]) & mask;
            a[k] ^= t << j;
            a[k + j] ^= t;
            k = (k + j + 1) & !j;
        }
        j >>= 1;
        mask ^= mask << j;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transposing_moves_each_bit_to_the_mirrored_place() {
        let mut a = [0_u32; 32];
        let cells = [(0, 0), (3, 17), (31, 2), (16, 16), (5, 31), (30, 29)];
        for (r, c) in cells {
            a[r] |= 1 << c;
        }
        transpose32(&mut a);
        let mut expected = [0_u32; 32];
        for (r, c) in cells {
            expected[c] |= 1 << r;
        }
        assert_eq!(a, expected);
    }

    #[test]
    fn columns_hold_the_cells_of_their_class_by_row() {
        let mut masks = ClassMasks::new(70, 100, 2);
        for (x, y) in [(0, 0), (33, 40), (69, 99), (64, 65)] {
            masks.set(1, x, y);
        }
        masks.set(0, 5, 5);
        let mut out = vec![0_u128; 70];
        columns_of(&masks, 1, &mut out);
        assert_eq!(out[0], 1);
        assert_eq!(out[33], 1 << 40);
        assert_eq!(out[69], 1 << 99);
        assert_eq!(out[64], 1 << 65);
        assert_eq!(out[5], 0, "another class's cell");
        assert_eq!(out.iter().map(|c| c.count_ones()).sum::<u32>(), 4);
    }

    #[test]
    fn runs_count_the_cells_of_a_column_by_its_prefix() {
        assert_eq!(runs_of(0), [(0, 0), (0, 0)], "no rows");
        assert_eq!(runs_of(0b0111_0000), [(4, 7), (0, 0)], "one run");
        assert_eq!(runs_of(0b1100_0110), [(1, 3), (6, 8)], "above and below");
        assert_eq!(runs_of(u128::MAX), [(0, 128), (0, 0)], "every row");
        let columns = [0b1011_0110_u128, 1 << 99];
        let stride = usize::from(MAX_ROWS) + 1;
        let mut prefix = vec![0; columns.len() * stride];
        prefix_of(&columns, 100, &mut prefix);
        let (first, second) = prefix.split_at(stride);
        for (rows, runs) in
            [(0b0111_0000, runs_of(0b0111_0000)), (0b1100_0110, runs_of(0b1100_0110))]
        {
            assert_eq!(cells_in(first, runs), (columns[0] & rows).count_ones());
        }
        assert_eq!(cells_in(second, [(90, 100), (0, 0)]), 1, "the grid's last row");
        assert_eq!(cells_in(second, [(0, 99), (0, 0)]), 0);
    }

    #[test]
    fn quarters_and_sectors_follow_the_angle_with_rows_counted_down() {
        assert_eq!(quarter_of(0.0_f32.atan2(1.0)), 0, "right");
        assert_eq!(quarter_of(1.0_f32.atan2(0.0)), 1, "below");
        assert_eq!(quarter_of(0.0_f32.atan2(-1.0)), 2, "left");
        assert_eq!(quarter_of((-1.0_f32).atan2(0.0)), 3, "above");
        assert_eq!(sector_of((-0.01_f32).atan2(-1.0), 16), 0, "just above the left");
        assert_eq!(sector_of(0.0_f32.atan2(1.0), 16), 8, "right");
    }
}
