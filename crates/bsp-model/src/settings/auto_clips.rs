//! Auto clip settings (settings version 3): per game only what the user changed, over
//! the values the game ships with. Nothing here names an event kind: a game declares its kinds
//! (`crate::event`, module `def`), and the settings key them by id.
//!
//! - **What ships.** A kind's target ships as its definition says (`EventDef::clip`: on or off, the
//!   seconds before and after its event). The bookmark is no target: it only marks. A streak ships
//!   with every tier its kind declares chosen and the least count of two ([`LEAST_COUNT`]). The
//!   grouping values ship the same for every game ([`RuleTable::shipped`]): a fight span of 90 s, a
//!   watch of 30 s, no pause between clips and 100 GB of auto clips per day (20 GB hold only 16
//!   clips of a CS2 deathmatch at 2160p and 100 Mbit/s, so a lower cap drops the later clips of a
//!   long session).
//! - **What the file holds** ([`AutoClipSettings::games`]): per game a [`RuleChoices`] with what
//!   differs from the shipped values, per event id an [`EventChoice`] (`enabled`, `pre_roll`,
//!   `post_roll`, a streak's `least` and `tiers`) and the four grouping values. A game without
//!   an entry follows what ships; there is no level between a game and the shipped values. An
//!   id the game does not declare stays in the file and is ignored, so a choice outlives a
//!   build that lacks its kind; a tier the streak does not declare is ignored likewise.
//! - **The rule table** ([`AutoClipSettings::rules_for`]): a game's choices over the shipped values
//!   of the kinds it declares, as one [`Target`] per kind in declared order. A target knows the
//!   kinds its kind counts as, the nearest first (a one-tap: the headshot, then the kill), and a
//!   streak its condition ([`Streak::is_met`]): in a round of a game that declares tiers, the
//!   count, everything from the last tier up counting as that tier, is a chosen tier; in every
//!   other group the count reaches the least count. The trigger policy takes a game's table once
//!   and reads nothing else of these settings (`bsp_policy`).
//! - **Changes** go through the table ([`AutoClipSettings::edit`]): a changed value is stored
//!   while it differs from the shipped one and leaves the file when it returns to it, and an
//!   entry without a choice goes. "Copy rules from" ([`AutoClipSettings::copy_rules`]) gives a
//!   game another game's grouping values and the values of every kind both tables hold; "Reset
//!   to defaults" ([`AutoClipSettings::reset_rules`]) drops the game's entry.
//!
//! How files of earlier versions load: the module `file`.

mod file;
mod v2;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::event::{EventDef, Role};
use crate::game::GameId;
use crate::time::TimeSpan;
use crate::units::ByteSize;

pub use v2::shipped_target as version_2_target;

/// The least and the most a streak's least count takes (our own bounds): two events are the
/// smallest streak, and 30 kills in one fight are beyond what a 64-player match brings.
pub const LEAST_COUNT: (u32, u32) = (2, 30);

/// The shipped fight span and watch of every game (module doc, What ships).
const FIGHT_SPAN: TimeSpan = TimeSpan::from_secs(90);
const WATCH: TimeSpan = TimeSpan::from_secs(30);
/// The shipped auto clips per day of every game: our own number.
const DAILY_BUDGET: ByteSize = ByteSize::from_gib(100);

/// What the user changed of one kind's target; a `None` follows the kind's shipped value
/// (module doc, What the file holds).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventChoice {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pre_roll: Option<TimeSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_roll: Option<TimeSpan>,
    /// A streak's least count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub least: Option<u32>,
    /// A streak's chosen tiers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiers: Option<Vec<u32>>,
}

impl EventChoice {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The choice with its seconds and its least count clamped into their ranges.
    fn normalized(mut self) -> Self {
        let within =
            |span: TimeSpan, top: i64| span.clamp(TimeSpan::ZERO, TimeSpan::from_secs(top));
        self.pre_roll = self.pre_roll.map(|span| within(span, 120));
        self.post_roll = self.post_roll.map(|span| within(span, 30));
        self.least = self.least.map(|least| least.clamp(LEAST_COUNT.0, LEAST_COUNT.1));
        self
    }
}

