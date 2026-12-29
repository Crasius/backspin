//! The kills of a clip: which of its moments is which kill, and what they are called.

use backspin::prelude::*;

use crate::known::{InMatch, Kill, Part};
use crate::{MatchGame, Matches, Thing};

/// How far a moment and its kill may lie apart: a game tells them once a second, and both come
/// from the same reading.
const NEAR: i64 = 1_500;
/// The same where the clip was trimmed and its place is found by the pattern of its kills.
const NEAR_BY_PATTERN: i64 = 250;

/// The kills behind the clip's moments: each moment with the place of its kill in `kills`.
pub fn told<'a>(clip: &'a Clip, kills: &[Kill]) -> Vec<(&'a Moment, usize)> {
    let moments: Vec<(&Moment, Part)> = clip
        .moments
        .iter()
        .filter_map(|moment| {
            let mut parts = [Part::Kill, Part::Death, Part::Assist].into_iter();
            Some((moment, parts.find(|part| part.moment() == moment.kind)?))
        })
        .collect();
    let place = |kill: &Kill| (kill.at - clip.created).millis();
    let met = |moved: i64, near: i64| {
        let mut left: Vec<usize> = (0..kills.len()).collect();
        let mut pairs = Vec::new();
        for (moment, part) in &moments {
            let apart = |at: &usize| {
                let kill = kills.get(*at).filter(|kill| kill.part == *part)?;
                let apart = (moment.at.millis() - moved - place(kill)).abs();
                (apart <= near).then_some(apart)
            };
            let nearest = left.iter().filter_map(|at| Some((apart(at)?, *at))).min();
            if let Some((_, at)) = nearest {
                left.retain(|own| *own != at);
                pairs.push((*moment, at));
            }
        }
        pairs
    };
    let usual = met(0, NEAR);
    if usual.len() == moments.len() {
        return usual;
    }
    // A clip whose start was cut off does not say by how much; its kills do, two of them at least.
    let moves = moments.iter().flat_map(|(moment, part)| {
        let same = kills.iter().filter(|kill| kill.part == *part);
        same.map(|kill| moment.at.millis() - place(kill))
    });
    let best = moves.map(|moved| met(moved, NEAR_BY_PATTERN)).max_by_key(Vec::len);
    match best {
        Some(best) if best.len() > usual.len().max(1) => best,
        _ => usual,
    }
}

/// The kills of the run that the kill at `at` goes on, up to it.
fn run_of(kills: &[Kill], at: usize) -> Vec<&Kill> {
    let Some(last) = kills.get(at) else { return Vec::new() };
    let before = kills.get(..at).unwrap_or_default().iter().rev();
    let own = before.filter(|kill| kill.part == Part::Kill);
    let mut run: Vec<&Kill> = own.take(usize::from(last.nth).saturating_sub(1)).collect();
    run.reverse();
    run.push(last);
    run
}

impl<G: MatchGame> Matches<G> {
    /// What a clip is called by its kills: `Triple kill`, `Killed Zed`, `4 kills`.
    pub(crate) fn title(&self, clip: &Clip, kills: &[Kill]) -> Option<String> {
        let shown = told(clip, kills).into_iter().filter_map(|(_, at)| kills.get(at));
        let own: Vec<&Kill> = shown.filter(|kill| kill.part == Part::Kill).collect();
        let best = own.iter().filter(|kill| !kill.run.is_empty()).max_by_key(|kill| kill.nth);
        match (best, own.as_slice()) {
            (Some(best), _) => Some(self.said(&best.run).to_owned()),
            (None, []) => None,
            (None, [one]) => Some(t!("kill.one", victim = &one.victim.name)),
            (None, [one, other]) => {
                Some(t!("kill.two", first = &one.victim.name, second = &other.victim.name))
            }
            (None, many) => Some(t!("kill.many", count = many.len())),
        }
    }

    /// Names for the kills on the player's timeline, and who fell while the pointer rests on one.
    pub(crate) fn marks(&self, clip: &Clip) -> Vec<Mark> {
        let Some(InMatch { kills, .. }) = self.of_clip(clip) else { return Vec::new() };
        let marks = told(clip, &kills).into_iter().filter_map(|(moment, at)| {
            let kill = kills.get(at)?;
            let killer = kill.killer.as_ref().map(|killer| killer.name.as_str());
            let label = match (kill.part, killer) {
                (Part::Kill, _) if !kill.run.is_empty() => self.said(&kill.run).to_owned(),
                (Part::Kill, _) => t!("kill.one", victim = &kill.victim.name),
                (Part::Death, Some(killer)) => t!("kill.by", killer),
                (Part::Death, None) => t!("kill.died").to_owned(),
                (Part::Assist, _) => t!("kill.helped", victim = &kill.victim.name),
            };
            let rows: Vec<View> =
                run_of(&kills, at).into_iter().map(|kill| self.kill_row(kill)).collect();
            Some(Mark::on(moment).label(label).detail(column(rows).gap(Space::Tiny)))
        });
        marks.collect()
    }

    fn kill_row(&self, kill: &Kill) -> View {
        let face = |thing: &Thing, side: f32| {
            picture(self.face(thing)).size(side).round().hint(&thing.name)
        };
        let helpers: Vec<View> = kill.helpers.iter().map(|helper| face(helper, 18.0)).collect();
        let killer = kill.killer.as_ref();
        let said = match killer {
            Some(killer) => t!("kill.told", killer = &killer.name, victim = &kill.victim.name),
            None => t!("kill.fell", victim = &kill.victim.name),
        };
        row((
            killer.map(|killer| face(killer, 24.0)),
            icon(if killer.is_some() { Icon::ARROW_RIGHT } else { Icon::SKULL }).muted().size(14.0),
            face(&kill.victim, 24.0),
            label(&kill.victim.name).one_line(),
            spacer(),
            row(helpers).gap(Space::Tiny),
            small(kill.clock.to_string()).muted().number(),
        ))
        .gap(Space::Small)
        .hint(said)
    }
}
