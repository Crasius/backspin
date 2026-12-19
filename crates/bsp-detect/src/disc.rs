//! The disc row rule (rule `detect`, DT-03, DT-05): a row of filled discs of one size, each a
//! badge of its own, found by their shape whatever the word inside them reads.
//!
//! Deadlock answers every hero the player killed or helped to kill with a badge at the top
//! centre: a red disc with a bright rim, the word `KILL` or `ASSIST` and the bounty inside.
//! The banner rule reads the word, and loses it under an
//! effect, a portrait marker, bright ground or site compression; the disc mostly stays. So the
//! tally ([`crate::tally`]) counts a badge when either cue holds: one item per disc of
//! a kind, plus one per word that lies in no disc.
//!
//! Per tick, on the `ClassMasks` of the rule's region (every threshold from the profile's
//! [`DiscSpec`]):
//! 1. **Candidates.** A centre is tried on every `step`-th column whose band of `width` columns
//!    holds at least `min_cells` cells of the fill class below `from_row`. An empty scene costs
//!    nothing more.
//! 2. **Shape.** For each centre row and radius of the profile, the rim lights the sectors with a
//!    rim-class cell within `rim_width` of the radius. Of the shapes that light `min_sectors`,
//!    the one with the most lit share plus fill share minus outside share is the centre's: the
//!    fill is the share of the fill class within `radius - fill_inset`, the outside its share
//!    in the band from `radius + outside[0]` to `radius + outside[1]`.
//! 3. **A disc.** A centre whose shape holds `min_fill` of fill and at most `cap` cells of the
//!    cap's class inside (a red wall reads as words of red) is a disc. Neighbouring centres see
//!    one disc: a centre that scores better than every centre less than `min_apart` columns to
//!    its left and at least as well as every one to its right is a peak, and of the columns
//!    within half a step of the peak, the best scoring whose quarters hold (step 4) is the
//!    disc's centre. The coarse step finds the disc and
//!    the fine one places it, at a fraction of the centres a fine step everywhere costs (DT-04).
//! 4. **Its quarters.** The disc holds when each quarter of its inside holds `min_quarter_fill`
//!    of fill (a red streak crossing the row fills a band, not a disc), and the quarters of the
//!    outside band listed in `outside_quarters` hold at most `max_outside_quarter` each and
//!    `max_outside` together (a disc on red ground is no badge). The quarter above may be left
//!    out: the HUD draws its ornament there.
//! 5. **One per place.** Discs closer than `min_apart` columns are one, the better scoring.
//!
//! **Its kind** ([`DiscRule::kind`]): a banner word whose centre lies within `word_reach`
//! columns names the disc; else the first of the profile's kinds whose class has `min_cells`
//! cells within `radius - text_inset`; a disc nothing names counts nothing, and still hides the
//! words in it ([`DiscRule::covers`]).
//!
//! **Cost.** The shapes are listed once in [`DiscRule::new`], each column of a shape as runs of
//! rows. A tick turns the planes it reads into columns of row bits (a 32 x 32 bit transpose per
//! block of the grid), and the fill plane into counts per column and row, so a shape's fill and
//! outside in a column are a few differences, and a rim sector one OR of two runs of columns.
//! A centre reads the rim first and the fill only of the shapes the rim leaves, the coarse
//! `step` and the climb keep the centres few, and the worst tick of the recorded set stays
//! inside the DT-04 budget. Every buffer is allocated in
//! `new`; a scan allocates nothing.

mod shape;
#[cfg(test)]
mod tests;

use bsp_model::detect::ClassMasks;
use bsp_model::event::EventKind;

use crate::banner::BannerHit;
use crate::profile::DiscSpec;
use shape::{MAX_ROWS, QUARTERS, Shape, cells_in, columns_of, prefix_of};

/// The most discs one tick holds: our own bound, above every group of badges seen (four).
pub const MAX_DISCS: usize = 8;
/// The most kinds a profile names by colour.
pub const MAX_KINDS: usize = 4;
/// The coarsest `step` a profile may set (the loader's bound).
pub const MAX_STEP: u16 = 8;
/// The columns a peak is placed among at most.
const MAX_PLACES: usize = MAX_STEP as usize + 1;
/// The rows of a grid the rule reads at most.
pub const MAX_GRID_ROWS: u16 = MAX_ROWS;

