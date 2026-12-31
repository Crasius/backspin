//! The facets the sources of a run's game state, kept on the control thread for the clips
//! saved from it (`bsp_model::clip::facets`; `docs/games.md` lists what each game states).
//!
//! - **Stretches.** A source states its facts for a stretch of time. A push or a poll tracker
//!   states them while it follows a match: from the report that first names them
//!   ([`FacetLog::follow`]) until the report that changes them, or until the run's game goes
//!   ([`FacetLog::end`]). A stats file states them for the run it reports, once the run is over
//!   ([`FacetLog::held`]).
//! - **A clip's facets** ([`FacetLog::within`]) are those of the latest stretch of its game that
//!   overlaps its window: the facts that held last in what the clip shows. Not the facts at the
//!   moment of the save: an auto clip is cut seconds after its last event and a hotkey is often
//!   pressed on the scoreboard or back in the menu, where the tracker follows no match any more,
//!   while the clip still shows the match. A clip that shows the end of one match and the start
//!   of the next is filed under the next one, as its end is.
//! - **A recording's facets** are the same rule over its whole length: the ones that hold when it
//!   starts, replaced by every stretch that begins or is reported while it runs
//!   (`RecordingRun::set_facets`).
//! - **Bounded.** The last [`RECENT_STRETCHES`] stretches (our own bound: KovaaK's runs of about
//!   a minute fill it in half an hour, longer than the longest replay buffer of 20 min); a full
//!   log drops its oldest.
//! - **No work per frame.** The log changes when a source's facts change, on the control thread;
//!   a report that states what its game's open stretch holds compares and allocates nothing
//!   (test `a_report_that_states_the_same_allocates_nothing`). No pipeline thread sees it.

use std::collections::VecDeque;

use bsp_model::clip::facets::{self, Facet, FacetKind};
use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

/// The stretches kept (module doc, Bounded).
pub(crate) const RECENT_STRETCHES: usize = 32;

/// The facts a source stated for a while (module doc, Stretches).
#[derive(Debug)]
struct Stretch {
    game: GameId,
    from: Timestamp,
    /// `None` while its source still states it.
    to: Option<Timestamp>,
    /// At most one of each kind, in the kinds' order; never empty.
    facets: Vec<Facet>,
}

impl Stretch {
    fn value(&self, kind: FacetKind) -> Option<&str> {
        self.facets.iter().find(|facet| facet.kind == kind).map(|facet| facet.value.as_str())
    }

    fn is_open_for(&self, game: &GameId) -> bool {
        self.to.is_none() && self.game == *game
    }
}

/// The recent stretches of every game (module doc).
#[derive(Debug)]
pub(crate) struct FacetLog {
    stretches: VecDeque<Stretch>,
}

impl Default for FacetLog {
    fn default() -> Self {
        Self { stretches: VecDeque::with_capacity(RECENT_STRETCHES) }
    }
}

