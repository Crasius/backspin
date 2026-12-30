//! The kill marker rule (rule `detect`, DT-05): the mark a game
//! draws around the crosshair the moment the player's hit eliminates, read as the time of the
//! kill whose banner comes later.
//!
//! THE FINALS shows its event banners one after another, so the `ELIMINATED` banner of a kill waits
//! for the banners before it: a kill at 58.3 s got its banner at 63.2 s, behind `CASHOUT COMPLETE`
//! and `TEAM WIPE`. The banner says that the player made a kill, never when. The marker does: four
//! crimson strokes on the diagonals around the crosshair, drawn on the frame of the kill, moving
//! outwards and gone after 21 frames at 120 fps (0.175 s). It shows for the player's own
//! eliminations only and needs no name read.
//!
//! The marker alone fires nothing. It is on screen for one or two ticks at 10 Hz, too short
//! for hysteresis (DT-05), and a single tick decides nothing by itself; the banner stays the
//! evidence that there was a kill, and the marker gives that kill its time ([`Cues`]).
//!
//! Per tick, on the `ClassMasks` of the marker's region, a square of square cells centred on
//! the crosshair (every threshold from the profile's [`MarkerSpec`]):
//! 1. **Arms.** The cells within `stroke` cells of a diagonal belong to the arm of their
//!    quadrant, at the radius of their ring around the centre (the larger of the two
//!    distances along the axes). Per arm, the radii with a cell of the marker's class.
//! 2. **One stroke on all four.** The longest run of radii lit on every arm, an arm's radii
//!    widened by one either way (the strokes' ends fall a cell apart between the arms). Its
//!    length must lie within `length`: the game draws strokes of one length at one radius, and
//!    a surface of the class that fills the region lights every radius.
//! 3. **Clear beside.** Of the cells `beside` cells away from the diagonals, counted per arm
//!    and radius over the run's radii, at most the share `max_beside` holds the class. Sparks
//!    and effects of the kill cross the strokes; a filled shape lights both sides.
//!
//! The moving strokes need no tracking: any view of them passes.
//!
//! Cost: the cells to look at are listed once in [`MarkerRule::new`]; a scan tests them and
//! allocates nothing.

use bsp_model::detect::ClassMasks;
use bsp_model::time::{TimeSpan, Timestamp};

use crate::profile::MarkerSpec;

/// What the rule read on one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MarkerReading {
    /// The first radius of the longest run lit on all four arms, and the run's length.
    pub start: u8,
    pub length: u8,
    /// The share of the cells beside the run that hold the class.
    pub beside: f32,
    /// Whether this is the marker.
    pub holds: bool,
}

/// A cell the rule looks at.
#[derive(Clone, Copy, Debug)]
struct Probe {
    x: u16,
    y: u16,
    /// The quadrant, 0 to 3.
    arm: u8,
    /// The ring around the centre, below 64.
    radius: u8,
    /// Beside a stroke instead of on it.
    beside: bool,
}

/// The rule with the cells it looks at; one per detector.
#[derive(Clone, Debug)]
pub struct MarkerRule {
    spec: MarkerSpec,
    probes: Vec<Probe>,
}

impl MarkerRule {
    pub fn new(spec: &MarkerSpec) -> Self {
        let side = i32::from(spec.region.grid_w);
        let (stroke, beside) = (i32::from(spec.stroke), spec.beside.map(i32::from));
        let mut probes = Vec::new();
        for (y, x) in
            (0..spec.region.grid_h).flat_map(|y| (0..spec.region.grid_w).map(move |x| (y, x)))
        {
            // Twice the distances from the centre, which lies between cells on an even grid.
            let (u, v) = (2 * i32::from(x) + 1 - side, 2 * i32::from(y) + 1 - side);
            let off = (u - v).abs().min((u + v).abs()) / 2;
            let on = off <= stroke;
            if u == 0 || v == 0 || !(on || (beside[0]..=beside[1]).contains(&off)) {
                continue;
            }
            let arm = u8::from(u > 0) + 2 * u8::from(v > 0);
            // The loader holds the grid to `MAX_MARKER_GRID`, so a radius stays below 64.
            let radius = u8::try_from(u.abs().max(v.abs()) / 2).unwrap_or(u8::MAX);
            probes.push(Probe { x, y, arm, radius, beside: !on });
        }
        Self { spec: *spec, probes }
    }