/// A disc found on a tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Disc {
    /// The centre's column on the rule's grid.
    pub x: u16,
    /// The lit rim sectors.
    pub sectors: u8,
    /// The share of the fill class inside, and in the outside band of the checked quarters.
    pub fill: f32,
    pub outside: f32,
    /// The cells of each kind's class within the text inset, in the profile's order.
    pub kind_cells: [u16; MAX_KINDS],
    score: f32,
}

/// A centre's best shape.
#[derive(Clone, Copy, Debug, Default)]
struct Reading {
    shape: usize,
    sectors: u8,
    fill: f32,
    score: f32,
}

/// The rule with its shapes and buffers; one per detector.
#[derive(Clone, Debug)]
pub struct DiscRule {
    spec: DiscSpec,
    shapes: Vec<Shape>,
    /// The columns a disc spans either side of its centre.
    reach: u16,
    /// The planes as columns: rim, fill, then each text class (`texts`).
    rim: Vec<u128>,
    /// The rim's rows joined by OR over runs of columns: level `k` holds at `x` the OR of the `2^(k+1)`
    /// columns from `x`, so the rows of any span are two lookups.
    rim_runs: Vec<Vec<u128>>,
    fill: Vec<u128>,
    /// The fill plane's counts per column and row (`shape::prefix_of`).
    fill_prefix: Vec<u8>,
    texts: Vec<Vec<u128>>,
    /// The classes of `texts`, and the slot of each kind's and of the cap's.
    text_classes: Vec<u8>,
    kind_slot: [usize; MAX_KINDS],
    cap_slot: Option<usize>,
    /// The fill cells per column below `from_row`, summed from the left (one more entry).
    prefix: Vec<u32>,
    /// Per tried centre, its disc reading.
    readings: Vec<Option<Reading>>,
    found: [Disc; MAX_DISCS],
    count: usize,
}

impl DiscRule {
    pub fn new(spec: &DiscSpec) -> Self {
        let max_radius = spec.radii.iter().copied().max().unwrap_or(0);
        let reach = max_radius + spec.outside[1] + 1;
        let shapes = spec
            .rows
            .iter()
            .flat_map(|&row| spec.radii.iter().map(move |&radius| (row, radius)))
            .map(|(row, radius)| Shape::new(spec, row, radius, reach))
            .collect();
        let mut text_classes: Vec<u8> = Vec::new();
        let mut slot_of = |class: u8| {
            if let Some(slot) = text_classes.iter().position(|&c| c == class) {
                return slot;
            }
            text_classes.push(class);
            text_classes.len() - 1
        };
        let mut kind_slot = [0; MAX_KINDS];
        for (slot, kind) in kind_slot.iter_mut().zip(&spec.kinds) {
            *slot = slot_of(kind.class);
        }
        let cap_slot = spec.cap.map(|cap| slot_of(cap.class));
        let width = usize::from(spec.region.grid_w);
        let centres = width.div_ceil(usize::from(spec.step.max(1)));
        Self {
            spec: spec.clone(),
            shapes,
            reach,
            rim: vec![0; width],
            rim_runs: (1..width.bit_width()).map(|_| vec![0; width]).collect(),
            fill: vec![0; width],
            fill_prefix: vec![0; width * (usize::from(MAX_ROWS) + 1)],
            texts: vec![vec![0; width]; text_classes.len()],
            text_classes,
            kind_slot,
            cap_slot,
            prefix: vec![0; width + 1],
            readings: vec![None; centres],
            found: [Disc::default(); MAX_DISCS],
            count: 0,
        }
    }

    pub const fn spec(&self) -> &DiscSpec {
        &self.spec
    }

    /// The discs of the last scan, left to right.
    pub fn found(&self) -> &[Disc] {
        self.found.get(..self.count).unwrap_or_default()
    }

    /// One tick on the masks of the rule's region; masks of another grid find nothing.
    pub fn scan(&mut self, masks: &ClassMasks) -> &[Disc] {
        self.count = 0;
        let region = self.spec.region;
        let classes =
            [self.spec.rim, self.spec.fill].into_iter().chain(self.text_classes.iter().copied());
        if (masks.grid_w(), masks.grid_h()) != (region.grid_w, region.grid_h)
            || classes.clone().any(|class| class >= masks.classes())
        {
            return self.found();
        }
        columns_of(masks, self.spec.fill, &mut self.fill);
        self.sum_candidates();
        if self.readings.iter().all(Option::is_none) {
            return self.found();
        }
        prefix_of(&self.fill, region.grid_h, &mut self.fill_prefix);
        columns_of(masks, self.spec.rim, &mut self.rim);
        self.run_rim();
        for (class, out) in self.text_classes.iter().zip(&mut self.texts) {
            columns_of(masks, *class, out);
        }
        self.read_centres();
        self.pick_discs();
        self.found()
    }

