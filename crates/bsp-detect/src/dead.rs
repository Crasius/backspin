//! The dead-state rule (rule `detect`, DT-03): whether the player is dead, read from HUD
//! elements that show only then. While the player is dead the game shows a teammate's HUD, and a
//! banner on it is that teammate's event, so [`crate::Detector`] drops the event it fires.
//!
//! Each check reads the masks of its own region, once per class of the rule: the share of cells
//! in the class over the rows the element fills (lit) and over rows beside it that the element
//! never reaches (clear). It holds in a class when lit is at least `min_lit` and clear at most
//! `max_clear`. The clear rows make a check two-sided: a red wall or a damage flash that colours
//! the whole area lights both and fails it.
//!
//! The rule names no colour of its own. The elements have one colour of the game's
//! palette, crimson by default, and a colour-blind setting may give them another, so the profile
//! lists the classes they may have, the name classes, which together take every hue. What tells
//! the elements from the scene is their place and that they stay:
//! - **Enter** when at least `enter_checks` hold in one class on one tick, or when as many hold
//!   on `mixed_ticks` ticks in a row, each in any class. Each check's class at that tick is the
//!   one the state keeps for it. A check with `stay_ticks` counts toward entering only once it
//!   has held that many ticks in a row, in any class.
//! - **Hold** while at least `hold_checks` hold in their kept class.
//! - **Release** after `release_ticks` consecutive ticks with fewer. The state still holds on
//!   those ticks.
//!
//! THE FINALS declares two checks, the respawn bar at the bottom and the top of the ELIMINATED BY
//! header at the right, and enters on both and holds on either. One element showing alone while
//! the player is alive, such as a red surface behind the bar, cannot suppress the player's
//! banner; one element missing while the player is dead (the header's gaps, the scoreboard
//! dimming the bar) cannot let a watched banner through. The header appears when the game
//! switches from the death camera to a teammate, before the teammate's banners do, so the
//! player's own banners during the death camera (a trade) are kept. Checks that hold in
//! different classes enter only when they stay: during three death cameras of the test clips the
//! bar was up and something blue lay on the header's rows for one or two ticks, which would have
//! begun the state four seconds early, while a bar and a header the game gave two hues stay for
//! seconds.
//!
//! Deadlock declares the `Respawn in:` label at the bottom and the key icons of the spectator panel
//! at the top right. An overlay over the panel lit the key-icon check on and off for seconds while
//! the player lived, and red at the bottom lit the label check for one tick: the state began on
//! that tick and dropped the player's own assist. The label comes with the death camera and stays
//! for seconds before the panel shows, so the label's check has `stay_ticks`: one lit tick of red
//! at the bottom no longer enters, and a real death has its label up long before the panel. Every
//! buffer is allocated in [`DeadRule::new`]; a step allocates nothing.

use bsp_model::detect::ClassMasks;

use crate::profile::{DeadCheck, DeadSpec};

/// What one check read on a tick in one class.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    /// The share of the lit rows' cells in the class.
    pub lit: f32,
    /// The share of the clear rows' cells in it.
    pub clear: f32,
    pub holds: bool,
}

/// The rule's state; one per detector.
#[derive(Clone, Debug)]
pub struct DeadRule {
    spec: DeadSpec,
    /// Every check's reading of the last tick in every class: check-major, the spec's class
    /// order within a check.
    all: Vec<Reading>,
    /// Every check's reading in the class [`DeadRule::readings`] shows.
    shown: Vec<Reading>,
    /// The class the state keeps for each check, as an index into the spec's classes.
    kept: Vec<usize>,
    /// Consecutive ticks on which enough checks held, in whatever class.
    mixed: u16,
    /// Per check, the consecutive ticks it held in any class.
    streak: Vec<u16>,
    dead: bool,
    /// Consecutive ticks below `hold_checks` while dead.
    quiet: u16,
}

impl DeadRule {
    pub fn new(spec: &DeadSpec) -> Self {
        Self {
            spec: spec.clone(),
            all: vec![Reading::default(); spec.checks.len() * spec.classes.len()],
            shown: vec![Reading::default(); spec.checks.len()],
            kept: vec![0; spec.checks.len()],
            mixed: 0,
            streak: vec![0; spec.checks.len()],
            dead: false,
            quiet: 0,
        }
    }

