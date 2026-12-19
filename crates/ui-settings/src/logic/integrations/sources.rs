//! How a game's auto clips are made, in the page's words: the same fields for every source of every
//! game, from the game's declarations (`bsp_integration::SourceAbout`, `HudElement`) and the
//! settings. The words name no game and no kind; they come from the declarations, the source's kind
//! and the provider of a match report.
//!
//! - **One source** ([`Source`]): its name by its kind ("HUD", "Game log", "Riot match data"),
//!   its state ([`State`]: on, paused, off; a word beside the dot, never the dot alone), one
//!   line "what it delivers, when. Where." and one sentence for its chip's tooltip. Screen
//!   rules list the HUD elements they read, each with its place and what it gives.
//! - **The states.** Auto clips off in the game: every source off. A match report follows the
//!   user's switch; while it runs, the screen rules rest (`bsp-engine`, `detect::runs_for`), so
//!   they read paused. Every other source is on while the game's auto clips are.
//! - **The order** ([`Sources::list`]): the sources that are on first, then the paused, then
//!   the off; within one state the match report, then the HUD, then the rest in the game's
//!   order: the source that makes the clips comes first.
//! - **The banner's words** ([`Sources::lead`], [`Sources::summary`]): where the sources that
//!   are on run ("On this PC", "Partly online") or "Auto clips off", and a sentence naming them
//!   ("HUD and game log, on this PC").
//! - **A target nothing fires** ([`Sources::needs`]): a kind whose every source is off (a kind
//!   only the match report states, while its switch is off) names the source it needs, so its
//!   row says why it never makes a clip.

use bsp_integration::{ElementRole, Game, HudElement, SourceAbout};
use bsp_model::event::{EventDef, Role};
use bsp_model::game::GameSource;

/// The state of one source (module doc, The states).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    On,
    Paused,
    Off,
}

impl State {
    /// Its word: the chip's and the list's.
    pub const fn word(self) -> &'static str {
        match self {
            Self::On => "On",
            Self::Paused => "Paused",
            Self::Off => "Off",
        }
    }
}

/// One HUD element as the list shows it: "Kill feed", "top right", "Kills, deaths".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub name: &'static str,
    pub place: &'static str,
    pub gives: String,
}

/// One source of a game (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub kind: GameSource,
    pub name: String,
    pub state: State,
    /// "Your kills and deaths, live. On this PC."
    pub line: String,
    /// The chip's tooltip: what it reads, delivers, when and where.
    pub tip: String,
    /// The HUD elements of screen rules; empty for any other source.
    pub elements: Vec<Element>,
    fires: &'static [&'static str],
}

/// Every source of a game (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    /// "On this PC", "Partly online", "Auto clips off".
    pub lead: String,
    /// "HUD and game log, on this PC".
    pub summary: String,
    /// The list's head: "How clips are made in VALORANT".
    pub title: String,
    pub list: Vec<Source>,
    on: bool,
}

/// What the words of a game's sources are built from.
pub struct Inputs<'a> {
    pub game: &'a Game,
    /// Its auto clips are on.
    pub on: bool,
    /// The provider of its match report and whether the user's switch of it is on.
    pub report: Option<(&'a str, bool)>,
    /// Its push integration's file is installed.
    pub installed: bool,
}

impl Sources {
    /// The sources of `inputs.game` (module doc).
    pub fn of(inputs: &Inputs<'_>) -> Self {
        let game = inputs.game;
        let report_runs = inputs.report.is_some_and(|(_, on)| on);
        let mut list: Vec<Source> = game
            .about
            .iter()
            .filter(|about| about.source != GameSource::MatchReport || inputs.report.is_some())
            .map(|about| source(inputs, about, report_runs))
            .collect();
        // Stable, so a state's sources keep the game's order after the report and the HUD.
        list.sort_by_key(|source| (source.state, rank(source.kind)));
        let active: Vec<&Source> = list.iter().filter(|s| s.state == State::On).collect();
        let online = active.iter().filter(|s| s.kind == GameSource::MatchReport).count();
        let place = match online {
            0 => "on this PC",
            all if all == active.len() => "online",
            _ => "partly online",
        };
        let (lead, summary) = if inputs.on && !active.is_empty() {
            let names: Vec<String> =
                active.iter().map(|source| in_sentence(source.kind, &source.name)).collect();
            (capital(place), capital(&format!("{}, {place}", joined(&names))))
        } else {
            ("Auto clips off".to_owned(), "Auto clips off".to_owned())
        };
        Self {
            lead,
            summary,
            title: format!("How clips are made in {}", game.name),
            list,
            on: inputs.on,
        }
    }

