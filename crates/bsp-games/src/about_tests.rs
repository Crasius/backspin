//! Table tests of what every game says of how its auto clips are made
//! (`bsp_integration::SourceAbout`, `bsp_integration::HudElement`): one declaration per source,
//! ids that are the game's kinds, every kind fired by a source, the HUD elements against the
//! sections of every shipped HUD profile, and the word budgets. A rule is a function from a game
//! to its faults, so one more test proves on made-up games that each rule finds what it is there
//! for.

use std::collections::BTreeSet;

use bsp_detect::profile::Profile;
use bsp_integration::{ElementRole, Game, HudDef, HudElement, HudPart, SourceAbout};
use bsp_model::event::Role;
use bsp_model::game::GameSource;

use super::GAMES;

/// The most words of what a source delivers, an element's name and its place (our own budgets:
/// one line of a popover).
const DELIVERS_WORDS: usize = 6;
const NAME_WORDS: usize = 3;
const PLACE_WORDS: usize = 4;

/// Fails with every fault `rule` finds in a game, each named with its game.
fn hold_every_game_to(rule: fn(&Game) -> Vec<String>) {
    let faults: Vec<String> = GAMES
        .iter()
        .flat_map(|game| rule(game).into_iter().map(move |fault| format!("{}: {fault}", game.id)))
        .collect();
    assert!(faults.is_empty(), "{faults:#?}");
}

/// The ids an element fires or times.
const fn element_ids(element: &HudElement) -> &'static [&'static str] {
    match element.role {
        ElementRole::Fires(ids) => ids,
        ElementRole::Times(_) | ElementRole::Pauses => &[],
    }
}

/// Rule: one declaration per source the game has and none for a source it lacks; a game with
/// screen rules declares at least one HUD element, any other none.
fn coverage_faults(game: &Game) -> Vec<String> {
    let mut faults = Vec::new();
    let sources = game.sources();
    for source in &sources {
        let count = game.about.iter().filter(|about| about.source == *source).count();
        if count != 1 {
            faults.push(format!("{source:?} is declared {count} times"));
        }
    }
    for about in game.about.iter().filter(|about| !sources.contains(&about.source)) {
        faults.push(format!("{:?} is declared, but the game has no such source", about.source));
    }
    let has_hud = sources.contains(&GameSource::ScreenRules);
    if has_hud == game.hud_elements.is_empty() {
        faults.push(format!("{} HUD elements for screen rules {has_hud}", game.hud_elements.len()));
    }
    faults
}

/// Rule: every id a source fires, an element fires or times, or that ends a round is a declared kind, and every
/// declared kind is fired by a source; a streak through the kind it counts.
fn kind_faults(game: &Game) -> Vec<String> {
    let mut faults = Vec::new();
    let fired: BTreeSet<&str> =
        game.about.iter().flat_map(|about| about.fires.iter().copied()).collect();
    let timed = game.hud_elements.iter().filter_map(|element| match element.role {
        ElementRole::Times(id) => Some(id),
        _ => None,
    });
    let named = game.hud_elements.iter().flat_map(element_ids).copied().chain(timed);
    let ending = game.round_ends.iter().copied();
    for id in fired.iter().copied().chain(named).chain(ending) {
        if game.event(id).is_none() {
            faults.push(format!("`{id}` is named, but not declared"));
        }
    }
    for def in game.events {
        let counted = match def.role {
            Role::Streak { of, .. } => of,
            Role::Moment => def.id,
        };
        if !fired.contains(counted) {
            faults.push(format!("no source fires `{}`", def.id));
        }
    }
    faults
}

/// Rule: the HUD source fires what its elements fire, and an element that times a kind times
/// one an element fires.
fn element_faults(game: &Game) -> Vec<String> {
    let mut faults = Vec::new();
    let Some(hud) = game.about_of(GameSource::ScreenRules) else { return faults };
    let declared: BTreeSet<&str> = hud.fires.iter().copied().collect();
    let by_elements: BTreeSet<&str> =
        game.hud_elements.iter().flat_map(element_ids).copied().collect();
    if declared != by_elements {
        faults.push(format!("the HUD fires {declared:?}, its elements {by_elements:?}"));
    }
    for element in game.hud_elements {
        if let ElementRole::Times(id) = element.role
            && !by_elements.contains(id)
        {
            faults.push(format!("{} times `{id}`, which no element fires", element.name));
        }
        if element.parts.is_empty() {
            faults.push(format!("{} reads no part of the profile", element.name));
        }
    }
    faults
}

