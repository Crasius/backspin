//! The event banner rule (rule `detect`): finds an
//! action word directly left of a name on one text line near the horizontal centre, and names
//! the action by correlating the word with the profile's text masks.
//!
//! The word alone names the action; the name's colour never does. A name has its team's colour,
//! a game mode changes the teams and a colour-blind setting changes the palette, so a layout
//! lists name classes that together take every hue (`name_classes`), and each action accepts a
//! name of any of them. The classes stay apart all the same: a name's run is cut from
//! the cells of one class, so a surface of another hue behind the banner cannot join it. One
//! class for every hue lost a kill over an explosion and fired twice for one banner on the
//! test clips.
//!
//! A profile reads the line in one or more **layouts**, each a word class and its name classes,
//! tried in the profile's order; the first layout with a hit gives the tick's hit. Colour
//! classes read a white word and a saturated name over any ground of another colour, busy or
//! not. A local-contrast class (`bsp_model::detect::Contrast`) reads text of any colour,
//! word and name from the one class and told apart by the gap between them, but only over
//! ground that is even above and below the line: over corrugated metal or rubble every cell
//! stands out. So the colour layout goes first and the contrast layout fills in where a name
//! has the ground's hue, or a word or a name is not what the colour classes expect.
//!
//! Per tick and layout, on the `ClassMasks` of the banner region (every threshold from the
//! profile's [`BannerSpec`]):
//! 1. **Bands.** Per name class of the layout (a layout of words alone: the word's class), the row
//!    windows of `band.rows` rows richest in that colour, at least `band.min_cells` cells, chosen
//!    greedily without overlap (non-maximum suppression) among the allowed start rows. Without the
//!    suppression a red wall filling the top of the region took every band slot and hid the banner
//!    line (a kill on `ZVANN` was missed so).
//! 2. **Layout.** On each band's text line (the band plus `word.line_pad` rows above and below),
//!    the columns holding at least `column_min_cells` cells of the name colour form runs (letters
//!    joined across `name.max_gap` empty columns); a run of a name's width is a name. Directly
//!    left of it, within `word.search` columns, the last run of word-class columns is the action
//!    word. The runs come from the whole line, the rows the signatures and masks cover, not from
//!    the band alone: a band starting a few rows lower cut the `T` of `ASSIST` off its crossbar
//!    and moved the word's edges by four columns, enough to drop its correlation from 0.97 to
//!    -0.13 on two nearly identical frames.
//! 3. **Position.** The middle between the word's left edge and the name's right edge lies within
//!    `centre.tolerance` of `centre.at`.
//! 4. **Word.** For every action whose word width and gap fit, whatever the name's class (but
//!    the name's own class for an action marked `name_class_only`), the word's signature
//!    (`signature`) over the text line is correlated with the action's mask; at `min_score` or
//!    more the candidate counts.
//!
//! **Words that stand alone.** A score tag has no name beside it: a game lists what the player
//! just did as short texts side by side, each in a frame of its own, and the row moves as tags
//! come and go (Battlefield 6: `KILL`, `KILL x2`, `HEADSHOT`, `DAMAGE ASSIST`, `SAVIOR`).
//! A layout without name classes reads them: its bands
//! are the rows richest in the word's class, every run of that class on a band's line is a
//! candidate, the position check takes the middle of the run, and only the actions marked
//! `alone` are tried on it; the actions with a name are tried on the other layouts' candidates
//! only. A tag is one run: `word.max_gap` bridges the spaces inside it and stays below the
//! distance from its text to its frame. A run that touches the region's edge is not read: the
//! edge cuts a longer word to any width. A tag of two words, or a word with its count, is an
//! action with a name whose width the action bounds (`name_width`), and where several tags
//! are read on a tick the action of the highest rank names it.
//!
//! **Words of several parts.** A word may stand further from its next part than letters stand
//! apart: on a 1080p picture the comma and space of `ASSIST, KNOCKED DOWN` leave more empty
//! columns than `word.max_gap` bridges, so the rule read `KNOCKED DOWN` beside the name, a knock
//! where the game showed an assist (Apex Legends). An action
//! with its own `word_gap` reads its word as the run left of the name with that gap: the assist
//! then reads both parts as one word, and the knock, given the same gap, sees the whole line too
//! and does not fit its width; so a word that is the end of a longer line (`ELIMINATED` in
//! `ENEMY SQUAD ELIMINATED`) is not read as the word alone.
//!
//! **Plate.** A game may draw other notices in the banner's place with the same white text, told
//! apart only by the plate behind them (Overwatch: an elimination on a crimson or magenta plate,
//! a save or a shield on a blue one, each with an icon left of its text). A profile with a
//! `plate` takes a candidate with a name only when at least `plate.min_share` of the cells
//! between its word and its name, on the band's rows, hold the plate's class; the text classes
//! need no hue then, and the gap is the one stretch of the line that shows the plate and no
//! text.
//!
//! **Stacked banners.** A game may stack its banners, the newest on top, the older ones pushed
//! down while they live out their time (Overwatch). The better score then often belongs to the
//! older banner, whose name stands longer and clearer, and the rule read the older banner on
//! and on while the newer one never fired. A profile
//! with `newest_on_top` takes, of two hits of one rank whose lines lie at least a band apart,
//! the upper one.
//!
//! The best-scoring candidate of the layout is the hit, with the word's place, which the fusion
//! uses to tell a new kill from the same banner (DT-05). Two candidates whose words share columns
//! are one word seen through two bands, and the band that holds more of the word's cells is the
//! view to read, whatever the scores: a second band of another class two rows into the line showed
//! the top of `ASSIST`, which read `REVIVE` at 0.74 against the whole word's 0.72, three ticks in a
//! row (a recoloured copy of a clip).
//!
//! Cost: every buffer is sized from the profile in [`BannerRule::new`], so a tick allocates
//! nothing; the column sets work on whole 32-bit words (`bits`), and signatures are computed
//! only for candidates whose layout already fits.

