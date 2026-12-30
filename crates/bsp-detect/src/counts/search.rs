//! Where the two numbers stand: every form, size and stretch of the profile is tried on a copy of
//! one tick's masks, a bounded piece of work per tick (rule `detect`, DT-04), so the player sets
//! nothing and no tick is long.
//!
//! The place is the one that reads best of all, never the first that reads surely: at another size
//! or stretch the figure may still fit, and what stands beside it passes for a digit. A search
//! takes many ticks and is wasted on a copy whose ground hides the numbers, so there are three
//! kinds, all with that end:
//! - **Every other copy gets a quick look** at the size and stretch most players have. It ends
//!   with a place only where both numbers fit almost whole ([`CERTAIN`]).
//! - **The copies between get the whole search**, which ends early at such a place, too.
//! - **A place found is held against all others** on a later copy (`crate::counts`, 2): the place
//!   itself first, and at once the end when it is not read there, then every other one.

use bsp_model::detect::ClassMasks;

use super::glyph::{Laid, Lead, Place, Read, bits_of, lead_column};
use super::is_sure;
use crate::profile::{CountsForm, CountsSpec};

/// The lead's score that makes a row worth a look, in percent.
const LEAD: i32 = 60;
/// The cells left and right of its reckoned column the lead is looked for: what half a step of
/// the scales moves it at the widest stretch.
const LEAD_REACH: u32 = 1;
/// The window cells one tick may lay numbers on (our own bound).
const WORK: usize = 9_000;
/// The score of both numbers that ends a search at once, in percent.
const CERTAIN: i32 = 90;
/// The free rows above and below a form without a lead.
const FREE_ROWS: usize = 2;

/// A place the numbers were found at, with the shift of each side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub form: usize,
    pub place: Place,
    pub shift: [[f32; 2]; 2],
}

impl Found {
    /// Whether `other` is the same form at the same size and stretch, a row apart at most.
    pub fn is_beside(&self, other: &Self) -> bool {
        self.is_at(other.form, &other.place) && self.place.top.abs_diff(other.place.top) <= 1
    }

    /// Whether `place` has this one's form, size and stretch.
    fn is_at(&self, form: usize, place: &Place) -> bool {
        (form, [place.across, place.down]) == (self.form, [self.place.across, self.place.down])
    }
}

/// The best shift of a side for one row shift.
#[derive(Clone, Copy, Debug, Default)]
struct Best {
    read: Read,
    shift: [f32; 2],
}

/// The fine look at one place: every shift of both sides.
#[derive(Clone, Copy, Debug)]
struct Fine {
    form: usize,
    place: Place,
    next: usize,
    /// Per row shift, the best of both sides.
    best: [[Best; 2]; Fine::ROW_SHIFTS],
}

impl Fine {
    /// Row shifts tried at most: one step up, none, one down.
    const ROW_SHIFTS: usize = 3;
}

/// The search over the copy of one tick.
#[derive(Clone, Debug)]
pub struct Search {
    copy: ClassMasks,
    is_filled: bool,
    /// The next try: a form at a stretch and a scale.
    next: usize,
    fine: Option<Fine>,
    /// The place that read best so far, how well, and whether that is good enough.
    best: Option<(i32, Found, bool)>,
    /// The best reads so well that no other needs a try.
    is_certain: bool,
    /// Only the likeliest size and stretch are tried on this copy, and only a certain place counts
    /// (module doc).
    is_quick: bool,
    laid: Laid,
    /// The rows of the copy around both leads, per level.
    rows: Vec<[[u64; MAX_GRID_ROWS]; 2]>,
}

/// The rows of a region this rule reads at most.
pub const MAX_GRID_ROWS: usize = 256;

impl Search {
    /// For masks of `classes` colour classes.
    pub fn new(spec: &CountsSpec, classes: u8) -> Self {
        let region = &spec.region;
        Self {
            copy: ClassMasks::new(region.grid_w, region.grid_h, classes),
            is_filled: false,
            next: 0,
            fine: None,
            best: None,
            is_certain: false,
            is_quick: true,
            laid: Laid::empty(),
            rows: vec![[[0; MAX_GRID_ROWS]; 2]; spec.levels.len()],
        }
    }

    /// Forgets the copy: the next step takes a new one and starts with the first try.
    pub const fn restart(&mut self) {
        self.is_filled = false;
        self.next = 0;
        self.fine = None;
        self.best = None;
        self.is_certain = false;
        self.is_quick = true;
    }