/// The words of `text`: its runs without spaces.
fn words(text: &str) -> usize {
    text.split(' ').filter(|word| !word.is_empty()).count()
}

/// Whether `text` is tidy: not empty, no run of spaces, no space at its ends, no full stop.
fn tidy(text: &str) -> bool {
    !text.is_empty() && !text.contains("  ") && text.trim() == text && !text.ends_with('.')
}

/// Rule: the words keep their budgets.
fn word_faults(game: &Game) -> Vec<String> {
    let mut faults = Vec::new();
    let mut check = |what: &str, text: &str, most: usize| {
        if !tidy(text) || words(text) > most {
            faults.push(format!("{what} `{text}`: at most {most} tidy words"));
        }
    };
    for SourceAbout { source, delivers, .. } in game.about {
        check(&format!("{source:?} delivers"), delivers, DELIVERS_WORDS);
    }
    for element in game.hud_elements {
        check("an element's name", element.name, NAME_WORDS);
        check("an element's place", element.place, PLACE_WORDS);
    }
    faults
}

#[test]
fn every_source_is_declared_once_and_only_screen_rules_have_elements() {
    hold_every_game_to(coverage_faults);
}

#[test]
fn every_named_id_is_a_kind_and_every_kind_is_fired_by_a_source() {
    hold_every_game_to(kind_faults);
}

#[test]
fn the_hud_fires_what_its_elements_fire() {
    hold_every_game_to(element_faults);
}

#[test]
fn every_declaration_keeps_its_word_budget() {
    hold_every_game_to(word_faults);
}

/// The parts of a shipped profile and the kinds each names: the banner's actions and the discs'
/// kinds fire, the feed's marks fire, the marker and the ring time, the dead state pauses.
fn profile_parts(profile: &Profile) -> Vec<(HudPart, Vec<&'static str>)> {
    let mut parts = Vec::new();
    if let Some(banner) = profile.banner() {
        let ids = banner.actions.iter().map(|action| action.event.id()).collect();
        parts.push((HudPart::Banner, ids));
    }
    if let Some(discs) = profile.discs() {
        parts.push((HudPart::Discs, discs.kinds.iter().map(|kind| kind.event.id()).collect()));
    }
    if let Some(feed) = profile.feed() {
        let ids = feed.marks.iter().flatten().map(|mark| mark.event.id()).collect();
        parts.push((HudPart::Feed, ids));
    }
    if let Some(marker) = profile.marker() {
        parts.push((HudPart::Marker, vec![marker.event.id()]));
    }
    if let Some(ring) = profile.ring() {
        parts.push((HudPart::Ring, vec![ring.event.id()]));
    }
    if profile.dead().is_some() {
        parts.push((HudPart::Dead, Vec::new()));
    }
    parts
}

/// The profile's sections are the truth and the declaration names them: every section of every
/// shipped HUD language has an element that reads it and no element reads a section the profile
/// lacks, an element's kinds are those of its sections (fired by the banner, the discs and the
/// feed, timed by the marker and the ring), and the dead state's element pauses.
#[test]
fn every_section_of_every_shipped_profile_has_its_declared_element() {
    for game in GAMES {
        for language in game.hud.iter().flat_map(|hud| hud.languages) {
            let what = format!("{} hud/{}", game.id, language.code);
            let profile = Profile::for_game(game, Some(language.code)).expect(&what);
            let parts = profile_parts(&profile);
            let in_profile: BTreeSet<HudPart> = parts.iter().map(|(part, _)| *part).collect();
            let declared: BTreeSet<HudPart> = game
                .hud_elements
                .iter()
                .flat_map(|element| element.parts.iter().copied())
                .collect();
            assert_eq!(declared, in_profile, "{what}: the declared parts");
            for element in game.hud_elements {
                let named: BTreeSet<&str> = parts
                    .iter()
                    .filter(|(part, _)| element.parts.contains(part))
                    .flat_map(|(_, ids)| ids.iter().copied())
                    .collect();
                let expected: BTreeSet<&str> = match element.role {
                    ElementRole::Fires(ids) => ids.iter().copied().collect(),
                    ElementRole::Times(id) => BTreeSet::from([id]),
                    ElementRole::Pauses => BTreeSet::new(),
                };
                assert_eq!(named, expected, "{what}: {}", element.name);
                let pauses = element.role == ElementRole::Pauses;
                let fires_by = |part: &HudPart| {
                    matches!(part, HudPart::Banner | HudPart::Discs | HudPart::Feed)
                };
                let kind_fits = element.parts.iter().all(|part| match element.role {
                    ElementRole::Fires(_) => fires_by(part),
                    ElementRole::Times(_) => matches!(part, HudPart::Marker | HudPart::Ring),
                    ElementRole::Pauses => *part == HudPart::Dead,
                });
                assert!(kind_fits, "{what}: {} and its parts {:?}", element.name, element.parts);
                assert!(pauses || !element.parts.contains(&HudPart::Dead), "{what}");
            }
        }
    }
}