/// One game's entry: what the user changed of its rules (module doc, What the file holds).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RuleChoices {
    /// Per event id, the choices of its target.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub events: BTreeMap<String, EventChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fight_span: Option<TimeSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watch: Option<TimeSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cooldown: Option<TimeSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daily_budget: Option<ByteSize>,
}

impl RuleChoices {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Puts the choices over the shipped values of `table`.
    fn apply_to(&self, table: &mut RuleTable) {
        table.fight_span = self.fight_span.unwrap_or(table.fight_span);
        table.watch = self.watch.unwrap_or(table.watch);
        table.cooldown = self.cooldown.unwrap_or(table.cooldown);
        table.daily_budget = self.daily_budget.unwrap_or(table.daily_budget);
        for target in &mut table.targets {
            let Some(choice) = self.events.get(target.def.id) else { continue };
            target.enabled = choice.enabled.unwrap_or(target.enabled);
            target.pre_roll = choice.pre_roll.unwrap_or(target.pre_roll);
            target.post_roll = choice.post_roll.unwrap_or(target.post_roll);
            let Some(streak) = target.streak.as_mut() else { continue };
            streak.least = choice.least.unwrap_or(streak.least);
            if let Some(chosen) = &choice.tiers {
                streak.tiers.retain(|tier| chosen.contains(tier));
            }
        }
    }

    /// Takes what changed from the table `was` to the table `now`, both of the game whose
    /// shipped table is `shipped` (module doc, Changes).
    fn take(&mut self, was: &RuleTable, now: &RuleTable, shipped: &RuleTable) {
        keep(&mut self.fight_span, (&was.fight_span, &now.fight_span, &shipped.fight_span));
        keep(&mut self.watch, (&was.watch, &now.watch, &shipped.watch));
        keep(&mut self.cooldown, (&was.cooldown, &now.cooldown, &shipped.cooldown));
        keep(&mut self.daily_budget, (&was.daily_budget, &now.daily_budget, &shipped.daily_budget));
        for old in &was.targets {
            let id = old.def.id;
            let (Some(new), Some(ships)) = (now.target(id), shipped.target(id)) else { continue };
            let choice = self.events.entry(id.to_owned()).or_default();
            keep(&mut choice.enabled, (&old.enabled, &new.enabled, &ships.enabled));
            keep(&mut choice.pre_roll, (&old.pre_roll, &new.pre_roll, &ships.pre_roll));
            keep(&mut choice.post_roll, (&old.post_roll, &new.post_roll, &ships.post_roll));
            if let (Some(old), Some(new), Some(ships)) = (&old.streak, &new.streak, &ships.streak) {
                keep(&mut choice.least, (&old.least, &new.least, &ships.least));
                keep(&mut choice.tiers, (&old.tiers, &new.tiers, &ships.tiers));
            }
            if choice.is_empty() {
                self.events.remove(id);
            }
        }
    }

    /// The entry with every value clamped into its range and without a kind that holds no
    /// choice; `span_top` is the fight span's top.
    fn normalized(mut self, span_top: TimeSpan) -> Self {
        let within = |span: TimeSpan, top: TimeSpan| span.clamp(TimeSpan::ZERO, top);
        self.fight_span = self.fight_span.map(|span| within(span, span_top));
        self.watch = self.watch.map(|span| within(span, TimeSpan::from_secs(60)));
        self.cooldown = self.cooldown.map(|span| within(span, TimeSpan::from_secs(600)));
        self.events = std::mem::take(&mut self.events)
            .into_iter()
            .map(|(id, choice)| (id, choice.normalized()))
            .filter(|(_, choice)| !choice.is_empty())
            .collect();
        self
    }
}

/// A value that changed from `was` to `now` becomes the stored `choice` while it differs from
/// the `shipped` one, and leaves it otherwise; a value that did not change keeps what is stored.
fn keep<T: Clone + PartialEq>(choice: &mut Option<T>, (was, now, shipped): (&T, &T, &T)) {
    if was != now {
        *choice = (now != shipped).then(|| now.clone());
    }
}

/// A streak target's condition (module doc, The rule table).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Streak {
    /// The id of the kind it counts.
    pub of: &'static str,
    /// The tiers its kind declares, ascending, the last one open-ended; empty for a streak that
    /// goes by the least count alone.
    pub declared: &'static [u32],
    /// The chosen ones of them, in their order.
    tiers: Vec<u32>,
    /// The least count of a group that is no round of tiers, within [`LEAST_COUNT`].
    pub least: u32,
}