    /// The name of the source that the game's kind `def` needs while every source that fires
    /// it is off (module doc, A target nothing fires); `None` while one fires it or the
    /// game's auto clips are off.
    pub fn needs(&self, def: &EventDef) -> Option<&str> {
        if !self.on {
            return None;
        }
        let counted = match def.role {
            Role::Streak { of, .. } => of,
            Role::Moment => def.id,
        };
        let firing: Vec<&Source> =
            self.list.iter().filter(|source| source.fires.contains(&counted)).collect();
        if firing.iter().any(|source| source.state != State::Off) {
            return None;
        }
        firing.first().map(|source| source.name.as_str())
    }
}

/// One source's words (module doc, One source).
fn source(inputs: &Inputs<'_>, about: &SourceAbout, report_runs: bool) -> Source {
    let game = inputs.game;
    let provider = inputs.report.map_or("", |(provider, _)| provider);
    let state = match about.source {
        _ if !inputs.on => State::Off,
        GameSource::MatchReport if !report_runs => State::Off,
        GameSource::ScreenRules if report_runs => State::Paused,
        _ => State::On,
    };
    let name = match about.source {
        GameSource::LocalApiPush => "Game events".to_owned(),
        GameSource::LocalApiPoll => "Live game data".to_owned(),
        GameSource::StatsFiles => "Run stats".to_owned(),
        GameSource::LogFile => "Game log".to_owned(),
        GameSource::MatchReport => format!("{provider} match data"),
        GameSource::ScreenRules => "HUD".to_owned(),
    };
    let when = match about.source {
        GameSource::StatsFiles => "after each run",
        GameSource::MatchReport => "after each match",
        _ => "live",
    };
    let place = match about.source {
        GameSource::MatchReport => format!("online from {provider}"),
        _ => "on this PC".to_owned(),
    };
    let elements: Vec<Element> = match about.source {
        GameSource::ScreenRules => game.hud_elements.iter().map(|e| element(game, e)).collect(),
        _ => Vec::new(),
    };
    let reads = match about.source {
        GameSource::LocalApiPush => format!("{} sends its events to Backspin", game.name),
        GameSource::LocalApiPoll => format!("Reads the live data {} offers", game.name),
        GameSource::StatsFiles => format!("Reads the stats {} saves after a run", game.name),
        GameSource::LogFile => format!("Reads the log {} writes", game.name),
        GameSource::MatchReport => format!("Asks {provider} for each finished match"),
        GameSource::ScreenRules => {
            let parts: Vec<String> = game
                .hud_elements
                .iter()
                .map(|element| format!("the {} ({})", lower(element.name), element.place))
                .collect();
            format!("Reads {}", joined(&parts))
        }
    };
    let delivers = about.delivers;
    let after = match (about.source, state) {
        (GameSource::LocalApiPush, _) => match (inputs.installed, inputs.on) {
            (true, _) => " Its file is installed.".to_owned(),
            (false, true) => " Its file installs when the recorder runs.".to_owned(),
            (false, false) => " Not set up: auto clips on install its file.".to_owned(),
        },
        (_, State::Paused) => format!(" Paused while {provider} match data is on."),
        _ => String::new(),
    };
    let tip = format!("{reads}: {}, {when}, {place}.{after}", lower(delivers));
    Source {
        kind: about.source,
        line: format!("{delivers}, {when}. {}.", capital(&place)),
        name,
        state,
        tip,
        elements,
        fires: about.fires,
    }
}

/// What `element` gives, in words: the kinds it fires, the kind it times or that it pauses.
fn element(game: &Game, element: &HudElement) -> Element {
    let many = |id: &'static str| game.event(id).map_or(id, |def| def.words.many);
    let gives = match element.role {
        ElementRole::Fires(ids) => {
            let kinds: Vec<String> = ids.iter().map(|id| lower(many(id))).collect();
            capital(&kinds.join(", "))
        }
        ElementRole::Times(id) => {
            let one = game.event(id).map_or(id, |def| def.words.one);
            format!("When a {} landed", lower(one))
        }
        ElementRole::Pauses => "Pauses while you are out".to_owned(),
    };
    Element { name: element.name, place: element.place, gives }
}

/// The order within one state (module doc, The order).
const fn rank(source: GameSource) -> u8 {
    match source {
        GameSource::MatchReport => 0,
        GameSource::ScreenRules => 1,
        _ => 2,
    }
}

/// A source's name inside a sentence: "game log", "HUD", "Riot match data".
fn in_sentence(source: GameSource, name: &str) -> String {
    match source {
        GameSource::ScreenRules | GameSource::MatchReport => name.to_owned(),
        _ => lower(name),
    }
}