    /// One tick with the masks of the checks' regions, in check order. A check whose masks are
    /// missing or of another grid does not hold. Returns whether the player is dead.
    pub fn step(&mut self, masks: &[ClassMasks]) -> bool {
        let classes = self.spec.classes.len().max(1);
        let cells =
            self.spec.checks.iter().enumerate().flat_map(|(i, check)| {
                self.spec.classes.iter().map(move |&class| (i, check, class))
            });
        for ((i, check, class), reading) in cells.zip(&mut self.all) {
            *reading = masks.get(i).map_or_else(Reading::default, |m| read(check, class, m));
        }
        let all = &self.all;
        // Each check's first class that holds it.
        let of_check = |i: usize| all.iter().skip(i * classes).take(classes).position(|r| r.holds);
        for (i, streak) in self.streak.iter_mut().enumerate() {
            *streak = if of_check(i).is_some() { streak.saturating_add(1) } else { 0 };
        }
        // A check counts toward entering once it stayed its `stay_ticks`.
        let stayed = |i: usize| {
            let need = self.spec.checks.get(i).map_or(0, |check| check.stay_ticks);
            self.streak.get(i).is_some_and(|&streak| streak >= need)
        };
        let enter = usize::from(self.spec.enter_checks);
        let holding = |class: usize| {
            (0..self.kept.len()).filter(move |&i| stayed(i) && all[i * classes + class].holds)
        };
        let one_class = (0..classes).find(|&k| holding(k).count() >= enter);
        let any_class =
            (0..self.kept.len()).filter(|&i| stayed(i)).filter_map(of_check).count() >= enter;
        self.mixed = if any_class { self.mixed.saturating_add(1) } else { 0 };
        if let Some(class) = one_class {
            self.kept.fill(class);
            (self.dead, self.quiet) = (true, 0);
        } else if self.mixed >= self.spec.mixed_ticks {
            for (i, kept) in self.kept.iter_mut().enumerate() {
                *kept = of_check(i).unwrap_or(*kept);
            }
            (self.dead, self.quiet) = (true, 0);
        } else if self.dead && self.held() >= self.spec.hold_checks.into() {
            self.quiet = 0;
        } else if self.dead {
            self.quiet = self.quiet.saturating_add(1);
            self.dead = self.quiet < self.spec.release_ticks;
        }
        let fullest = fullest(&self.all, classes);
        for (i, reading) in self.shown.iter_mut().enumerate() {
            let class = if self.dead { self.kept[i] } else { fullest };
            *reading = self.all[i * classes + class];
        }
        self.dead
    }

    /// The checks that hold in the class the state keeps for them.
    fn held(&self) -> usize {
        let classes = self.spec.classes.len().max(1);
        self.kept.iter().enumerate().filter(|&(i, &k)| self.all[i * classes + k].holds).count()
    }

    pub const fn is_dead(&self) -> bool {
        self.dead
    }

    /// Whether the player lives, and nothing on the last tick says that this ends.
    pub(crate) const fn is_at_rest(&self) -> bool {
        !self.dead && self.mixed == 0
    }

    /// The ticks a fired event waits for the state to begin (`crate::detector`).
    pub const fn settle_ticks(&self) -> u16 {
        self.spec.settle_ticks
    }

    /// Every check's reading of the last tick, in check order: in the class the state keeps for
    /// the check while the player is dead, else in the one class the checks read the most of.
    pub fn readings(&self) -> &[Reading] {
        &self.shown
    }
}

/// The class with the most checks holding, then the largest lit shares; the first on a tie.
fn fullest(all: &[Reading], classes: usize) -> usize {
    let weight = |class: usize| {
        let of_class = all.iter().skip(class).step_by(classes);
        (of_class.clone().filter(|r| r.holds).count(), of_class.map(|r| r.lit).sum::<f32>())
    };
    (1..classes).fold(0, |best, class| {
        let (held, lit) = weight(class);
        let (best_held, best_lit) = weight(best);
        if held > best_held || (held == best_held && lit > best_lit) { class } else { best }
    })
}

/// A check in `class` on masks of its region's grid; masks of another grid read nothing.
fn read(check: &DeadCheck, class: u8, masks: &ClassMasks) -> Reading {
    let grid = (check.region.grid_w, check.region.grid_h);
    if (masks.grid_w(), masks.grid_h()) != grid || class >= masks.classes() {
        return Reading::default();
    }
    let lit = share(masks, class, check.lit_rows);
    let clear = share(masks, class, check.clear_rows);
    Reading { lit, clear, holds: lit >= check.min_lit && clear <= check.max_clear }
}

/// The share of the cells of rows `[first, last]` in `class`.
#[expect(clippy::cast_precision_loss, reason = "cell counts stay far below 2^24")]
fn share(masks: &ClassMasks, class: u8, [first, last]: [u16; 2]) -> f32 {
    let set: u32 = (first..=last).map(|y| masks.row_count(class, y)).sum();
    let cells = u32::from(last - first + 1) * u32::from(masks.grid_w());
    set as f32 / cells as f32
}

#[cfg(test)]
mod tests;
