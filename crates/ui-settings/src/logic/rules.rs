//! The auto clip rules a game's page reads and writes (settings version 3). The settings hold, per
//! game, what the user changed over the values the game ships with, keyed by the ids of the kinds
//! the game declares (`bsp_model::settings`, module `auto_clips`). This module is where a game's id
//! meets its declarations (`bsp_games`): the kinds it declares ([`events`]), its rule table
//! ([`table`]), a change of it ([`edit`], [`copy`]) and the rows its page lists ([`rows`]).
//!
//! **The rows** of the card "Clip targets" are a pure function of the game's rule table: one
//! [`Row`] per target, so the declared kinds in declared order. The bookmark has no row: it only
//! marks and is no target. Nothing here or on the page names a kind; every word comes from a
//! declaration.
//! - A row's label is its kind's `Words::one`, its hint the kind's `Words::hint`.
//! - A streak's row has a [`Condition`]: the tiers its kind declares, each labelled by the kind's
//!   `ValueWords`, where the kind declares tiers and the game reports rounds
//!   (`bsp_integration::Game::rounds`); else the least count, within our own bounds
//!   (`bsp_model::settings::LEAST_COUNT`). Its hint follows the condition and names the counted
//!   kind by its `Words::many` ("At least this many kills in one fight").
//! - The tile's "N targets" counts the rows that are on ([`on_count`]).
//!
//! [`search_words`] gives the settings search the words of every game's rows, so a kind a game
//! declares is found without a list of kinds here.

use std::borrow::Cow;
use std::sync::LazyLock;

use bsp_model::event::EventDef;
use bsp_model::game::GameId;
use bsp_model::settings::{AutoClipSettings, RuleTable, Streak, Target};
use bsp_model::time::TimeSpan;

/// The kinds `game` declares; none for a game without an integration, which makes no auto
/// clips.
pub fn events(game: &GameId) -> &'static [&'static EventDef] {
    bsp_games::by_id(game).map_or(&[], |game| game.events)
}

/// Whether the source of `game` reports the rounds of a match (`bsp_integration::Game::rounds`).
pub fn has_rounds(game: &GameId) -> bool {
    bsp_games::by_id(game).is_some_and(|game| game.rounds)
}

/// The rule table of `game`: its choices over the values its kinds ship with.
pub fn table(auto: &AutoClipSettings, game: &GameId) -> RuleTable {
    auto.rules_for(game, events(game))
}

/// Changes the rules of `game`: what `change` does to the game's table is stored as the game's
/// choices (`AutoClipSettings::edit`).
pub fn edit<T>(
    auto: &mut AutoClipSettings,
    game: &GameId,
    change: impl FnOnce(&mut RuleTable) -> T,
) -> T {
    auto.edit(game, events(game), change)
}

/// "Copy rules from": the game `to` takes the rules of the game `from`
/// (`AutoClipSettings::copy_rules`).
pub fn copy(auto: &mut AutoClipSettings, from: &GameId, to: &GameId) {
    auto.copy_rules((from, events(from)), (to, events(to)));
}

/// One tier of a streak's condition: its count, its words and whether it is chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tier {
    pub count: u32,
    pub label: String,
    pub on: bool,
}

/// A streak row's condition (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    /// The declared tiers of a round, in declared order.
    Tiers(Vec<Tier>),
    /// The least count of a fight, with the names of its number and of its minus and plus
    /// buttons ("Least kills of a multi-kill", "One kill fewer", "One kill more").
    Least { count: u32, name: String, signs: (String, String) },
}

/// One row of the card "Clip targets" (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The id of the row's kind: the key of its choice in the settings.
    pub id: &'static str,
    pub label: &'static str,
    pub hint: Option<Cow<'static, str>>,
    /// `Some` for a streak.
    pub condition: Option<Condition>,
    pub before: TimeSpan,
    pub after: TimeSpan,
    pub on: bool,
}

/// The rows of the game whose rule table is `table` (module doc); `rounds` says whether the
/// game reports rounds.
pub fn rows(table: &RuleTable, rounds: bool) -> Vec<Row> {
    table.targets().iter().map(|target| row(table, target, rounds)).collect()
}

/// How many rows of the game whose rule table is `table` are on.
pub fn on_count(table: &RuleTable) -> usize {
    table.targets().iter().filter(|target| target.enabled).count()
}

