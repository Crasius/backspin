//! Which point is read for which other one. Each is what a point is about: a giver that makes a
//! layer of a clip may read the layers of the clip that lies in it.

use std::collections::BTreeSet;

use backspin_contract::point::CHAIN;

use super::{Points, Reading};

/// A point by its name, and what it is about.
type Spot<'a> = (&'a str, &'a [u8]);

impl<R> Reading<R> {
    fn spot(&self) -> Spot<'_> {
        (&self.point.name, &self.about.0)
    }

    /// What it is read for.
    fn is_for(&self) -> impl Iterator<Item = Spot<'_>> {
        let within = self.readers.iter().filter_map(|own| own.within.as_ref());
        within.map(|own| (&*own.point, &*own.about.0))
    }
}

impl<R> Points<R> {
    /// Why `point` cannot be read for `within`, if it cannot.
    pub(super) fn closes(&self, point: Spot<'_>, within: Spot<'_>) -> Option<String> {
        let below = self.levels(point, |own, level| {
            let is_read = own.is_for().any(|own| level.contains(&own));
            is_read.then(|| own.spot()).into_iter().collect()
        });
        let is_a_circle = below.iter().any(|level| level.contains(&within));
        let above = self.levels(within, |own, level| {
            if level.contains(&own.spot()) { own.is_for().collect() } else { Vec::new() }
        });
        if is_a_circle {
            return Some(format!(
                "`{}` is read to give to `{}`, which is read to give to `{}` about the same: it \
                 would go round for ever",
                point.0, within.0, point.0
            ));
        }
        (below.len() + above.len() > CHAIN).then(|| {
            format!(
                "`{}` is read to give to `{}`: more than {CHAIN} points would be read one for the \
                 other",
                point.0, within.0
            )
        })
    }

    /// Everything that `next` leads to from `first` on, by how many steps it takes at most; no
    /// further than a chain may go.
    fn levels<'a>(
        &'a self,
        first: Spot<'a>,
        next: impl Fn(&'a Reading<R>, &BTreeSet<Spot<'a>>) -> Vec<Spot<'a>>,
    ) -> Vec<BTreeSet<Spot<'a>>> {
        let mut all = vec![BTreeSet::from([first])];
        while let Some(last) = all.last().filter(|_| all.len() <= CHAIN) {
            let level: BTreeSet<_> = self.readings.iter().flat_map(|own| next(own, last)).collect();
            if level.is_empty() {
                break;
            }
            all.push(level);
        }
        all
    }
}