pub mod bits;
mod signature;

#[cfg(test)]
mod gap_tests;
#[cfg(test)]
mod tag_tests;
#[cfg(test)]
mod tests;

use std::ops::Range;

use bsp_model::detect::ClassMasks;
use bsp_model::event::EventKind;

use self::bits::{Columns, Run};
use self::signature::{correlation, signature};
use crate::profile::{Action, BannerSpec, Layout, TextMask};

/// A word left of a name, or a word that stands alone, on one text band: what the layout steps
/// (1 to 3) found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub word_class: u8,
    /// The class the band was chosen in: the name's, or the word's when it stands alone.
    pub name_class: u8,
    /// The first row of the text band.
    pub band_top: u16,
    pub word: Run,
    /// `None`: the word stands alone.
    pub name: Option<Run>,
}

impl Candidate {
    /// Empty columns between the word and the name; `None` for a word that stands alone.
    pub fn gap(&self) -> Option<u16> {
        self.name.map(|name| name.left - self.word.right - 1)
    }

    /// Whether `action` may be what the candidate shows: its word's width and, beside a name,
    /// the gap (and the name's class for an action marked `name_class_only`), or no name for an
    /// action that stands alone.
    pub fn fits(&self, action: &Action) -> bool {
        let beside = match (self.name, self.gap()) {
            (Some(name), Some(gap)) => {
                !action.alone
                    && (!action.name_class_only || self.name_class == action.name_class)
                    && within(gap, action.gap)
                    && action.name_width.is_none_or(|width| within(name.width(), width))
            }
            _ => action.alone,
        };
        beside && within(self.word.width(), action.width)
    }
}

/// The best banner of one tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BannerHit {
    /// Index into the profile's banner actions.
    pub action: u8,
    pub event: EventKind,
    /// Normalised cross-correlation of the word with the action's mask.
    pub score: f32,
    /// The action's rank: a hit of a higher rank beats every hit of a lower one.
    pub rank: u8,
    pub layout: Candidate,
    /// The word's text cells on the candidate's line: how much of the word the band shows.
    pub word_cells: u32,
}