fn row(table: &RuleTable, target: &Target, rounds: bool) -> Row {
    let def = target.def;
    let condition = target.streak.as_ref().map(|streak| condition(table, def, streak, rounds));
    let hint = match &condition {
        // The tiers' chips say which counts the user picks; the hint says only their scope.
        Some(Condition::Tiers(_)) => Some(Cow::Borrowed("In one round")),
        Some(Condition::Least { .. }) => {
            let of = target.streak.as_ref().map_or(def, |streak| counted(table, def, streak));
            let many = of.words.many.to_lowercase();
            Some(Cow::Owned(format!("At least this many {many} in one fight")))
        }
        None => def.words.hint.map(Cow::Borrowed),
    };
    Row {
        id: def.id,
        label: def.words.one,
        hint,
        condition,
        before: target.pre_roll,
        after: target.post_roll,
        on: target.enabled,
    }
}

/// The kind the streak `streak` of the kind `def` counts; `def` itself where the table holds
/// no kind of that id (the `bsp-games` tests refuse such a declaration).
fn counted(table: &RuleTable, def: &'static EventDef, streak: &Streak) -> &'static EventDef {
    table.target(streak.of).map_or(def, |target| target.def)
}

fn condition(
    table: &RuleTable,
    def: &'static EventDef,
    streak: &Streak,
    rounds: bool,
) -> Condition {
    if rounds && !streak.declared.is_empty() {
        let label = |count: u32| def.value.map_or_else(|| count.to_string(), |w| w.label(count));
        let tier = |count: &u32| Tier {
            count: *count,
            label: label(*count),
            on: streak.tiers().contains(count),
        };
        return Condition::Tiers(streak.declared.iter().map(tier).collect());
    }
    let of = counted(table, def, streak).words;
    Condition::Least {
        count: streak.least,
        name: format!("Least {} of a {}", of.many.to_lowercase(), def.words.title),
        signs: (format!("One {} fewer", of.title), format!("One {} more", of.title)),
    }
}

/// The words the search finds the card "Clip targets" by: the labels of every registered game's
/// rows and of their tiers, in lower case.
pub fn search_words() -> &'static str {
    static WORDS: LazyLock<String> = LazyLock::new(|| {
        let mut words: Vec<String> = Vec::new();
        let mut add = |word: String| {
            if !words.contains(&word) {
                words.push(word);
            }
        };
        for game in bsp_games::GAMES.iter().filter(|game| !game.events.is_empty()) {
            let table = RuleTable::shipped(game.events);
            for row in rows(&table, game.rounds) {
                add(row.label.to_lowercase());
                if let Some(Condition::Tiers(tiers)) = row.condition {
                    for tier in tiers {
                        add(tier.label.to_lowercase());
                    }
                }
            }
        }
        words.join(" ")
    });
    &WORDS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(game: &str) -> GameId {
        GameId::new(game)
    }

    /// The rows of `game` as it ships: label, hint and how the condition reads.
    fn shipped(game: &str) -> Vec<(&'static str, Option<String>, String)> {
        let game = id(game);
        let table = table(&AutoClipSettings::default(), &game);
        rows(&table, has_rounds(&game))
            .into_iter()
            .map(|row| {
                let condition = match row.condition {
                    None => String::new(),
                    Some(Condition::Tiers(tiers)) => {
                        let labels: Vec<String> =
                            tiers.into_iter().map(|tier| tier.label).collect();
                        labels.join(" ")
                    }
                    Some(Condition::Least { count, .. }) => format!("least {count}"),
                };
                (row.label, row.hint.map(Cow::into_owned), condition)
            })
            .collect()
    }

    fn labels(game: &str) -> Vec<&'static str> {
        shipped(game).into_iter().map(|(label, ..)| label).collect()
    }

    /// The page of every game with sources lists the game's declared kinds in declared order and no
    /// Bookmark, which only marks; a game without sources has no row.
    #[test]
    fn a_games_rows_are_its_declared_kinds_in_order_and_no_bookmark() {
        // What the user reads on CS2's page; every other game by the rule below.
        let cs2 = ["Multi-kill", "Headshot", "One-tap", "Kill", "Round won", "Match won", "Death"];
        assert_eq!(labels("cs2"), cs2);
        assert_eq!(labels("fortnite"), [""; 0], "no sources: no row");
        for game in bsp_games::GAMES {
            let declared: Vec<&str> = game.events.iter().map(|def| def.words.one).collect();
            assert_eq!(labels(game.id), declared, "{}", game.id);
        }
    }

    /// A row's second line only adds what its label does not say ("Kill / Every single kill" and
    /// "Knife kill / A kill with the knife" were duplicates): no game's row restates its label, and
    /// a hint never repeats the label's words in its first ones.
    #[test]
    fn no_rows_hint_restates_its_label() {
        for game in bsp_games::GAMES {
            for (label, hint, _) in shipped(game.id) {
                let Some(hint) = hint else { continue };
                let hint = hint.to_lowercase();
                let label = label.to_lowercase();
                assert!(!hint.contains(&label), "{}: {label} / {hint}", game.id);
            }
        }
        for (game, kind) in [("valorant", "Kill"), ("valorant", "Knife kill"), ("cs2", "Kill")] {
            let row = shipped(game).into_iter().find(|(label, ..)| *label == kind);
            assert_eq!(row.map(|(_, hint, _)| hint), Some(None), "{game}: {kind}");
        }
    }

    /// Words and conditions come from the declarations: tiers by their value words where the
    /// game reports rounds, the least count elsewhere, the hint of each from its condition.
    #[test]
    fn a_streak_reads_its_tiers_in_a_round_game_and_the_least_count_elsewhere() {
        let cs2 = shipped("cs2");
        let tiers = ("Multi-kill", Some("In one round".to_owned()), "2K 3K 4K Ace".into());
        assert_eq!(cs2.first(), Some(&tiers));
        assert_eq!(cs2.get(2), Some(&("One-tap", None, String::new())));
        assert_eq!(cs2.get(3), Some(&("Kill", None, String::new())));
        assert_eq!(cs2.get(4), Some(&("Round won", None, String::new())));
        assert_eq!(cs2.last(), Some(&("Death", None, String::new())));
        let least = Some("At least this many kills in one fight".to_owned());
        for game in ["the-finals", "battlefield-6", "dota-2", "league-of-legends"] {
            let first = shipped(game).into_iter().next();
            assert_eq!(first, Some(("Multi-kill", least.clone(), "least 2".into())), "{game}");
        }
        let finals = id("the-finals");
        let table = table(&AutoClipSettings::default(), &finals);
        let row = rows(&table, false).into_iter().next().and_then(|row| row.condition);
        let named = Condition::Least {
            count: 2,
            name: "Least kills of a multi-kill".to_owned(),
            signs: ("One kill fewer".to_owned(), "One kill more".to_owned()),
        };
        assert_eq!(row, Some(named));
        // A game with rounds whose streak declares no tier still goes by the least count.
        let row = rows(&table, true).into_iter().next().and_then(|row| row.condition);
        assert!(matches!(row, Some(Condition::Least { .. })), "{row:?}");
        // And declared tiers stay off the page of a game without rounds.
        let cs2_table = super::table(&AutoClipSettings::default(), &id("cs2"));
        let row = rows(&cs2_table, false).into_iter().next().and_then(|row| row.condition);
        assert!(matches!(row, Some(Condition::Least { .. })), "{row:?}");
    }

    /// A row shows its game's own choice over the shipped value, and the tile's count follows
    /// the same rows.
    #[test]
    fn a_row_shows_its_games_choice_and_the_count_follows_the_rows() {
        let (cs2, finals) = (id("cs2"), id("the-finals"));
        let mut auto = AutoClipSettings::default();
        edit(&mut auto, &cs2, |table| {
            let kill = table.target_mut("kill").expect("CS2 declares kills");
            (kill.enabled, kill.pre_roll) = (true, TimeSpan::from_secs(15));
            let streak = table.target_mut("multi_kill").and_then(|target| target.streak.as_mut());
            streak.expect("CS2's streak").set_tier(2, false);
        });
        let kill = |auto: &AutoClipSettings, game: &GameId| {
            let rows = rows(&table(auto, game), has_rounds(game));
            let row = rows.into_iter().find(|row| row.id == "kill").expect("a Kill row");
            (row.on, row.before, row.after)
        };
        let secs = TimeSpan::from_secs;
        assert_eq!(kill(&auto, &cs2), (true, secs(15), secs(3)), "CS2's choice");
        assert_eq!(kill(&auto, &finals), (false, secs(10), secs(3)), "THE FINALS keeps what ships");
        let cs2_table = table(&auto, &cs2);
        let first = rows(&cs2_table, true).into_iter().next().and_then(|row| row.condition);
        let Some(Condition::Tiers(tiers)) = first else { panic!("CS2's tiers") };
        let on: Vec<(u32, bool)> = tiers.iter().map(|tier| (tier.count, tier.on)).collect();
        assert_eq!(on, [(2, false), (3, true), (4, true), (5, true)]);
        assert_eq!(on_count(&cs2_table), 2, "Multi-kill and Kill");
        let listed = rows(&cs2_table, true).iter().filter(|row| row.on).count();
        assert_eq!(on_count(&cs2_table), listed, "the same list");
        copy(&mut auto, &cs2, &finals);
        assert!(kill(&auto, &finals).0, "copied from CS2");
    }

    #[test]
    fn the_search_finds_the_targets_by_every_declared_word() {
        let words = search_words();
        for word in ["kill", "one-tap", "highscore", "round won", "revive", "ace", "2k"] {
            assert!(words.contains(word), "{word}: {words}");
        }
        assert!(!words.contains("bookmark"), "no target: {words}");
    }
}