    /// Whether the next step starts with a new copy.
    pub const fn is_new(&self) -> bool {
        !self.is_filled
    }

    /// One tick's work; at the search's end the best place, when the copy shows both numbers there
    /// (module doc). With a `trial` it is held against all others.
    pub fn step(
        &mut self,
        spec: &CountsSpec,
        masks: &ClassMasks,
        trial: Option<&Found>,
    ) -> Option<Found> {
        if !self.is_filled {
            if self.copy.words().len() != masks.words().len() {
                return None;
            }
            self.copy.words_mut().copy_from_slice(masks.words());
            self.is_filled = true;
        }
        if let Some(fine) = self.fine.take() {
            self.fine = self.look_closer(spec, fine);
            return None;
        }
        let Some((form, place)) = self.next_try(spec, trial) else {
            let is_good = trial.is_some() || !self.is_quick || self.is_certain;
            let best = self.best.filter(|(_, _, is_sure)| *is_sure && is_good);
            // A trial's end says nothing of other places, so a quick look follows it.
            let is_quick = trial.is_some() || !self.is_quick;
            self.restart();
            self.is_quick = is_quick;
            return best.map(|(_, found, _)| found);
        };
        let top = if spec.forms[form].lead.is_some() {
            self.scan_lead(spec, &spec.forms[form], &place)
        } else {
            self.scan_free(spec, &spec.forms[form], &place)
        };
        self.fine = top.map(|top| Fine {
            form,
            place: Place { top, ..place },
            next: 0,
            best: Default::default(),
        });
        None
    }

    /// The next place to try on this copy; `None` once nothing is left that could change what
    /// the search ends with.
    fn next_try(&mut self, spec: &CountsSpec, trial: Option<&Found>) -> Option<(usize, Place)> {
        let n = self.next;
        self.next += 1;
        let Some(trial) = trial else {
            let is_over = self.is_certain || self.is_quick && n >= spec.forms.len();
            return spec.hypothesis(n).filter(|_| !is_over);
        };
        let Some(n) = n.checked_sub(1) else { return Some((trial.form, trial.place)) };
        if !self.best.is_some_and(|(_, _, is_sure)| is_sure) {
            return None;
        }
        let other = spec.hypothesis(n)?;
        if trial.is_at(other.0, &other.1) { self.next_try(spec, Some(trial)) } else { Some(other) }
    }

    /// The row on which both sides show the form's lead best.
    fn scan_lead(&mut self, spec: &CountsSpec, form: &CountsForm, place: &Place) -> Option<i32> {
        // The leads' left edges: the left side's is the same for every number, the right side's
        // moves with the number's width.
        let columns = |side: usize| {
            let values = [1, 3, 0];
            values.map(|value| lead_column(form, form.sides[side], value, place))
        };
        let (left, right) = (columns(0), columns(1));
        let whole = |at: f32| at.floor();
        let mut best = None;
        #[expect(clippy::cast_possible_truncation, reason = "a column of a grid of at most 2048")]
        let first = |at: &[f32; 3]| {
            whole(at.iter().copied().fold(f32::MAX, f32::min)) as i32 - 1 - LEAD_REACH.cast_signed()
        };
        let from = [first(&left), first(&right)];
        let height = usize::from(spec.region.grid_h).min(MAX_GRID_ROWS);
        for (level, sides) in spec.levels.iter().zip(self.rows.iter_mut()) {
            for (side, from) in sides.iter_mut().zip(from) {
                for (y, row) in (0..spec.region.grid_h).zip(side.iter_mut()) {
                    *row = bits_of(self.copy.row(*level, y), from);
                }
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "a column of a grid of at most 2048")]
        let lead = |at: &[f32; 3], from: i32| {
            // Numbers of one width, and all of a side measured to its start, have one column.
            let is_new = |n: usize| !at[..n].contains(&at[n]);
            [0, 1, 2].map(|n| {
                let inset = at[n] - from as f32 - LEAD_REACH as f32;
                Lead::new(form, place, inset).filter(|_| is_new(n))
            })
        };
        let leads = [lead(&left, from[0]), lead(&right, from[1])];
        let rows = leads[0][0].as_ref()?.rows;
        for top in 0..height.checked_sub(rows)? {
            for sides in &self.rows {
                let score = |side: usize| {
                    let rows = sides[side].get(top..)?;
                    let shifts = 0..=2 * LEAD_REACH;
                    let tries = leads[side].iter().flatten();
                    tries
                        .flat_map(|lead| shifts.clone().map(move |shift| (lead, shift)))
                        .filter_map(|(lead, shift)| lead.score(rows, shift, LEAD))
                        .max()
                };
                let Some(score) = score(0).and_then(|left| Some(left.min(score(1)?))) else {
                    continue;
                };
                if best.is_none_or(|(least, _)| score > least) {
                    best = Some((score, i32::try_from(top).ok()? + 1));
                }
            }
        }
        best.map(|(_, top)| top)
    }