impl BannerHit {
    /// Whether this hit is the one to keep against `other`: the word of the higher rank, then
    /// the fuller view of a word both read, then, where the newest banner stands on top
    /// (`stacked`, the band's rows), the upper of two lines, else the better score.
    fn beats(&self, other: &Self, stacked: Option<u16>) -> bool {
        if self.rank != other.rank {
            return self.rank > other.rank;
        }
        let (a, b) = (self.layout.word, other.layout.word);
        let one_word = a.left <= b.right && b.left <= a.right;
        if one_word && self.word_cells != other.word_cells {
            return self.word_cells > other.word_cells;
        }
        let (top, other_top) = (self.layout.band_top, other.layout.band_top);
        if let Some(rows) = stacked
            && top.abs_diff(other_top) >= rows
        {
            return top < other_top;
        }
        self.score > other.score
    }
}

/// The rule with its buffers; one per detector.
#[derive(Clone, Debug)]
pub struct BannerRule {
    spec: BannerSpec,
    /// The signature of each action's mask.
    references: Vec<Vec<f32>>,
    finder: LayoutFinder,
    scratch: Scratch,
    /// The signature of the word being checked.
    word: Vec<f32>,
    /// The words of the last [`BannerRule::words`], at most [`MAX_WORDS`].
    seen: Vec<BannerHit>,
}

/// The most words [`BannerRule::words`] reads on one tick: our own bound, twice the six players
/// of the largest team whose badges were seen side by side (Deadlock, `crate::tally`).
pub const MAX_WORDS: usize = 12;

/// Steps 1 to 3 with their buffers.
#[derive(Clone, Debug)]
struct LayoutFinder {
    row_counts: Vec<u32>,
    bands: Vec<u16>,
    name_cols: Columns,
    text_cols: Columns,
}

/// Column counts and their smoothed copy, as wide as the grid.
#[derive(Clone, Debug)]
struct Scratch {
    counts: Vec<f32>,
    smooth: Vec<f32>,
}

/// The signature of a mask, `bins` long; `None` when it holds no word.
pub fn mask_signature(mask: &TextMask, bins: u16) -> Option<Vec<f32>> {
    #[expect(clippy::cast_precision_loss, reason = "cell counts stay far below 2^24")]
    let counts: Vec<f32> = mask.column_counts().map(|c| c as f32).collect();
    let mut smooth = vec![0.0; counts.len()];
    let mut out = vec![0.0; usize::from(bins)];
    signature(&counts, &mut smooth, &mut out).then_some(out)
}

/// The rows a word's signature and its mask cover: the band and `word.line_pad` rows on each
/// side, within the grid.
pub fn line_rows(spec: &BannerSpec, band_top: u16) -> Range<u16> {
    let start = band_top.saturating_sub(spec.word.line_pad);
    let end = band_top
        .saturating_add(spec.band.rows)
        .saturating_add(spec.word.line_pad)
        .min(spec.region.grid_h);
    start..end
}

impl BannerRule {
    /// The rule for a checked profile's banner; the loader guarantees every mask has a
    /// signature (an empty one would never match).
    pub fn new(spec: &BannerSpec) -> Self {
        let bins = usize::from(spec.signature_bins);
        let (grid_w, grid_h) = (spec.region.grid_w, spec.region.grid_h);
        let references = spec
            .actions
            .iter()
            .map(|a| {
                mask_signature(&a.mask, spec.signature_bins).unwrap_or_else(|| vec![0.0; bins])
            })
            .collect();
        Self {
            spec: spec.clone(),
            references,
            finder: LayoutFinder {
                row_counts: vec![0; usize::from(grid_h)],
                bands: Vec::with_capacity(usize::from(spec.band.max_bands)),
                name_cols: Columns::new(grid_w),
                text_cols: Columns::new(grid_w),
            },
            scratch: Scratch {
                counts: vec![0.0; usize::from(grid_w)],
                smooth: vec![0.0; usize::from(grid_w)],
            },
            word: vec![0.0; bins],
            seen: Vec::with_capacity(MAX_WORDS),
        }
    }

