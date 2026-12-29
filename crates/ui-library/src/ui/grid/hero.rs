//! Each day's hero, the best clip drawn 2x2 first (`crate::logic::best`). A day in view keeps its
//! hero against a star or a rename on a clip it already held, so the big tile never swaps under the
//! pointer; a clip that joined the day since and ranks best takes it at once. A day out of view
//! takes the best of its clips each frame.

use std::collections::HashMap;
use std::ops::Range;

use bsp_model::ids::ClipId;

use super::super::Page;
use crate::logic::Model;
use crate::logic::best;
use crate::logic::derived::Derived;
use crate::logic::groups::Over;

/// A day's hero and the creation time of the newest clip the day held when it was picked or
/// last kept: a clip created after it joined the day since.
#[derive(Clone, Copy)]
pub(super) struct Hero {
    pub(super) clip: ClipId,
    newest_ms: i64,
}

/// Picks each day's hero (module doc). No hero when the switch is off.
pub(super) fn pick(page: &mut Page<'_>, is_on: bool) {
    let grid = &mut page.state.grid;
    if !is_on {
        grid.heroes.clear();
        return;
    }
    let shown = page.model.shown();
    let mut picked = HashMap::new();
    // A day with groups has none: the groups' lines and one big tile do not stand on one grid.
    let days = page.derived.sections().iter().filter(|section| section.over == Over::Day);
    for section in days {
        let places = page.derived.order().get(section.range.clone()).unwrap_or_default();
        let entries = || places.iter().filter_map(|&index| shown.get(index));
        let newest = entries().map(|entry| entry.sidecar.created.as_unix_millis()).max();
        let Some(newest) = newest else { continue };
        let best = || {
            let place = best::best(entries().map(|entry| &entry.sidecar))?;
            entries().nth(place)
        };
        let kept = grid.heroes.get(&section.day).filter(|hero| {
            grid.in_view.contains(&section.day) && entries().any(|entry| entry.id == hero.clip)
        });
        let clip = match kept {
            // Only an arrival that ranks best takes the big tile from a day in view.
            Some(hero) if newest > hero.newest_ms => best()
                .filter(|entry| entry.sidecar.created.as_unix_millis() > hero.newest_ms)
                .map_or(hero.clip, |entry| entry.id),
            Some(hero) => hero.clip,
            None => match best() {
                Some(entry) => entry.id,
                None => continue,
            },
        };
        picked.insert(section.day, Hero { clip, newest_ms: newest });
    }
    grid.heroes = picked;
}

/// The place inside its day of the hero `clip`.
pub(super) fn place(
    model: &Model,
    derived: &Derived,
    range: Range<usize>,
    clip: ClipId,
) -> Option<usize> {
    let shown = model.shown();
    derived
        .order()
        .get(range)?
        .iter()
        .position(|&index| shown.get(index).is_some_and(|entry| entry.id == clip))
}
