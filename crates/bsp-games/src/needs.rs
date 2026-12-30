//! What the recorder needs of the add-on host, from the packages that are on. The recorder keeps its
//! line to the host by it, and the app tells the recorder to look again when it changed: both ask
//! here, so neither misses what the other goes by.
//!
//! A host is worth its memory only where an add-on has something to do: beside a game whose own
//! add-on has code ([`Needs::is_beside`]), for whoever listens to what happens outside of a window
//! ([`Needs::hears_games`], [`Needs::hears_clips`]), and all the time for what works in the
//! background ([`Needs::is_always`]). An add-on that only shows something runs with the app.

use std::collections::BTreeSet;

use backspin_contract::message::topic;
use backspin_contract::package::Package;
use bsp_model::game::GameId;

/// See the module. The default is no add-on with code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a question of its own")]
pub struct Needs {
    has_code: bool,
    is_always: bool,
    hears_games: bool,
    hears_clips: bool,
    /// The games whose add-on has code.
    games: BTreeSet<GameId>,
}

impl Needs {
    /// What the packages need that are on.
    pub fn of<'a>(on: impl IntoIterator<Item = &'a Package>) -> Self {
        let mut needs = Self::default();
        for own in on.into_iter().filter(|own| own.has_code) {
            let hears = |topic: &str| own.setup.listens.iter().any(|own| own == topic);
            needs.has_code = true;
            needs.is_always |= own.setup.works_in_background;
            needs.hears_games |= hears(topic::GAME_STARTED) || hears(topic::GAME_ENDED);
            needs.hears_clips |= hears(topic::CLIP_SAVED);
            needs.games.extend(own.setup.games.iter().filter_map(|game| crate::id_of(game)));
        }
        needs
    }

    /// Whether no add-on has code: then there is never a host.
    pub const fn is_nothing(&self) -> bool {
        !self.has_code
    }

    /// One works in the background: a host all the time.
    pub const fn is_always(&self) -> bool {
        self.is_always
    }

    /// Whether a host is needed for as long as `game` runs.
    pub fn is_beside(&self, game: &str) -> bool {
        self.hears_games || self.games.iter().any(|own| own.as_str() == game)
    }

    /// One listens to games that begin or end.
    pub const fn hears_games(&self) -> bool {
        self.hears_games
    }

    /// One listens to clips that are saved.
    pub const fn hears_clips(&self) -> bool {
        self.hears_clips
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::Setup;

    use super::*;

    fn package(has_code: bool, setup: Setup) -> Package {
        Package { has_code, setup, ..Package::default() }
    }

    fn game(id: &str) -> Setup {
        Setup { games: vec![format!(r#"{{"id":"{id}"}}"#)], ..Setup::default() }
    }

    fn listener(topic: &str) -> Package {
        package(true, Setup { listens: vec![topic.to_owned()], ..Setup::default() })
    }

    /// Regression: an add-on that only shows something had a host beside every game, and one with a
    /// parser had it beside the games of others.
    #[test]
    fn a_host_is_needed_beside_the_games_whose_add_on_has_code() {
        let (parser, rail) = (package(true, game("cs2")), package(true, Setup::default()));
        let rules = package(false, game("the-finals"));
        let needs = Needs::of([&parser, &rail, &rules]);
        assert!(!needs.is_nothing() && !needs.is_always());
        assert!(needs.is_beside("cs2"));
        assert!(!needs.is_beside("the-finals") && !needs.is_beside("detected-7"));
        assert!(!needs.hears_games() && !needs.hears_clips());

        assert!(Needs::of([&rules]).is_nothing(), "data alone needs none");
        assert!(Needs::of([]).is_nothing());
    }

    #[test]
    fn who_listens_has_a_host_for_what_it_hears() {
        for topic in [topic::GAME_STARTED, topic::GAME_ENDED] {
            let needs = Needs::of([&listener(topic)]);
            assert!(needs.hears_games() && needs.is_beside("the-finals") && !needs.hears_clips());
        }
        let needs = Needs::of([&listener(topic::CLIP_SAVED)]);
        assert!(needs.hears_clips() && !needs.hears_games() && !needs.is_beside("the-finals"));
    }

    /// What is off, or was refused, is not among the packages this is asked with
    /// (`bsp_store::packages::switched_on`).
    #[test]
    fn what_works_in_the_background_has_one_all_the_time() {
        let works = Setup { works_in_background: true, ..Setup::default() };
        assert!(Needs::of([&package(true, works.clone())]).is_always());
        assert!(!Needs::of([&package(false, works)]).is_always(), "without code nothing works");
    }
}