    /// Every candidate of `masks` (steps 1 to 3) in every layout, richest band first;
    /// `tools/detect-eval` cuts masks with it.
    pub fn candidates(&mut self, masks: &ClassMasks, mut visit: impl FnMut(Candidate)) {
        for layout in &self.spec.layouts {
            self.finder.each(masks, &self.spec, layout, |candidate, _| visit(candidate));
        }
    }

    /// Every candidate of `masks` as `action` reads it (its own word gap, module doc), in every
    /// layout; `tools/detect-eval` cuts the action's mask from it.
    pub fn candidates_as(
        &mut self,
        masks: &ClassMasks,
        action: &Action,
        mut visit: impl FnMut(Candidate),
    ) {
        for layout in &self.spec.layouts {
            self.finder.each(masks, &self.spec, layout, |candidate, text_cols| {
                if let Some(read) = read_as(&self.spec, text_cols, candidate, action) {
                    visit(read);
                }
            });
        }
    }

    /// The banner in `masks`, which must have the banner region's grid: the best of the first
    /// layout that finds one, unless a later layout finds a word of a higher rank. The layouts
    /// after a hit are read only while an action of a higher rank than the hit's exists.
    pub fn scan(&mut self, masks: &ClassMasks) -> Option<BannerHit> {
        let top = self.spec.actions.iter().map(|action| action.rank).max().unwrap_or(0);
        let mut best: Option<BannerHit> = None;
        for layout in 0..self.spec.layouts.len() {
            if best.is_some_and(|hit| hit.rank >= top) {
                break;
            }
            let hit = self.scan_layout(masks, layout);
            if let Some(hit) = hit.filter(|hit| best.is_none_or(|b| hit.rank > b.rank)) {
                best = Some(hit);
            }
        }
        best
    }

    /// The best banner of the layout `index`.
    fn scan_layout(&mut self, masks: &ClassMasks, index: usize) -> Option<BannerHit> {
        let mut best: Option<BannerHit> = None;
        let stacked = self.stacked();
        self.each_hit(masks, index, |hit| {
            if best.is_none_or(|b| hit.beats(&b, stacked)) {
                best = Some(hit);
            }
        });
        best
    }

    /// The rows two lines of one rank lie apart at least for the upper one to win, in a profile
    /// that stacks its newest line on top (module doc).
    fn stacked(&self) -> Option<u16> {
        self.spec.newest_on_top.then_some(self.spec.band.rows)
    }

    /// Every word in `masks`, each once: what a profile whose words stand side by side, each a
    /// badge of its own, counts (`crate::tally`). Two readings whose words share columns are one
    /// word, and the better one stays (`BannerHit::beats`); the words past [`MAX_WORDS`] are
    /// not read.
    pub fn words(&mut self, masks: &ClassMasks) -> &[BannerHit] {
        let stacked = self.stacked();
        let mut seen = std::mem::take(&mut self.seen);
        seen.clear();
        for layout in 0..self.spec.layouts.len() {
            self.each_hit(masks, layout, |hit| {
                let word = hit.layout.word;
                let same = |kept: &BannerHit| {
                    kept.layout.word.left <= word.right && word.left <= kept.layout.word.right
                };
                if let Some(kept) = seen.iter_mut().find(|kept| same(kept)) {
                    if hit.beats(kept, stacked) {
                        *kept = hit;
                    }
                } else if seen.len() < MAX_WORDS {
                    seen.push(hit);
                }
            });
        }
        self.seen = seen;
        &self.seen
    }

    /// Every reading of every layout that reaches its action's `min_score`, before the hits are
    /// weighed against each other; `tools/detect-eval probe` lists them.
    pub fn readings(&mut self, masks: &ClassMasks, mut visit: impl FnMut(BannerHit)) {
        for layout in 0..self.spec.layouts.len() {
            self.each_hit(masks, layout, &mut visit);
        }
    }

    /// The words the last [`BannerRule::words`] read.
    pub fn last_words(&self) -> &[BannerHit] {
        &self.seen
    }