/// The rules find what they are there for, on made-up games: each breaks one rule.
#[test]
fn each_rule_finds_its_fault_in_a_made_up_game() {
    const BASE: Game = Game::listed("made-up", "Made up", &[], None);
    const HUD_ONLY: SourceAbout =
        SourceAbout { source: GameSource::ScreenRules, delivers: "Your kills", fires: &["kill"] };
    const BANNER: HudElement = HudElement {
        name: "Event banner",
        place: "below the crosshair",
        role: ElementRole::Fires(&["kill"]),
        parts: &[HudPart::Banner],
    };
    type Rule = fn(&Game) -> Vec<String>;
    let finals = super::by_id(&bsp_model::game::GameId::new("the-finals")).expect("registered");
    let twice = Game { about: &[HUD_ONLY, HUD_ONLY], ..copy(finals) };
    let foreign = Game { about: &[HUD_ONLY], hud_elements: &[BANNER], ..BASE };
    let unknown = Game {
        about: &[SourceAbout { fires: &["ace"], ..HUD_ONLY }],
        hud_elements: &[HudElement { role: ElementRole::Fires(&["ace"]), ..BANNER }],
        ..copy(finals)
    };
    let silent = Game { about: &[SourceAbout { fires: &["kill"], ..HUD_ONLY }], ..copy(finals) };
    let mismatch = Game { hud_elements: &[BANNER], ..copy(finals) };
    let timing = Game {
        hud_elements: &[HudElement { role: ElementRole::Times("revive"), ..BANNER }],
        ..copy(finals)
    };
    let long = Game {
        about: &[SourceAbout {
            delivers: "Your kills assists revives and many more things",
            ..HUD_ONLY
        }],
        ..copy(finals)
    };
    let cases: [(Rule, &Game, &str); 7] = [
        (coverage_faults, &twice, "ScreenRules is declared 2 times"),
        (coverage_faults, &foreign, "ScreenRules is declared, but the game has no such source"),
        (kind_faults, &unknown, "`ace` is named, but not declared"),
        (kind_faults, &silent, "no source fires `assist`"),
        (element_faults, &mismatch, "the HUD fires"),
        (element_faults, &timing, "Event banner times `revive`, which no element fires"),
        (word_faults, &long, "ScreenRules delivers"),
    ];
    for (rule, game, fault) in cases {
        let found = rule(game);
        assert!(found.iter().any(|found| found.starts_with(fault)), "{fault}: {found:?}");
    }
    for rule in [coverage_faults, kind_faults, element_faults, word_faults] {
        assert_eq!(rule(finals), [""; 0], "THE FINALS is sound");
    }
}

/// A copy of `game`'s fields that a made-up game changes one of, without its machinery.
fn copy(game: &Game) -> Game {
    Game {
        id: game.id,
        name: game.name,
        executables: game.executables,
        steam_app_id: game.steam_app_id,
        modes: game.modes,
        rounds: game.rounds,
        round_ends: game.round_ends,
        auto_clip_facts: game.auto_clip_facts,
        about: game.about,
        hud_elements: game.hud_elements,
        events: game.events,
        gsi: None,
        poll: None,
        stats: None,
        log: None,
        report: None,
        hud: game.hud.as_ref().map(|hud| HudDef { languages: hud.languages }),
    }
}