    /// The row on which both sides show a lit stretch as high as a digit, with free rows above
    /// and below it: a form without a lead stands on ground of its own.
    fn scan_free(&self, spec: &CountsSpec, form: &CountsForm, place: &Place) -> Option<i32> {
        let digit = form.widest * place.across;
        let windows = form.sides.map(|side| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "columns of a grid of at most 2048"
            )]
            let from = (place.middle + side.at * place.across - digit / 2.0).floor() as i32 - 1;
            from
        });
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a digit")]
        let columns = (digit.ceil() as u32 + 3).min(64);
        let mask = u64::MAX >> (64 - columns);
        let wanted = form.height * place.down;
        spec.levels.iter().find_map(|level| {
            let lit = |y: u16, from: i32| bits_of(self.copy.row(*level, y), from) & mask != 0;
            let tops = windows.map(|from| {
                Stretches { at: 0, end: spec.region.grid_h, wanted }.first(|y| lit(y, from))
            });
            let [Some(left), Some(right)] = tops else { return None };
            (left.abs_diff(right) <= 1).then(|| i32::from(left.min(right)))
        })
    }

    /// A tick's share of the fine look: what is left of it; once every shift was tried, the
    /// place counts when it reads better than every one before.
    fn look_closer(&mut self, spec: &CountsSpec, mut fine: Fine) -> Option<Fine> {
        let form = &spec.forms[fine.form];
        let columns = 2 * form.reach + 1;
        let all = 2 * Fine::ROW_SHIFTS * columns;
        let mut work = 0;
        while fine.next < all && work < WORK {
            let (side, rest) = (fine.next % 2, fine.next / 2);
            let (row, column) = (rest / columns, rest % columns);
            #[expect(clippy::cast_precision_loss, reason = "a handful of steps")]
            let shift =
                [(column as f32 - form.reach as f32) * form.step, (row as f32 - 1.0) * form.step];
            let is_laid = self.laid.lay(form, form.sides[side], &fine.place, shift);
            let read = is_laid.then(|| self.laid.read(&self.copy, spec, spec.min_found)).flatten();
            if let Some(read) = read {
                let best = &mut fine.best[row][side];
                if best.read.rank() < read.rank() {
                    *best = Best { read, shift };
                }
            }
            work += self.laid.cells();
            fine.next += 1;
        }
        if fine.next < all {
            return Some(fine);
        }
        let both = |best: &[Best; 2]| best[0].read.rank() + best[1].read.rank();
        let best = fine.best.iter().max_by_key(|best| both(best)).copied().unwrap_or_default();
        let found =
            Found { form: fine.form, place: fine.place, shift: best.map(|side| side.shift) };
        let is_found = |side: &Best| side.read.score >= spec.min_found && is_sure(spec, side.read);
        let is_sure = best.iter().all(is_found);
        if self.best.is_none_or(|(score, ..)| both(&best) > score) {
            self.best = Some((both(&best), found, is_sure));
            self.is_certain = is_sure && best.iter().all(|side| side.read.score >= CERTAIN);
        }
        None
    }
}

/// The runs of lit rows of a window.
struct Stretches {
    at: u16,
    end: u16,
    /// The height looked for, in rows.
    wanted: f32,
}

impl Stretches {
    /// The first row of the first run as high as wanted with free rows around it.
    fn first(mut self, lit: impl Fn(u16) -> bool) -> Option<u16> {
        let free = u16::try_from(FREE_ROWS).unwrap_or(u16::MAX);
        while self.at < self.end {
            let top = (self.at..self.end).find(|y| lit(*y))?;
            let bottom = (top..self.end).find(|y| !lit(*y))?;
            let is_free = top >= free
                && (top - free..top).all(|y| !lit(y))
                && bottom + free <= self.end
                && (bottom..bottom + free).all(|y| !lit(y));
            if is_free && (f32::from(bottom - top) - self.wanted).abs() <= 1.6 {
                return Some(top);
            }
            self.at = bottom + 1;
        }
        None
    }
}