    /// Every reading of the layout `index` that reaches its action's `min_score`: each candidate
    /// as each action that fits it, the word read with the action's own gap where it has one
    /// (module doc, Words of several parts).
    fn each_hit(&mut self, masks: &ClassMasks, index: usize, mut visit: impl FnMut(BannerHit)) {
        let Self { spec, references, finder, scratch, word, .. } = self;
        let Some(layout) = spec.layouts.get(index) else { return };
        finder.each(masks, spec, layout, |found, text_cols| {
            if !on_plate(masks, spec, &found) {
                return;
            }
            let line = line_rows(spec, found.band_top);
            // The signature of the word last read and the run it was read from.
            let mut signed: Option<(Run, Option<u32>)> = None;
            for (i, action) in spec.actions.iter().enumerate() {
                let Some(candidate) = read_as(spec, text_cols, found, action) else { continue };
                if !candidate.fits(action) {
                    continue;
                }
                let word_cells = match signed {
                    Some((run, cells)) if run == candidate.word => cells,
                    _ => {
                        let cells = column_signature(
                            masks,
                            layout.word_class,
                            &line,
                            candidate.word,
                            scratch,
                            word,
                        );
                        signed = Some((candidate.word, cells));
                        cells
                    }
                };
                let (Some(reference), Some(word_cells)) = (references.get(i), word_cells) else {
                    continue;
                };
                let hit = BannerHit {
                    action: u8::try_from(i).unwrap_or(u8::MAX),
                    event: action.event,
                    score: correlation(word, reference),
                    rank: action.rank,
                    layout: candidate,
                    word_cells,
                };
                if hit.score < action.min_score {
                    continue;
                }
                visit(hit);
            }
        });
    }
}

/// `found` as `action` reads it: with the word left of the name taken with the action's own
/// gap where it has one, `None` when that word no longer sits where the banner does.
fn read_as(
    spec: &BannerSpec,
    text_cols: &Columns,
    found: Candidate,
    action: &Action,
) -> Option<Candidate> {
    let (Some(gap), Some(name)) = (action.word_gap, found.name) else { return Some(found) };
    if gap == spec.word.max_gap {
        return Some(found);
    }
    let lo = name.left.saturating_sub(spec.word.search);
    let word = text_cols.last_run_before(lo, name.left, gap)?;
    centred(spec, Run { left: word.left, right: name.right }).then_some(Candidate { word, ..found })
}

/// Whether `candidate` sits on the profile's plate (module doc, Plate): always without a plate
/// or without a name.
fn on_plate(masks: &ClassMasks, spec: &BannerSpec, candidate: &Candidate) -> bool {
    let (Some(plate), Some(name)) = (spec.plate, candidate.name) else { return true };
    let columns = candidate.word.right + 1..name.left;
    let rows =
        candidate.band_top..candidate.band_top.saturating_add(spec.band.rows).min(masks.grid_h());
    let cells =
        u32::from(columns.end.saturating_sub(columns.start)) * u32::from(rows.end - rows.start);
    if cells == 0 {
        return false;
    }
    let held: u32 = rows
        .flat_map(|y| columns.clone().map(move |x| (x, y)))
        .map(|(x, y)| u32::from(masks.get(plate.class, x, y)))
        .sum();
    #[expect(clippy::cast_precision_loss, reason = "cell counts stay far below 2^24")]
    let share = held as f32 / cells as f32;
    share >= plate.min_share
}

