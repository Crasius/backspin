//! Each day's hero, the best clip drawn 2x2 first (`crate::logic::best`). A day in view keeps its
//! hero against a star or a rename on a clip it already held, so the big tile never swaps under the
//! pointer; a clip that joined the day since and ranks best takes it at once. A day out of view
//! has the best of its clips.
//!
//! The days are ranked once for each new order of the wall ([`Derived::arranged`]), never per
//! frame: what a day in view would have if it were not is remembered until it leaves the view.
//!
//! [`Derived::arranged`]: crate::logic::derived::Derived::arranged

use std::collections::HashMap;

use bsp_model::ids::ClipId;

use super::super::Page;
use crate::logic::best;
use crate::logic::groups::Over;
use crate::logic::words::Day;

/// A day's hero and the creation time of the newest clip the day held when it was picked or
/// last kept: a clip created after it joined the day since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Hero {
    clip: ClipId,
    /// Its place inside its day.
    pub(super) place: usize,
    newest_ms: i64,
}

/// The heroes of the wall's days (module doc).
#[derive(Default)]
pub(super) struct Heroes {
    of: HashMap<Day, Hero>,
    /// The days in view that kept a clip that is not their best, with the best.
    kept: Vec<(Day, Option<Hero>)>,
    /// The order they were picked for.
    arranged: Option<u64>,
    /// Rises when a day gets another one within the same order.
    version: u64,
}

impl Heroes {
    pub(super) fn get(&self, day: Day) -> Option<&Hero> {
        self.of.get(&day)
    }

    pub(super) fn version(&self) -> u64 {
        self.version
    }
}

/// Picks each day's hero (module doc). No hero when the switch is off.
pub(super) fn pick(page: &mut Page<'_>, is_on: bool) {
    let grid = &mut page.state.grid;
    if !is_on {
        grid.heroes = Heroes::default();
        return;
    }
    let arranged = page.derived.arranged();
    if grid.heroes.arranged == Some(arranged) {
        let Heroes { of, kept, version, .. } = &mut grid.heroes;
        let count = kept.len();
        kept.retain(|(day, best)| {
            let is_in_view = grid.in_view.contains(day);
            match best {
                _ if is_in_view => {}
                Some(best) => drop(of.insert(*day, *best)),
                None => drop(of.remove(day)),
            }
            is_in_view
        });
        *version += u64::from(kept.len() != count);
        return;
    }
    let shown = page.model.shown();
    let mut picked = Heroes { arranged: Some(arranged), ..Heroes::default() };
    // A day with groups has none: the groups' lines and one big tile do not stand on one grid.
    let days = page.derived.sections().iter().filter(|section| section.over == Over::Day);
    for section in days {
        let places = page.derived.order().get(section.range.clone()).unwrap_or_default();
        let entries = || places.iter().filter_map(|&index| shown.get(index));
        let created = |clip: &ClipId| {
            let entry = entries().find(|entry| entry.id == *clip);
            entry.map(|entry| entry.sidecar.created.as_unix_millis())
        };
        let newest = entries().map(|entry| entry.sidecar.created.as_unix_millis()).max();
        let Some(newest_ms) = newest else { continue };
        let best = best::best(entries().map(|entry| &entry.sidecar))
            .and_then(|place| Some(Hero { clip: entries().nth(place)?.id, place, newest_ms }));
        let was = grid.heroes.get(section.day).filter(|_| grid.in_view.contains(&section.day));
        let held = was.and_then(|was| {
            let place = entries().position(|entry| entry.id == was.clip)?;
            // Only an arrival that ranks best takes the big tile from a day in view.
            let joined = best.and_then(|best| created(&best.clip));
            let is_taken = joined.is_some_and(|created| created > was.newest_ms);
            (!is_taken).then_some(Hero { clip: was.clip, place, newest_ms })
        });
        if held.is_some() && held != best {
            picked.kept.push((section.day, best));
        }
        picked.of.extend(held.or(best).map(|hero| (section.day, hero)));
    }
    grid.heroes = picked;
}