impl Streak {
    /// The chosen tiers, ascending.
    pub fn tiers(&self) -> &[u32] {
        &self.tiers
    }

    /// Chooses the declared tier `tier` or takes the choice back; a count the kind does not
    /// declare changes nothing.
    pub fn set_tier(&mut self, tier: u32, on: bool) {
        let chosen = |declared: &u32| {
            if *declared == tier { on } else { self.tiers.contains(declared) }
        };
        self.tiers = self.declared.iter().copied().filter(chosen).collect();
    }

    /// Whether a group that counts `count` meets the condition (module doc, The rule table);
    /// `round` says the group is a round of its game, else it is a fight.
    pub fn is_met(&self, count: u32, round: bool) -> bool {
        match self.declared.last() {
            Some(top) if round => self.tiers.contains(&count.min(*top)),
            _ => count >= self.least,
        }
    }
}

/// One kind's target in a game's rule table (module doc, The rule table).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub def: &'static EventDef,
    pub enabled: bool,
    pub pre_roll: TimeSpan,
    pub post_roll: TimeSpan,
    /// The ids of the kinds its kind counts as among the table's, the nearest first.
    pub counts_as: Vec<&'static str>,
    /// Its condition when its kind is a streak.
    pub streak: Option<Streak>,
}

impl Target {
    /// The target `def` ships with among the kinds `events`.
    fn shipped(def: &'static EventDef, events: &[&'static EventDef]) -> Self {
        let streak = match def.role {
            Role::Moment => None,
            Role::Streak { of, tiers } => {
                Some(Streak { of, declared: tiers, tiers: tiers.to_vec(), least: LEAST_COUNT.0 })
            }
        };
        Self {
            def,
            enabled: def.clip.enabled,
            pre_roll: def.clip.pre_roll,
            post_roll: def.clip.post_roll,
            counts_as: def.ancestors(events).map(|ancestor| ancestor.id).collect(),
            streak,
        }
    }
}

/// One game's rules, resolved (module doc, The rule table).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleTable {
    /// One target per declared kind in declared order.
    targets: Vec<Target>,
    /// A triggering event joins the open group of a fight up to this long after the group's
    /// first one (product: Policy; `bsp_policy`). 0 to 120 s and never above the replay
    /// buffer (our own top).
    pub fight_span: TimeSpan,
    /// ... or up to this long after its last one; the group ends once both have passed. 0 to
    /// 60 s (our own top).
    pub watch: TimeSpan,
    /// "Pause between clips": no new auto clip starts within this span after the last one
    /// ended. 0 to 10 min (our own top).
    pub cooldown: TimeSpan,
    /// "Auto clips per day": the game's auto clips stop for the day once those of today that
    /// the library holds reach it; clips the user deletes count no longer.
    pub daily_budget: ByteSize,
}