impl LayoutFinder {
    fn each(
        &mut self,
        masks: &ClassMasks,
        spec: &BannerSpec,
        layout: &Layout,
        mut visit: impl FnMut(Candidate, &Columns),
    ) {
        if masks.grid_w() != spec.region.grid_w || masks.grid_h() != spec.region.grid_h {
            return;
        }
        let Self { row_counts, bands, name_cols, text_cols } = self;
        let word_class = layout.word_class;
        if layout.alone() {
            choose_bands(masks, word_class, spec, row_counts, bands);
            for &band_top in bands.iter() {
                let rows = line_rows(spec, band_top);
                text_cols.fill_at_least(masks, word_class, &rows, spec.column_min_cells);
                // A run at the region's edge is a word the region cuts off.
                let whole = |run: &Run| run.left > 0 && run.right + 1 < spec.region.grid_w;
                let runs = text_cols.runs(spec.word.max_gap).filter(whole);
                for word in runs.filter(|&run| centred(spec, run)) {
                    let name_class = word_class;
                    visit(
                        Candidate { word_class, name_class, band_top, word, name: None },
                        text_cols,
                    );
                }
            }
        }
        for &name_class in &layout.name_classes {
            choose_bands(masks, name_class, spec, row_counts, bands);
            for &band_top in bands.iter() {
                let rows = line_rows(spec, band_top);
                name_cols.fill_at_least(masks, name_class, &rows, spec.column_min_cells);
                text_cols.fill_at_least(masks, word_class, &rows, spec.column_min_cells);
                for name in name_cols.runs(spec.name.max_gap) {
                    if let Some(word) = word_left_of(spec, text_cols, name) {
                        let name = Some(name);
                        visit(
                            Candidate { word_class, name_class, band_top, word, name },
                            text_cols,
                        );
                    }
                }
            }
        }
    }
}

/// Step 1: up to `max_bands` non-overlapping bands of `class`, richest first, into `bands`.
fn choose_bands(
    masks: &ClassMasks,
    class: u8,
    spec: &BannerSpec,
    row_counts: &mut [u32],
    bands: &mut Vec<u16>,
) {
    for (y, count) in (0_u16..).zip(row_counts.iter_mut()) {
        *count = masks.row_count(class, y);
    }
    bands.clear();
    let rows = usize::from(spec.band.rows);
    let [first, last] = spec.band.top;
    while bands.len() < usize::from(spec.band.max_bands) {
        let mut pick: Option<(u16, u32)> = None;
        for top in first..=last {
            if bands.iter().any(|&b| b.abs_diff(top) < spec.band.rows) {
                continue;
            }
            let sum: u32 = row_counts.iter().skip(usize::from(top)).take(rows).sum();
            if sum >= spec.band.min_cells && pick.is_none_or(|(_, best)| sum > best) {
                pick = Some((top, sum));
            }
        }
        let Some((top, _)) = pick else { break };
        bands.push(top);
    }
}

/// Steps 2 and 3 for one name run: the word directly left of it and the position check.
fn word_left_of(spec: &BannerSpec, text_cols: &Columns, name: Run) -> Option<Run> {
    if !within(name.width(), spec.name.width) {
        return None;
    }
    let lo = name.left.saturating_sub(spec.word.search);
    let word = text_cols.last_run_before(lo, name.left, spec.word.max_gap)?;
    centred(spec, Run { left: word.left, right: name.right }).then_some(word)
}

/// Step 3: whether the middle of `span`, a word and its name or a word alone, lies where the
/// profile has the banner.
fn centred(spec: &BannerSpec, span: Run) -> bool {
    let middle =
        f32::midpoint(f32::from(span.left), f32::from(span.right)) / f32::from(spec.region.grid_w);
    (middle - spec.centre.at).abs() <= spec.centre.tolerance
}

/// The signature of the cells of `class` in `rows` and the columns of `run`, into `out`, and
/// how many cells those are; `None` when they give no signature.
fn column_signature(
    masks: &ClassMasks,
    class: u8,
    rows: &Range<u16>,
    run: Run,
    scratch: &mut Scratch,
    out: &mut [f32],
) -> Option<u32> {
    let n = usize::from(run.width()).min(scratch.counts.len());
    let counts = scratch.counts.get_mut(..n)?;
    counts.fill(0.0);
    let mut cells = 0;
    for y in rows.clone() {
        let words = masks.row(class, y);
        for (x, count) in (run.left..).zip(counts.iter_mut()) {
            let set = words.get(usize::from(x / 32)).is_some_and(|w| w >> (x % 32) & 1 == 1);
            *count += f32::from(u8::from(set));
            cells += u32::from(set);
        }
    }
    signature(counts, &mut scratch.smooth, out).then_some(cells)
}

const fn within(value: u16, range: [u16; 2]) -> bool {
    value >= range[0] && value <= range[1]
}
