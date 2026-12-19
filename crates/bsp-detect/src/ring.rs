//! The emblem ring rule (rule `detect`, DT-03, DT-05): a circle of one class drawn at a fixed
//! place for a while after the player's own event, whatever the emblem inside it shows.
//!
//! VALORANT shows the player's kill as an emblem in a ring below the crosshair, for about 1.5 s,
//! drawn anew for each kill. What the ring holds changes with
//! the weapon's skin: a skull by default, a skin's own picture otherwise, a red sign for a
//! headshot on the default skull; a skin may colour the ring or break it into arcs too. The ring
//! keeps its place and roughly its size, so the rule reads the ring alone, and the emblem never
//! names the event. The class it reads is the profile's: VALORANT's is a contrast class (thin
//! cells that stand out from the rows above and below them, of any hue), so a ring of any colour
//! lights it and an even surface lights none.
//!
//! Per tick, on the `ClassMasks` of the ring's region, a square of square cells centred on the
//! ring (every threshold from the profile's [`RingSpec`]):
//! 1. **Sectors.** The cells around the centre are split into `sectors` equal angles. For each
//!    radius of `radius`, the sectors with a cell of the class within `width` cells of that
//!    radius are lit.
//! 2. **Clear beside.** Of the cells `clear` cells inside the radius and of those `clear` cells
//!    outside it, at most the share `max_clear` each holds the class. A bright surface lights
//!    every sector of every radius, and it lights both sides too; a ring is thin.
//! 3. **The ring.** The radius with the most lit sectors among those clear beside holds when at
//!    least `min_sectors` of its sectors are lit: an effect, a weapon or a teammate's body may
//!    cross a part of the ring.
//!
//! A hit names the profile's `event` with the profile's `rank` (`crate::fusion`). The ring
//! fires through the same fusion as the banner, so a ring that stays is one event and a ring
//! drawn anew after a gap, or after the banner's life, is the next one.
//!
//! Cost: the cells to look at and their radii are listed once in [`RingRule::new`]; a scan
//! visits the cells of the class among them and allocates nothing.

#[cfg(test)]
mod tests;

use bsp_model::detect::ClassMasks;

use crate::profile::RingSpec;

/// The most radii a profile may try (the loader's bound).
pub const MAX_RADII: usize = 16;

/// What the rule read on one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RingReading {
    /// The radius of the best ring, in cells, and its lit sectors.
    pub radius: u16,
    pub sectors: u8,
    /// The shares of the cells inside and outside that ring that hold the class.
    pub inside: f32,
    pub outside: f32,
    /// Whether this is the ring.
    pub holds: bool,
}

impl RingReading {
    /// The share of the sectors lit, the hit's score.
    pub fn score(&self, sectors: u8) -> f32 {
        f32::from(self.sectors) / f32::from(sectors.max(1))
    }
}

/// A cell the rule looks at.
#[derive(Clone, Copy, Debug)]
struct Probe {
    x: u16,
    y: u16,
    /// Its angle's sector, below 64.
    sector: u8,
    /// Per radius tried (bit `i` for the `i`-th): on the ring, inside it, outside it.
    on: u16,
    inside: u16,
    outside: u16,
}

/// The rule with the cells it looks at; one per detector.
#[derive(Clone, Debug)]
pub struct RingRule {
    spec: RingSpec,
    probes: Vec<Probe>,
    /// Per radius tried: the cells inside and outside it that the clear check counts.
    inside_cells: [u32; MAX_RADII],
    outside_cells: [u32; MAX_RADII],
}

impl RingRule {
    pub fn new(spec: &RingSpec) -> Self {
        let side = f32::from(spec.region.grid_w);
        let centre = side / 2.0;
        let radii = spec.radii();
        let width = f32::from(spec.width);
        let [near, far] = spec.clear.map(f32::from);
        let mut probes = Vec::new();
        let (mut inside_cells, mut outside_cells) = ([0; MAX_RADII], [0; MAX_RADII]);
        for (y, x) in
            (0..spec.region.grid_h).flat_map(|y| (0..spec.region.grid_w).map(move |x| (y, x)))
        {
            let (dx, dy) = (f32::from(x) + 0.5 - centre, f32::from(y) + 0.5 - centre);
            let distance = dx.hypot(dy);
            let mut probe = Probe { x, y, sector: 0, on: 0, inside: 0, outside: 0 };
            for (i, radius) in radii.clone().enumerate() {
                let radius = f32::from(radius);
                let bit = 1_u16 << i;
                if (distance - radius).abs() <= width {
                    probe.on |= bit;
                }
                if (near..=far).contains(&(radius - distance)) {
                    probe.inside |= bit;
                    inside_cells[i] += 1;
                }
                if (near..=far).contains(&(distance - radius)) {
                    probe.outside |= bit;
                    outside_cells[i] += 1;
                }
            }
            if probe.on | probe.inside | probe.outside == 0 {
                continue;
            }
            let turn = (dy.atan2(dx) + std::f32::consts::PI) / std::f32::consts::TAU;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a turn in 0..=1 times at most 64 sectors"
            )]
            let sector = ((turn * f32::from(spec.sectors)) as u8).min(spec.sectors - 1);
            probe.sector = sector;
            probes.push(probe);
        }
        Self { spec: *spec, probes, inside_cells, outside_cells }
    }

    pub const fn spec(&self) -> &RingSpec {
        &self.spec
    }

    /// One tick on the masks of the ring's region; masks of another grid read nothing.
    pub fn scan(&self, masks: &ClassMasks) -> RingReading {
        let region = self.spec.region;
        let class = self.spec.class;
        if (masks.grid_w(), masks.grid_h()) != (region.grid_w, region.grid_h)
            || class >= masks.classes()
        {
            return RingReading::default();
        }
        let mut lit = [0_u64; MAX_RADII];
        let (mut inside, mut outside) = ([0_u32; MAX_RADII], [0_u32; MAX_RADII]);
        for probe in self.probes.iter().filter(|p| masks.get(class, p.x, p.y)) {
            for i in 0..self.spec.radii().len() {
                let bit = 1_u16 << i;
                if probe.on & bit != 0 {
                    lit[i] |= 1_u64 << probe.sector;
                }
                inside[i] += u32::from(probe.inside & bit != 0);
                outside[i] += u32::from(probe.outside & bit != 0);
            }
        }
        let share = |count: u32, of: u32| {
            #[expect(clippy::cast_precision_loss, reason = "cell counts of a small grid")]
            let share = count as f32 / of.max(1) as f32;
            share
        };
        let mut best = RingReading::default();
        for (i, radius) in self.spec.radii().enumerate() {
            let reading = RingReading {
                radius,
                sectors: u8::try_from(lit[i].count_ones()).unwrap_or(u8::MAX),
                inside: share(inside[i], self.inside_cells[i]),
                outside: share(outside[i], self.outside_cells[i]),
                holds: false,
            };
            let clear =
                reading.inside <= self.spec.max_clear && reading.outside <= self.spec.max_clear;
            if clear && reading.sectors > best.sectors {
                best = reading;
            }
        }
        best.holds = best.sectors >= self.spec.min_sectors;
        best
    }
}