impl FacetLog {
    /// Takes what a tracker of `game` states at `at`: `stated` gives its fact of each kind. When
    /// that is what the game's open stretch holds, nothing changes. Otherwise that stretch ends
    /// at `at`, and a new one begins when the tracker states anything; its facets are returned.
    pub(crate) fn follow<'a>(
        &mut self,
        game: &GameId,
        at: Timestamp,
        stated: impl Fn(FacetKind) -> Option<&'a str>,
    ) -> Option<&[Facet]> {
        let open = self.stretches.iter().rev().find(|stretch| stretch.is_open_for(game));
        let held = |kind| open.and_then(|stretch| stretch.value(kind));
        if FacetKind::ALL.into_iter().all(|kind| stated(kind) == held(kind)) {
            return None;
        }
        // A value the one spelling changes (`Facet::new`) never equals what is held as it came.
        let now: Vec<Facet> =
            FacetKind::ALL.into_iter().filter_map(|kind| Facet::new(kind, stated(kind)?)).collect();
        if open.map_or(&[][..], |stretch| stretch.facets.as_slice()) == now.as_slice() {
            return None;
        }
        self.end(game, at);
        if now.is_empty() {
            return None;
        }
        self.push(Stretch { game: game.clone(), from: at, to: None, facets: now });
        self.stretches.back().map(|stretch| stretch.facets.as_slice())
    }

    /// What the sources of `game` state now.
    pub(crate) fn open(&self, game: &GameId) -> &[Facet] {
        let open = self.stretches.iter().rev().find(|stretch| stretch.is_open_for(game));
        open.map_or(&[], |stretch| stretch.facets.as_slice())
    }

    /// The sources of `game` state nothing from `at` on: its open stretch ends there.
    pub(crate) fn end(&mut self, game: &GameId, at: Timestamp) {
        for stretch in self.stretches.iter_mut().filter(|stretch| stretch.is_open_for(game)) {
            stretch.to = Some(at.max(stretch.from));
        }
    }

    /// Takes a stretch that is over: `facets` held for `game` from `from` to `to` (a finished
    /// run). The facets it keeps are returned; none when `facets` holds none.
    pub(crate) fn held(
        &mut self,
        game: &GameId,
        (from, to): (Timestamp, Timestamp),
        facets: Vec<Facet>,
    ) -> Option<&[Facet]> {
        let facets = facets::cleaned(facets);
        if facets.is_empty() {
            return None;
        }
        self.push(Stretch { game: game.clone(), from: from.min(to), to: Some(to), facets });
        self.stretches.back().map(|stretch| stretch.facets.as_slice())
    }

    /// The facets of a clip of `game` that shows `start` to `end` (module doc, A clip's facets);
    /// none when no stretch of the game overlaps it.
    pub(crate) fn within(&self, game: &GameId, start: Timestamp, end: Timestamp) -> Vec<Facet> {
        let shown = self.stretches.iter().filter(|stretch| {
            stretch.game == *game && stretch.from <= end && stretch.to.is_none_or(|to| to >= start)
        });
        shown.max_by_key(|stretch| stretch.from).map_or_else(Vec::new, |s| s.facets.clone())
    }

    fn push(&mut self, stretch: Stretch) {
        if self.stretches.len() == RECENT_STRETCHES {
            self.stretches.pop_front();
        }
        self.stretches.push_back(stretch);
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::TimeSpan;

    use super::*;

    fn t(secs: i64) -> Timestamp {
        Timestamp::default() + TimeSpan::from_secs(secs)
    }

    fn cs2() -> GameId {
        GameId::new("cs2")
    }

    fn facet(kind: FacetKind, value: &str) -> Facet {
        Facet { kind, value: value.to_owned() }
    }

    /// A tracker in a match of `mode` on `map`, or in the menu.
    fn in_match<'a>(of: Option<(&'a str, &'a str)>) -> impl Fn(FacetKind) -> Option<&'a str> {
        move |kind| match kind {
            FacetKind::Mode => of.map(|(mode, _)| mode),
            FacetKind::Map => of.map(|(_, map)| map),
            FacetKind::Scenario => None,
        }
    }

    fn values(facets: &[Facet]) -> Vec<&str> {
        facets.iter().map(|facet| facet.value.as_str()).collect()
    }

    /// One session: the menu, a match, the scoreboard's menu, the next match. Each clip takes the
    /// facts that held last in what it shows, also when it is saved after they stopped holding.
    #[test]
    fn a_clip_carries_the_facts_that_held_last_in_its_window() {
        let mut log = FacetLog::default();
        let game = cs2();
        assert!(log.follow(&game, t(0), in_match(None)).is_none(), "the menu states nothing");
        let wingman = log.follow(&game, t(10), in_match(Some(("Wingman", "de_vertigo"))));
        assert_eq!(wingman.map(values), Some(vec!["Wingman", "de_vertigo"]));
        assert!(log.follow(&game, t(11), in_match(Some(("Wingman", "de_vertigo")))).is_none());
        assert!(log.follow(&game, t(100), in_match(None)).is_none(), "back in the menu");
        let casual = log.follow(&game, t(130), in_match(Some(("Casual", "de_dust2"))));
        assert_eq!(casual.map(values), Some(vec!["Casual", "de_dust2"]));

        let within = |start, end| log.within(&game, t(start), t(end));
        assert_eq!(within(0, 9), [], "before the first match");
        assert_eq!(values(&within(40, 70)), ["Wingman", "de_vertigo"], "inside the match");
        assert_eq!(values(&within(90, 120)), ["Wingman", "de_vertigo"], "saved from the menu");
        assert_eq!(within(101, 129), [], "the menu alone");
        assert_eq!(values(&within(95, 135)), ["Casual", "de_dust2"], "both: the later one");
        assert_eq!(values(&within(200, 260)), ["Casual", "de_dust2"], "the open stretch");
        assert_eq!(log.within(&GameId::new("dota-2"), t(40), t(70)), [], "another game's clip");
    }

    /// A map change without a menu between ends the stretch before; the game's end closes the
    /// open one, so a later session of the game starts with none.
    #[test]
    fn a_change_ends_the_stretch_before_and_the_games_end_closes_the_open_one() {
        let mut log = FacetLog::default();
        let game = cs2();
        log.follow(&game, t(10), in_match(Some(("Deathmatch", "de_mirage"))));
        log.follow(&game, t(50), in_match(Some(("Deathmatch", "de_nuke"))));
        assert_eq!(values(&log.within(&game, t(20), t(49))), ["Deathmatch", "de_mirage"]);
        assert_eq!(values(&log.within(&game, t(20), t(50))), ["Deathmatch", "de_nuke"]);
        log.end(&game, t(80));
        assert_eq!(log.within(&game, t(81), t(120)), [], "the game went at 80 s");
        // The tracker still follows the match it last heard of; its next report opens it again.
        let again = log.follow(&game, t(300), in_match(Some(("Deathmatch", "de_nuke"))));
        assert_eq!(again.map(values), Some(vec!["Deathmatch", "de_nuke"]));
        assert_eq!(log.within(&game, t(81), t(299)), [], "nothing was stated in between");
    }

    /// A finished run states its facts for its own length only, and the latest run a clip shows
    /// names it.
    #[test]
    fn a_finished_run_holds_for_its_length_and_the_latest_one_shown_wins() {
        let mut log = FacetLog::default();
        let game = GameId::new("kovaaks");
        let run = |name: &str| vec![facet(FacetKind::Scenario, name)];
        let kept = log.held(&game, (t(100), t(160)), run(" Popcorn "));
        assert_eq!(kept.map(values), Some(vec!["Popcorn"]), "in its one spelling");
        assert!(log.held(&game, (t(170), t(230)), run("FlyTS")).is_some());
        assert!(log.held(&game, (t(240), t(300)), Vec::new()).is_none(), "a run without facts");
        assert_eq!(values(&log.within(&game, t(95), t(166))), ["Popcorn"], "its highscore clip");
        assert_eq!(values(&log.within(&game, t(150), t(180))), ["FlyTS"], "both: the later run");
        assert_eq!(values(&log.within(&game, t(225), t(255))), ["FlyTS"], "the results screen");
        assert_eq!(log.within(&game, t(231), t(290)), [], "after the run nothing is known");
        assert_eq!(log.within(&game, t(0), t(99)), []);
    }

    #[test]
    fn a_full_log_drops_its_oldest_stretch() {
        let mut log = FacetLog::default();
        let game = GameId::new("kovaaks");
        let runs = i64::try_from(RECENT_STRETCHES).unwrap() + 1;
        for n in 0..runs {
            let scenario = vec![facet(FacetKind::Scenario, &format!("Run {n}"))];
            log.held(&game, (t(n * 100), t(n * 100 + 60)), scenario);
        }
        assert_eq!(log.within(&game, t(0), t(60)), [], "the first run is gone");
        assert_eq!(values(&log.within(&game, t(100), t(160))), ["Run 1"]);
        assert_eq!(log.stretches.len(), RECENT_STRETCHES);
    }

    /// RS-ENG-02 for the one step that runs with every report of a source: the comparison.
    #[test]
    fn a_report_that_states_the_same_allocates_nothing() {
        let mut log = FacetLog::default();
        let game = cs2();
        log.follow(&game, t(1), in_match(Some(("Wingman", "de_vertigo"))));
        let (changes, allocations) = bsp_testkit::count_allocations(|| {
            let same = in_match(Some(("Wingman", "de_vertigo")));
            (0..10_000).filter(|n| log.follow(&game, t(2 + n), &same).is_some()).count()
        });
        assert_eq!((changes, allocations), (0, 0));
        // A value the one spelling cuts is compared in that spelling: still the same stretch.
        let mut log = FacetLog::default();
        let padded = in_match(Some((" Wingman ", "de_vertigo")));
        assert!(log.follow(&game, t(1), &padded).is_some());
        assert!(log.follow(&game, t(2), &padded).is_none());
        assert_eq!(log.stretches.len(), 1);
    }
}
