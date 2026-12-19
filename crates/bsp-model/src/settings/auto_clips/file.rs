//! The auto clip settings as a settings file holds them: version 3's shape and the ones before
//! it, each loading so that every game keeps what it clipped.
//!
//! - **Version 3** holds, beside the switches, only `games`: per game the choices that differ
//!   from the shipped values (`super`, module doc). An entry's unknown ids load as they are.
//! - **An older file is known by its shape**, never by the file's version number: it has a
//!   key of the global level, which version 3 never writes (`rules`, `multi_kill`,
//!   `fight_kills`, `min_kills`, `game_events`, or a grouping value beside them; a version 2
//!   file always has the first two), or a game's entry with a full rule set (`rules`,
//!   `multi_kill`, `fight_kills`). It first loads into version 2's types as it always did
//!   (module `v2`, which also reads version 1 and the tiers alone) and then takes the step.
//! - **The step from version 2** ([`step`]) turns full rule sets into choices:
//!   - Each game entry of the file, whatever its id, keeps its values. Each of the seven games
//!     version 2 shipped with sources ([`V2_GAMES`]) that has no entry gets the file's global
//!     values, which it followed. The list is fixed: it describes version 2, not today's games.
//!   - Every rule, tier set, least count and grouping value that differs from version 2's
//!     shipped value of the same id (`v2::RuleSet::shipped`) becomes that game's choice; an equal
//!     value is no choice. No id is renamed: version 2's kind names are the ids the games
//!     declare.
//!   - `clutch` entries are dropped: no source emits one, so no game declares it. The
//!     bookmark's rule is dropped too: the bookmark only marks and has no target.
//!     Version 3's bookmark choices go in `bsp_store::settings_file` (Older shapes).
//!   - The step changes no rule, because each game's declared values equal version 2's shipped
//!     ones for the same ids (the `bsp-games` tests hold them to `super::version_2_target`).
//!     Two things do change, and neither is the step's: a kind that counts as another now also
//!     follows that kind's target, so with Kill on and Headshot off a headshot makes a clip;
//!     and a game with neither sources nor an entry followed the file's global rule
//!     set and now follows the shipped values, since nothing is left between a game and what
//!     ships. Such a game made auto clips by the bookmark alone and makes none since the bookmark
//!     only marks, and
//!     a global set differs from the shipped one only in a file that came changed out of
//!     version 1 or was edited by hand.
//!   - A game's entry that also holds version 3's `events` (a file mixed by hand) keeps them
//!     over what the step made of its rule set.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::v2::{Globals, Grouping, MULTI_KILL, Rule, RuleSet, Tiers};
use super::{AutoClipSettings, EventChoice, RuleChoices};
use crate::event::BOOKMARK;
use crate::game::GameId;

/// The games version 2 shipped with sources: the ones that followed a file's global rule set
/// with more than the bookmark (module doc, The step from version 2).
const V2_GAMES: [&str; 7] =
    ["cs2", "the-finals", "battlefield-6", "league-of-legends", "dota-2", "kovaaks", "aimlab"];
/// The kind version 2 listed and no game declares (module doc, The step from version 2).
const CLUTCH: &str = "clutch";

/// One game's entry as a file holds it, of any shape (module doc).
#[derive(Default, Deserialize)]
#[serde(default)]
struct GameFile {
    /// Version 3's choices per event id.
    events: BTreeMap<String, EventChoice>,
    /// The grouping values: version 3's choices, and the values of a version 2 rule set.
    #[serde(flatten)]
    grouping: Grouping,
    /// Version 2's full rule set.
    rules: Option<BTreeMap<String, Rule>>,
    multi_kill: Option<Tiers>,
    fight_kills: Option<u32>,
}

impl GameFile {
    fn is_older(&self) -> bool {
        self.rules.is_some() || self.multi_kill.is_some() || self.fight_kills.is_some()
    }

    /// The entry as version 3 holds it.
    fn into_choices(self) -> RuleChoices {
        let Grouping { fight_span, watch, cooldown, daily_budget } = self.grouping;
        RuleChoices { events: self.events, fight_span, watch, cooldown, daily_budget }
    }
}