    /// Step 1: marks the centres whose band holds enough fill cells (`Some` with no shape yet).
    fn sum_candidates(&mut self) {
        let candidate = self.spec.candidate;
        let mut total = 0;
        for (x, column) in self.fill.iter().enumerate() {
            total += (column >> candidate.from_row).count_ones();
            if let Some(slot) = self.prefix.get_mut(x + 1) {
                *slot = total;
            }
        }
        let (width, half) = (self.fill.len(), usize::from(candidate.width / 2));
        let reach = usize::from(self.reach);
        let step = usize::from(self.spec.step.max(1));
        for (i, reading) in self.readings.iter_mut().enumerate() {
            let x = i * step;
            let inside = x >= reach && x + reach < width;
            let (from, to) = (x.saturating_sub(half), (x + half + 1).min(width));
            let cells = self.prefix.get(to).zip(self.prefix.get(from)).map_or(0, |(b, a)| b - a);
            *reading = (inside && cells >= u32::from(candidate.min_cells)).then(Reading::default);
        }
    }

    /// Steps 2 and 3: the best shape of every candidate, kept where it is a disc.
    fn read_centres(&mut self) {
        let step = usize::from(self.spec.step.max(1));
        for i in 0..self.readings.len() {
            if self.readings.get(i).copied().flatten().is_none() {
                continue;
            }
            let reading = self.disc_at(i * step);
            if let Some(slot) = self.readings.get_mut(i) {
                *slot = reading;
            }
        }
    }

    /// The best shape of the centre at column `x` when it is a disc (steps 2 and 3): of the
    /// shapes that light `min_sectors`, the one that scores best, the first in the profile's
    /// order of those that score alike, kept when it holds `min_fill` and the cap.
    ///
    /// The rim is read first: a shape skips a sector without a rim cell in its span, stops at
    /// the first lit part of each sector and once too few sectors are left, so the fill and the
    /// outside are counted only for the shapes that light enough of it, and the cap only for the
    /// best.
    fn disc_at(&self, x: usize) -> Option<Reading> {
        let reach = usize::from(self.reach);
        let from = x.checked_sub(reach)?;
        let stride = usize::from(MAX_ROWS) + 1;
        let window = self.fill_prefix.get(from * stride..(x + reach + 1) * stride)?;
        let rim = self.rim.get(from..=x + reach)?;
        let mut best: Option<Reading> = None;
        for (index, shape) in self.shapes.iter().enumerate() {
            let Some(sectors) = self.lit_sectors(shape, rim, from) else {
                continue;
            };
            let (mut fill, mut outside) = (0, 0);
            for column in &shape.columns {
                let counts = window.get(column.at * stride..).unwrap_or_default();
                fill += cells_in(counts, column.fill_runs);
                outside += cells_in(counts, column.outside_runs);
            }
            let fill = share(fill, shape.fill_total);
            let score = f32::from(sectors) / f32::from(self.spec.sectors) + fill
                - share(outside, shape.outside_total);
            if best.is_none_or(|b| score > b.score) {
                best = Some(Reading { shape: index, sectors, fill, score });
            }
        }
        best.filter(|r| {
            r.fill >= self.spec.min_fill
                && self.spec.cap.is_none_or(|cap| {
                    self.text_cells(x, r.shape, self.cap_slot) <= u32::from(cap.max_cells)
                })
        })
    }

    /// Fills `rim_runs` from `rim`.
    fn run_rim(&mut self) {
        let mut below: &[u128] = &self.rim;
        for (level, runs) in self.rim_runs.iter_mut().enumerate() {
            let half = 1 << level;
            for (x, run) in runs.iter_mut().enumerate() {
                *run =
                    below.get(x).copied().unwrap_or(0) | below.get(x + half).copied().unwrap_or(0);
            }
            below = runs;
        }
    }