impl RuleTable {
    /// The table a game that declares `events` ships with (module doc, What ships).
    pub fn shipped(events: &[&'static EventDef]) -> Self {
        Self {
            targets: events.iter().map(|def| Target::shipped(def, events)).collect(),
            fight_span: FIGHT_SPAN,
            watch: WATCH,
            cooldown: TimeSpan::ZERO,
            daily_budget: DAILY_BUDGET,
        }
    }

    /// The targets: the declared kinds' in declared order.
    pub fn targets(&self) -> &[Target] {
        &self.targets
    }

    /// The target of the kind `id`; `None` for a kind the game does not declare.
    pub fn target(&self, id: &str) -> Option<&Target> {
        self.targets.iter().find(|target| target.def.id == id)
    }

    /// The target of the kind `id` to change.
    pub fn target_mut(&mut self, id: &str) -> Option<&mut Target> {
        self.targets.iter_mut().find(|target| target.def.id == id)
    }

    /// Every target to change, in the order of [`RuleTable::targets`].
    pub fn targets_mut(&mut self) -> &mut [Target] {
        &mut self.targets
    }

    /// Takes the grouping values of `source` and the values of every kind both tables hold
    /// (module doc, Changes). A streak takes the least count; its tiers follow only a source
    /// that declares tiers, each of its own being chosen when the source chose that count.
    fn take_from(&mut self, source: &Self) {
        self.fight_span = source.fight_span;
        self.watch = source.watch;
        self.cooldown = source.cooldown;
        self.daily_budget = source.daily_budget;
        for target in &mut self.targets {
            let Some(theirs) = source.target(target.def.id) else { continue };
            target.enabled = theirs.enabled;
            target.pre_roll = theirs.pre_roll;
            target.post_roll = theirs.post_roll;
            let (Some(streak), Some(their)) = (target.streak.as_mut(), &theirs.streak) else {
                continue;
            };
            streak.least = their.least;
            if !their.declared.is_empty() {
                let chosen = |tier: &u32| their.tiers.contains(tier);
                streak.tiers = streak.declared.iter().copied().filter(chosen).collect();
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "file::AutoClipFile")]
pub struct AutoClipSettings {
    /// Per game, what the user changed of its rules (module doc, What the file holds).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub games: BTreeMap<GameId, RuleChoices>,
    /// Games with auto clips off; every game with an integration is on by default. The only
    /// switch of auto clips: there is none for every game.
    pub disabled_games: Vec<GameId>,
    /// Whether the editor notes the user's verdict on an auto clip in its sidecar (DT-10): kept
    /// on a trimmed save, deleted on a delete. Off until the user opts in; the notes never leave
    /// the clips folder.
    pub verdict_labels: bool,
}

impl AutoClipSettings {
    /// The rule table of `game`, which declares the kinds `events` (module doc, The rule
    /// table).
    pub fn rules_for(&self, game: &GameId, events: &[&'static EventDef]) -> RuleTable {
        let mut table = RuleTable::shipped(events);
        if let Some(own) = self.games.get(game) {
            own.apply_to(&mut table);
        }
        table
    }

    /// The auto clips per day of `game`: its own choice, else the shipped value.
    pub fn daily_budget(&self, game: &GameId) -> ByteSize {
        self.games.get(game).and_then(|own| own.daily_budget).unwrap_or(DAILY_BUDGET)
    }

    /// Whether `game` has an entry: the user changed something of its rules.
    pub fn has_own_rules(&self, game: &GameId) -> bool {
        self.games.contains_key(game)
    }

    /// Changes the rules of `game`, which declares the kinds `events`: `change` gets the game's
    /// table, and what it changed there is stored (module doc, Changes).
    pub fn edit<T>(
        &mut self,
        game: &GameId,
        events: &[&'static EventDef],
        change: impl FnOnce(&mut RuleTable) -> T,
    ) -> T {
        let was = self.rules_for(game, events);
        let mut now = was.clone();
        let result = change(&mut now);
        let own = self.games.entry(game.clone()).or_default();
        own.take(&was, &now, &RuleTable::shipped(events));
        if own.is_empty() {
            self.games.remove(game);
        }
        result
    }

    /// "Copy rules from": the game `to` takes the rules of the game `from`, each named with
    /// the kinds it declares (module doc, Changes). The match modes are not rules of this set
    /// (`IntegrationSettings::games`), so they stay with their game.
    pub fn copy_rules(
        &mut self,
        from: (&GameId, &[&'static EventDef]),
        to: (&GameId, &[&'static EventDef]),
    ) {
        if from.0 != to.0 {
            let source = self.rules_for(from.0, from.1);
            self.edit(to.0, to.1, |table| table.take_from(&source));
        }
    }

    /// "Reset to defaults": `game` follows the shipped values again.
    pub fn reset_rules(&mut self, game: &GameId) {
        self.games.remove(game);
    }

    /// The settings with every stored value clamped into its range and without an entry that
    /// holds no choice; `span_top` is the fight span's top for a game, the replay buffer it
    /// runs with. A value that is not stored is the shipped one and is not clamped: the policy
    /// keeps every group within the replay buffer by itself (`bsp_policy`, The replay
    /// buffer serves the clip).
    pub(super) fn normalized(mut self, span_top: impl Fn(&GameId) -> TimeSpan) -> Self {
        self.games = std::mem::take(&mut self.games)
            .into_iter()
            .map(|(game, own)| {
                let top = span_top(&game);
                (game, own.normalized(top))
            })
            .filter(|(_, own)| !own.is_empty())
            .collect();
        self
    }
}

#[cfg(test)]
#[path = "auto_clips_tests.rs"]
mod tests;