/// `auto_clips` as a file holds it, of any shape (module doc).
#[derive(Deserialize)]
#[serde(default)]
pub(super) struct AutoClipFile {
    games: BTreeMap<GameId, GameFile>,
    disabled_games: Vec<GameId>,
    verdict_labels: bool,
    /// The global level of an older file.
    rules: Option<BTreeMap<String, Rule>>,
    multi_kill: Option<Tiers>,
    fight_kills: Option<u32>,
    min_kills: Option<u32>,
    game_events: Option<BTreeMap<GameId, BTreeMap<String, bool>>>,
    #[serde(flatten)]
    grouping: Grouping,
}

impl Default for AutoClipFile {
    fn default() -> Self {
        let AutoClipSettings { disabled_games, verdict_labels, .. } = AutoClipSettings::default();
        Self {
            games: BTreeMap::new(),
            disabled_games,
            verdict_labels,
            rules: None,
            multi_kill: None,
            fight_kills: None,
            min_kills: None,
            game_events: None,
            grouping: Grouping::default(),
        }
    }
}

impl From<AutoClipFile> for AutoClipSettings {
    fn from(file: AutoClipFile) -> Self {
        let AutoClipFile { games, disabled_games, verdict_labels, .. } = file;
        let globals = Globals {
            rules: file.rules,
            multi_kill: file.multi_kill,
            fight_kills: file.fight_kills,
            min_kills: file.min_kills,
            game_events: file.game_events,
            grouping: file.grouping,
        };
        let older = !globals.is_empty() || games.values().any(GameFile::is_older);
        let games = if older {
            step(globals, games)
        } else {
            games.into_iter().map(|(game, entry)| (game, entry.into_choices())).collect()
        };
        Self { games, disabled_games, verdict_labels }
    }
}

/// The games' choices of an older file (module doc, The step from version 2).
fn step(globals: Globals, entries: BTreeMap<GameId, GameFile>) -> BTreeMap<GameId, RuleChoices> {
    let mut own_events = BTreeMap::new();
    let mut rule_sets = BTreeMap::new();
    for (game, entry) in entries {
        let GameFile { events, grouping, rules, multi_kill, fight_kills } = entry;
        rule_sets
            .insert(game.clone(), RuleSet::of_entry(rules, multi_kill, fight_kills, &grouping));
        own_events.insert(game, events);
    }
    let (defaults, mut games) = globals.rule_sets(rule_sets);
    for game in V2_GAMES {
        games.entry(GameId::new(game)).or_insert_with(|| defaults.clone());
    }
    let shipped = RuleSet::shipped();
    let games = games.into_iter().map(|(game, rules)| {
        let mut choices = choices(&rules, &shipped);
        choices.events.extend(own_events.remove(&game).unwrap_or_default());
        (game, choices)
    });
    games.filter(|(_, choices)| !choices.is_empty()).collect()
}

/// What `rules` hold that differs from version 2's `shipped` rule set.
fn choices(rules: &RuleSet, shipped: &RuleSet) -> RuleChoices {
    let ids = rules.rules.keys().chain(shipped.rules.keys());
    let mut events = BTreeMap::new();
    // Neither is a target today (module doc, The step from version 2).
    for id in ids.filter(|id| *id != CLUTCH && *id != BOOKMARK.id) {
        let (rule, ships) = (rules.rule(id), shipped.rule(id));
        let mut choice = EventChoice {
            enabled: changed(rule.enabled, &ships.enabled),
            pre_roll: changed(rule.pre_roll, &ships.pre_roll),
            post_roll: changed(rule.post_roll, &ships.post_roll),
            ..EventChoice::default()
        };
        if id == MULTI_KILL {
            choice.least = changed(rules.fight_kills, &shipped.fight_kills);
            choice.tiers =
                changed(rules.tiers.counts(), &shipped.tiers.counts()).map(<[u32]>::to_vec);
        }
        if !choice.is_empty() {
            events.insert(id.clone(), choice);
        }
    }
    RuleChoices {
        events,
        fight_span: changed(rules.fight_span, &shipped.fight_span),
        watch: changed(rules.watch, &shipped.watch),
        cooldown: changed(rules.cooldown, &shipped.cooldown),
        daily_budget: changed(rules.daily_budget, &shipped.daily_budget),
    }
}

/// `value` where it is not version 2's `shipped` one.
fn changed<T: PartialEq>(value: T, shipped: &T) -> Option<T> {
    (value != *shipped).then_some(value)
}