    /// The rim's rows in the columns `first..=last`.
    fn rim_rows(&self, first: usize, last: usize) -> u128 {
        let len = last.saturating_sub(first) + 1;
        let level = usize::try_from(usize::BITS - 1 - len.leading_zeros()).unwrap_or(0);
        let plane = match level.checked_sub(1) {
            None => &self.rim,
            Some(at) => self.rim_runs.get(at).map_or(&self.rim, |runs| runs),
        };
        let at = |x: usize| plane.get(x).copied().unwrap_or(0);
        at(first) | at((last + 1).saturating_sub(1 << level))
    }

    /// The sectors `shape` lights on `rim` (the window of the rim plane from column `from`), or
    /// `None` once fewer than `min_sectors` can be lit.
    fn lit_sectors(&self, shape: &Shape, rim: &[u128], from: usize) -> Option<u8> {
        let mut left = shape.sectors.len();
        let mut lit = 0_usize;
        for sector in &shape.sectors {
            let parts = shape.rim.get(sector.parts.clone()).unwrap_or_default();
            let near = self.rim_rows(from + sector.first, from + sector.last) & sector.rows != 0;
            if near
                && parts.iter().any(|part| rim.get(part.at).copied().unwrap_or(0) & part.rows != 0)
            {
                lit += 1;
            } else {
                left -= 1;
                if left < usize::from(self.spec.min_sectors) {
                    return None;
                }
            }
        }
        Some(u8::try_from(lit).unwrap_or(u8::MAX))
    }

    /// Steps 3 to 5: every peak of the centres' scores, placed on the fine columns, checked by
    /// quarter and kept one per place. A peak scores best of the centres less than `min_apart`
    /// columns away (the leftmost of equals), since two discs that close are one anyway.
    fn pick_discs(&mut self) {
        let step = usize::from(self.spec.step.max(1));
        let apart = usize::from(self.spec.min_apart) / step;
        for i in 0..self.readings.len() {
            let Some(reading) = self.readings.get(i).copied().flatten() else {
                continue;
            };
            let score = |at: Option<usize>| {
                at.and_then(|at| self.readings.get(at).copied().flatten()).map(|r| r.score)
            };
            let beaten = (1..=apart.max(1)).any(|k| {
                score(i.checked_sub(k)).is_some_and(|l| l >= reading.score)
                    || score(Some(i + k)).is_some_and(|r| r > reading.score)
            });
            if beaten {
                continue;
            }
            if let Some(disc) = self.place(i * step, reading) {
                self.keep(disc);
            }
        }
    }

    /// The disc of the peak at `x`: of the columns within half a step of it, the best scoring
    /// whose quarters hold (the leftmost of equals). The fine columns score unevenly by a cell
    /// or two, so the best of them alone may miss its quarters where its neighbour holds them.
    fn place(&self, x: usize, reading: Reading) -> Option<Disc> {
        let half = usize::from(self.spec.step.max(1)) / 2;
        let mut tried = [(0, Reading::default()); MAX_PLACES];
        let mut count = 0;
        for at in x.saturating_sub(half)..=x + half {
            let found = if at == x { Some(reading) } else { self.disc_at(at) };
            if let (Some(found), Some(slot)) = (found, tried.get_mut(count)) {
                *slot = (at, found);
                count += 1;
            }
        }
        let tried = tried.get_mut(..count).unwrap_or_default();
        // An insertion sort by score, best first; stable, so the leftmost of equals leads.
        for i in 1..tried.len() {
            let mut j = i;
            while j > 0 && tried[j - 1].1.score < tried[j].1.score {
                tried.swap(j - 1, j);
                j -= 1;
            }
        }
        tried.iter().find_map(|&(at, found)| self.check_quarters(at, found))
    }