/// "a", "a and b", "a, b and c".
fn joined(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// `words` with a lower-case first letter, unless its first word is all capitals ("HUD").
fn lower(words: &str) -> String {
    let first = words.split(' ').next().unwrap_or_default();
    let acronym = first.len() > 1 && first.chars().all(|c| !c.is_lowercase());
    let mut chars = words.chars();
    match chars.next() {
        Some(c) if !acronym => c.to_lowercase().chain(chars).collect(),
        _ => words.to_owned(),
    }
}

/// `words` with a capital first letter.
fn capital(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use bsp_model::game::GameId;

    use super::*;

    fn game(id: &str) -> &'static Game {
        bsp_games::by_id(&GameId::new(id)).expect("a registered game")
    }

    fn of(id: &str, on: bool, report_on: bool) -> Sources {
        let game = game(id);
        let report = game.report.as_ref().map(|def| (def.provider, report_on));
        Sources::of(&Inputs { game, on, report, installed: true })
    }

    /// Each source's name and state word, in the list's order.
    fn chips(sources: &Sources) -> Vec<(&str, &str)> {
        sources.list.iter().map(|s| (s.name.as_str(), s.state.word())).collect()
    }

    #[test]
    fn valorant_reads_its_three_sources_with_the_report_off_and_on() {
        let off = of("valorant", true, false);
        assert_eq!(chips(&off), [("HUD", "On"), ("Game log", "On"), ("Riot match data", "Off")]);
        assert_eq!(
            (off.lead.as_str(), off.summary.as_str()),
            ("On this PC", "HUD and game log, on this PC")
        );
        let hud = &off.list[0];
        assert_eq!(hud.line, "Your kills and deaths, live. On this PC.");
        assert_eq!(
            hud.tip,
            "Reads the kill feed (top right), the kill banner (below the crosshair) and the \
             spectator prompt (bottom left): your kills and deaths, live, on this PC."
        );
        let elements: Vec<(&str, &str, &str)> =
            hud.elements.iter().map(|e| (e.name, e.place, e.gives.as_str())).collect();
        assert_eq!(
            elements,
            [
                ("Kill feed", "top right", "Kills, deaths"),
                ("Kill banner", "below the crosshair", "When a kill landed"),
                ("Spectator prompt", "bottom left", "Pauses while you are out"),
            ]
        );
        let report = &off.list[2];
        assert_eq!(
            report.line,
            "Kills, assists, rounds and the spike, after each match. Online from Riot."
        );

        let on = of("valorant", true, true);
        assert_eq!(chips(&on), [("Riot match data", "On"), ("Game log", "On"), ("HUD", "Paused")]);
        assert_eq!(on.lead, "Partly online");
        assert_eq!(on.summary, "Riot match data and game log, partly online");
        assert!(
            on.list[2].tip.ends_with(" Paused while Riot match data is on."),
            "{}",
            on.list[2].tip
        );
        let off_all = of("valorant", false, true);
        assert!(off_all.list.iter().all(|source| source.state == State::Off));
        assert_eq!(
            (off_all.lead.as_str(), off_all.title.as_str()),
            ("Auto clips off", "How clips are made in VALORANT")
        );
    }

    /// Every game's page has the same fields: one line per source, its tooltip, and the HUD's
    /// elements.
    #[test]
    fn every_game_has_the_same_fields_for_every_source() {
        for game in bsp_games::GAMES.iter().filter(|game| !game.sources().is_empty()) {
            let sources = of(game.id, true, false);
            assert_eq!(sources.list.len(), game.sources().len(), "{}", game.id);
            for source in &sources.list {
                assert!(source.line.ends_with('.') && source.tip.ends_with('.'), "{source:?}");
                let hud = source.kind == GameSource::ScreenRules;
                assert_eq!(hud, !source.elements.is_empty(), "{}: {}", game.id, source.name);
            }
        }
        let cs2 = of("cs2", true, false);
        assert_eq!(chips(&cs2), [("Game events", "On")]);
        assert_eq!(cs2.summary, "Game events, on this PC");
        assert!(cs2.list[0].tip.starts_with("Counter-Strike 2 sends its events to Backspin: your"));
        let finals = of("the-finals", false, false);
        assert_eq!(
            (chips(&finals), finals.lead.as_str()),
            (vec![("HUD", "Off")], "Auto clips off")
        );
    }

    /// The kinds only the match report states need it while its switch is off; a streak needs
    /// what its counted kind needs.
    #[test]
    fn a_kind_whose_every_source_is_off_names_the_source_it_needs() {
        let valorant = game("valorant");
        let def = |id| valorant.event(id).expect("declared");
        let off = of("valorant", true, false);
        assert_eq!(off.needs(def("knife_kill")), Some("Riot match data"));
        assert_eq!(off.needs(def("clutch")), Some("Riot match data"));
        assert_eq!(off.needs(def("kill")), None, "the HUD fires it");
        assert_eq!(off.needs(def("multi_kill")), None, "it counts kills");
        assert_eq!(of("valorant", true, true).needs(def("knife_kill")), None);
        assert_eq!(of("valorant", false, false).needs(def("knife_kill")), None, "all off");
    }
}