    /// One tick on the masks of the marker's region; masks of another grid read nothing.
    pub fn scan(&self, masks: &ClassMasks) -> MarkerReading {
        let region = self.spec.region;
        let class = self.spec.class;
        if (masks.grid_w(), masks.grid_h()) != (region.grid_w, region.grid_h)
            || class >= masks.classes()
        {
            return MarkerReading::default();
        }
        let (mut on, mut beside) = ([0_u64; 4], [0_u64; 4]);
        for probe in self.probes.iter().filter(|p| masks.get(class, p.x, p.y)) {
            let side = if probe.beside { &mut beside } else { &mut on };
            if let Some(radii) = side.get_mut(usize::from(probe.arm)) {
                *radii |= 1_u64.checked_shl(probe.radius.into()).unwrap_or(0);
            }
        }
        let common = on.iter().fold(u64::MAX, |all, &arm| all & (arm | arm << 1 | arm >> 1));
        let (start, length) = longest_run(common);
        if length == 0 {
            return MarkerReading::default();
        }
        let ring = (u64::MAX >> (64 - length)) << start;
        let lit: u32 = beside.iter().map(|arm| (arm & ring).count_ones()).sum();
        #[expect(clippy::cast_precision_loss, reason = "at most 256 cells")]
        let share = lit as f32 / (4 * length) as f32;
        let [shortest, longest] = self.spec.length.map(u32::from);
        MarkerReading {
            start: u8::try_from(start).unwrap_or(u8::MAX),
            length: u8::try_from(length).unwrap_or(u8::MAX),
            beside: share,
            holds: (shortest..=longest).contains(&length) && share <= self.spec.max_beside,
        }
    }
}

/// The first bit and the length of the longest run of set bits; the lowest such run.
fn longest_run(bits: u64) -> (u32, u32) {
    let (mut ends, mut length) = (bits, 0);
    // After `n` rounds a bit is set where a run of `n + 1` bits ends.
    while ends & (ends << 1) != 0 {
        ends &= ends << 1;
        length += 1;
    }
    if ends == 0 {
        return (0, 0);
    }
    (ends.trailing_zeros() - length, length + 1)
}

/// The markers seen and not yet given to a banner.
const CUES: usize = 8;

/// The times of the markers seen, for the banners that follow them.
///
/// A banner's event takes the latest marker that is not after the banner's first view and at
/// most `lookback` before it, and that marker is then spent. The latest, not the oldest: when
/// two kills wait in the banner queue, each banner still gets one of the two kills' times, and
/// a marker whose banner was never read (or a stroke-like shape that was no marker) is only
/// taken when no later one is there, instead of moving every kill after it to the kill before.
/// A banner without a marker keeps its own time.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cues {
    /// Oldest first.
    times: [Timestamp; CUES],
    len: usize,
    /// The last tick the marker was seen on, and the first ring of its strokes there.
    last: Option<(Timestamp, u8)>,
}

impl Cues {
    /// The marker was seen at `time` with its strokes beginning at the ring `start`. Seen again
    /// within `debounce` with its strokes further out it is the same marker: its strokes show for
    /// two ticks and only move outwards, 10 to 25 rings from one tick to the next on all
    /// 277 markers of the test clips that two ticks saw. Strokes that begin at or inside the last
    /// view's are the next kill's marker, drawn anew close to the crosshair, however soon: two
    /// kills 0.31 and 0.32 s apart in two clips were one marker by time alone, and each second kill
    /// kept its banner's time, 2.1 s late.
    pub fn note(&mut self, time: Timestamp, start: u8, debounce: TimeSpan) {
        let again =
            self.last.is_some_and(|(last, out)| time.since(last) <= debounce && start > out);
        self.last = Some((time, start));
        if again {
            return;
        }
        if self.len == CUES {
            self.times.copy_within(1.., 0);
            self.len -= 1;
        }
        if let Some(slot) = self.times.get_mut(self.len) {
            *slot = time;
            self.len += 1;
        }
    }

    /// Whether the last marker lies further than `lookback` before `now`: it is no banner's any
    /// more.
    pub(crate) fn are_past(&self, now: Timestamp, lookback: TimeSpan) -> bool {
        self.last.is_none_or(|(last, _)| now.since(last) > lookback)
    }

    /// The marker of the banner first seen at `banner` (type doc), spent with this call.
    pub fn claim(&mut self, banner: Timestamp, lookback: TimeSpan) -> Option<Timestamp> {
        let seen = self.times.get(..self.len)?;
        let at = seen.iter().rposition(|&cue| cue <= banner)?;
        let cue = *seen.get(at)?;
        if banner.since(cue) > lookback {
            return None;
        }
        self.times.copy_within(at + 1..self.len, at);
        self.len -= 1;
        Some(cue)
    }
}

#[cfg(test)]
mod tests;