    /// The disc of `reading` at column `x` when its quarters hold (step 4).
    fn check_quarters(&self, x: usize, reading: Reading) -> Option<Disc> {
        let shape = self.shapes.get(reading.shape)?;
        let (mut fill, mut outside) = ([0_u32; QUARTERS], [0_u32; QUARTERS]);
        for column in &shape.columns {
            let cells = Self::column(&self.fill, x, column.dx);
            for q in 0..QUARTERS {
                fill[q] += (cells & column.fill[q]).count_ones();
                outside[q] += (cells & column.outside[q]).count_ones();
            }
        }
        let least_fill = (0..QUARTERS)
            .map(|q| share(fill[q], shape.fill_cells[q]))
            .fold(f32::INFINITY, f32::min);
        let checked = (0..QUARTERS).filter(|&q| self.spec.outside_quarters[q]);
        let most_outside =
            checked.clone().map(|q| share(outside[q], shape.outside_cells[q])).fold(0.0, f32::max);
        let outside_share = share(
            checked.clone().map(|q| outside[q]).sum(),
            checked.map(|q| shape.outside_cells[q]).sum(),
        );
        let holds = least_fill >= self.spec.min_quarter_fill
            && most_outside <= self.spec.max_outside_quarter
            && outside_share <= self.spec.max_outside;
        if !holds {
            return None;
        }
        let mut kind_cells = [0_u16; MAX_KINDS];
        for (cells, slot) in kind_cells.iter_mut().zip(self.kind_slot).take(self.spec.kinds.len()) {
            *cells =
                u16::try_from(self.text_cells(x, reading.shape, Some(slot))).unwrap_or(u16::MAX);
        }
        Some(Disc {
            x: u16::try_from(x).unwrap_or(u16::MAX),
            sectors: reading.sectors,
            fill: reading.fill,
            outside: outside_share,
            kind_cells,
            score: reading.score,
        })
    }

    /// Adds `disc`, or lets it replace the last one when they are closer than `min_apart`.
    fn keep(&mut self, disc: Disc) {
        let last = self.count.checked_sub(1).and_then(|at| self.found.get_mut(at));
        match last {
            Some(last) if disc.x.saturating_sub(last.x) < self.spec.min_apart => {
                if disc.score > last.score {
                    *last = disc;
                }
            }
            _ => {
                if let Some(slot) = self.found.get_mut(self.count) {
                    *slot = disc;
                    self.count += 1;
                }
            }
        }
    }

    /// The cells of the text class in `slot` within the text inset of shape `shape` at `x`.
    fn text_cells(&self, x: usize, shape: usize, slot: Option<usize>) -> u32 {
        let (Some(shape), Some(columns)) =
            (self.shapes.get(shape), slot.and_then(|slot| self.texts.get(slot)))
        else {
            return 0;
        };
        shape.columns.iter().map(|c| (Self::column(columns, x, c.dx) & c.text).count_ones()).sum()
    }

    /// The column `x + dx` of `plane`; the scan keeps every shape inside the grid.
    fn column(plane: &[u128], x: usize, dx: i16) -> u128 {
        x.checked_add_signed(isize::from(dx)).and_then(|at| plane.get(at)).copied().unwrap_or(0)
    }

    /// The column of the rule's grid a banner word's centre lies on.
    fn word_x(&self, word: &BannerHit) -> f32 {
        let centre =
            f32::midpoint(f32::from(word.layout.word.left), f32::from(word.layout.word.right));
        let [scale, offset] = self.spec.word_map;
        centre * scale + offset
    }

    /// Whether `word` lies within reach of `disc`.
    fn holds_word(&self, disc: &Disc, word: &BannerHit) -> bool {
        (self.word_x(word) - f32::from(disc.x)).abs() <= f32::from(self.spec.word_reach)
    }

    /// The kind of `disc` and the score it counts with (module doc, Its kind).
    pub fn kind(&self, disc: &Disc, words: &[BannerHit]) -> Option<(EventKind, f32)> {
        let named = words
            .iter()
            .filter(|word| self.holds_word(disc, word))
            .reduce(|a, b| if b.score > a.score { b } else { a });
        if let Some(word) = named {
            return Some((word.event, word.score));
        }
        let score = f32::from(disc.sectors) / f32::from(self.spec.sectors);
        self.spec
            .kinds
            .iter()
            .zip(disc.kind_cells)
            .find(|(kind, cells)| *cells >= kind.min_cells)
            .map(|(kind, _)| (kind.event, score))
    }

    /// Whether `word` lies in a disc of the last scan, which then counts it.
    pub fn covers(&self, word: &BannerHit) -> bool {
        self.found().iter().any(|disc| self.holds_word(disc, word))
    }
}

/// `count` of `of` as a share; 0 of nothing.
fn share(count: u32, of: u32) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "cell counts of a small grid")]
    let share = count as f32 / of.max(1) as f32;
    share
}
