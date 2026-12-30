//! Version 2 of the auto clip settings, as the step to version 3 reads it (`super::file`): per
//! game a full rule set ([`RuleSet`]), and a global one every game without an entry followed. No
//! code but that step and the files before version 2 uses these types; their kinds are the id
//! strings a file holds, never an event type of today.
//!
//! - **Fixed data.** [`SHIPPED`] and the grouping values of [`RuleSet::shipped`] are the rule set
//!   version 2 shipped with, and [`version_1_rules`] the one version 1 did. They describe those
//!   versions and never follow a later default: the step compares a file's values against
//!   them, so a change here would turn every old file's shipped values into choices.
//! - **The multi-kill** had one condition per way a game's kills group, and a rule set
//!   held both: the tiers 2K, 3K, 4K and Ace (five or more) for a round ([`Tiers`]), and the
//!   least kills of a fight (`fight_kills`).
//! - **Version 1** (before the per-game rules; no `multi_kill`): the global values were the
//!   rule set of every game, and a game's event switches (`game_events`) that game's
//!   own copy of them with its switches. The minimum of kills (`min_kills`) becomes
//!   both multi-kill conditions: with a minimum of N from 2 up, the kill and headshot targets
//!   go off and the Multi-kill target turns on with the tiers N to Ace for rounds and at least
//!   N kills for fights, which clips exactly the rounds and fights the minimum clipped; a
//!   minimum of 1 keeps the kill targets as they were ("every single kill").
//! - **Tiers alone** (`multi_kill` without `fight_kills`): a fight was a multi-kill when
//!   its kill count, five or more as Ace, was a chosen tier. The least kills of a fight become
//!   the lowest chosen tier ([`RuleSet::with_fight_kills`]). Tiers that run up to Ace, as every
//!   set the app chose itself does, clip exactly the fights they clipped. A set with a gap
//!   above its lowest tier (2K and 3K without 4K) keeps every fight it clipped and now clips
//!   the fights above the gap too, since a least count has no gap. With no tier chosen no fight
//!   and no round was a multi-kill, so the Multi-kill target goes off.
//! - **Targets added later** ([`LATER`]: One-tap, Highscore) get their shipped rule in every
//!   rule set of a file written before them; a file that has them keeps its own.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::event::ClipDefault;
use crate::game::GameId;
use crate::time::TimeSpan;
use crate::units::ByteSize;

/// The id of version 2's one streak: the kind its tiers and its least kills belong to.
pub(super) const MULTI_KILL: &str = "multi_kill";
/// Version 2 listed the clutch and no source sent one (`super::file`, The step from version 2).
pub(super) const CLUTCH: &str = "clutch";
const KILL: &str = "kill";
const HEADSHOT: &str = "headshot";

/// What one kind did in version 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub(super) struct Rule {
    pub(super) enabled: bool,
    pub(super) pre_roll: TimeSpan,
    pub(super) post_roll: TimeSpan,
}

impl Rule {
    /// The rule of a kind a rule set did not hold: off, with no seconds.
    pub(super) const MISSING: Self = Self::new(false, 0, 0);

    const fn new(enabled: bool, pre_secs: i64, post_secs: i64) -> Self {
        Self {
            enabled,
            pre_roll: TimeSpan::from_secs(pre_secs),
            post_roll: TimeSpan::from_secs(post_secs),
        }
    }
}

/// The rules version 2 shipped with, by id (module doc, Fixed data).
const SHIPPED: [(&str, Rule); 12] = [
    (KILL, Rule::new(false, 10, 3)),
    (HEADSHOT, Rule::new(false, 10, 3)),
    ("one_tap", Rule::new(false, 10, 3)),
    ("assist", Rule::new(false, 8, 3)),
    ("revive", Rule::new(false, 8, 3)),
    ("death", Rule::new(false, 10, 3)),
    (MULTI_KILL, Rule::new(true, 12, 4)),
    (CLUTCH, Rule::new(true, 30, 4)),
    ("round_win", Rule::new(false, 15, 4)),
    ("match_win", Rule::new(false, 20, 5)),
    ("highscore", Rule::new(true, 5, 6)),
    ("bookmark", Rule::new(false, 20, 5)),
];

/// The targets added after version 1 (module doc, Targets added later).
const LATER: [&str; 2] = ["one_tap", "highscore"];

/// The rules version 1 shipped with, before the multi-kill tiers (module doc, Fixed data).
fn version_1_rules() -> BTreeMap<String, Rule> {
    let rules = [
        (KILL, Rule::new(true, 10, 3)),
        (HEADSHOT, Rule::new(true, 10, 3)),
        (MULTI_KILL, Rule::new(true, 12, 4)),
        ("clutch", Rule::new(true, 30, 4)),
        ("assist", Rule::new(false, 8, 3)),
        ("revive", Rule::new(false, 8, 3)),
        ("death", Rule::new(false, 10, 3)),
        ("round_win", Rule::new(false, 15, 4)),
        ("match_win", Rule::new(false, 20, 5)),
        ("bookmark", Rule::new(false, 20, 5)),
    ];
    rules.into_iter().map(|(id, rule)| (id.to_owned(), rule)).collect()
}

/// The target the kind `id` shipped with in version 2, in the form a kind declares its own
/// (`EventDef::clip`); `None` for a kind version 2 did not know. The games' declarations are
/// held to it (`bsp-games`), so a game that follows them clips as it did under version 2's
/// shipped rule set and the step to version 3 changes no rule. `None` for the clutch, too: no
/// source sent one then, so its rule clipped nothing and holds nobody (`super::file`).
pub fn shipped_target(id: &str) -> Option<ClipDefault> {
    let (_, rule) = SHIPPED.iter().find(|(shipped, _)| *shipped == id && id != CLUTCH)?;
    Some(ClipDefault { enabled: rule.enabled, pre_roll: rule.pre_roll, post_roll: rule.post_roll })
}

/// The chosen multi-kill tiers of version 2: of the kill counts 2 to 5, five standing for five
/// or more. A file holds them as a list (`[3, 4, 5]`); a count outside 2 to 5 is ignored.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "Vec<u32>")]
pub(super) struct Tiers(Vec<u32>);

impl Tiers {
    const ALL: [u32; 4] = [2, 3, 4, 5];

    /// The tiers from `min` kills up to Ace; none above 5, all below 2.
    fn from_min(min: u32) -> Self {
        Self(Self::ALL.into_iter().filter(|tier| *tier >= min).collect())
    }

    /// The chosen counts, ascending.
    pub(super) fn counts(&self) -> &[u32] {
        &self.0
    }
}

impl From<Vec<u32>> for Tiers {
    fn from(counts: Vec<u32>) -> Self {
        Self(Self::ALL.into_iter().filter(|tier| counts.contains(tier)).collect())
    }
}

/// The grouping values of a rule set or of a file's global level, each as the file holds it.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Grouping {
    pub(super) fight_span: Option<TimeSpan>,
    pub(super) watch: Option<TimeSpan>,
    pub(super) cooldown: Option<TimeSpan>,
    pub(super) daily_budget: Option<ByteSize>,
}

impl Grouping {
    pub(super) fn is_empty(&self) -> bool {
        let spans = [self.fight_span, self.watch, self.cooldown];
        spans.iter().all(Option::is_none) && self.daily_budget.is_none()
    }

    /// `rules` with the values it holds.
    fn over(&self, rules: RuleSet) -> RuleSet {
        RuleSet {
            fight_span: self.fight_span.unwrap_or(rules.fight_span),
            watch: self.watch.unwrap_or(rules.watch),
            cooldown: self.cooldown.unwrap_or(rules.cooldown),
            daily_budget: self.daily_budget.unwrap_or(rules.daily_budget),
            ..rules
        }
    }
}

/// One game's full rule set in version 2 (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RuleSet {
    pub(super) rules: BTreeMap<String, Rule>,
    /// The tiers of the Multi-kill target in a game with rounds.
    pub(super) tiers: Tiers,
    /// The least kills that make a fight a multi-kill in a game without rounds.
    pub(super) fight_kills: u32,
    pub(super) fight_span: TimeSpan,
    pub(super) watch: TimeSpan,
    pub(super) cooldown: TimeSpan,
    pub(super) daily_budget: ByteSize,
}

impl RuleSet {
    /// The rule set version 2 shipped with (module doc, Fixed data).
    pub(super) fn shipped() -> Self {
        Self {
            rules: SHIPPED.into_iter().map(|(id, rule)| (id.to_owned(), rule)).collect(),
            tiers: Tiers::from_min(2),
            fight_kills: 2,
            fight_span: TimeSpan::from_secs(90),
            watch: TimeSpan::from_secs(30),
            cooldown: TimeSpan::ZERO,
            daily_budget: ByteSize::from_gib(100),
        }
    }

    /// The rule of `id`; a kind without an entry was off.
    pub(super) fn rule(&self, id: &str) -> Rule {
        self.rules.get(id).copied().unwrap_or(Rule::MISSING)
    }

    /// A game's entry of a version 2 file: a field it lacks took its shipped value, and its
    /// least kills of a fight the one its tiers stand for (module doc, Tiers alone).
    pub(super) fn of_entry(
        rules: Option<BTreeMap<String, Rule>>,
        tiers: Option<Tiers>,
        fight_kills: Option<u32>,
        grouping: &Grouping,
    ) -> Self {
        let shipped = Self::shipped();
        let own = Self {
            rules: rules.unwrap_or_else(|| shipped.rules.clone()),
            tiers: tiers.unwrap_or_else(|| shipped.tiers.clone()),
            ..shipped
        };
        grouping.over(own).with_fight_kills(fight_kills).with_later_targets()
    }

    /// The rule set with the shipped rule of each target it lacks of [`LATER`].
    fn with_later_targets(mut self) -> Self {
        for id in LATER {
            let shipped = SHIPPED.iter().find(|(shipped, _)| *shipped == id);
            if let Some((_, rule)) = shipped {
                self.rules.entry(id.to_owned()).or_insert(*rule);
            }
        }
        self
    }

    /// The rule set with the least kills of a fight a file `stored`, or the one its tiers stand
    /// for (module doc, Tiers alone).
    fn with_fight_kills(mut self, stored: Option<u32>) -> Self {
        match stored.or_else(|| self.tiers.counts().first().copied()) {
            Some(kills) => self.fight_kills = kills,
            None => {
                if let Some(rule) = self.rules.get_mut(MULTI_KILL) {
                    rule.enabled = false;
                }
            }
        }
        self
    }

    /// Version 1's `rules` and `min_kills` as a rule set of version 2 (module doc, Version 1),
    /// with the shipped grouping values.
    fn from_version_1(mut rules: BTreeMap<String, Rule>, min_kills: u32) -> Self {
        let min_kills = min_kills.clamp(1, 5);
        if min_kills >= 2 {
            let mut take =
                |id| rules.get_mut(id).map(|rule| std::mem::replace(&mut rule.enabled, false));
            let kills = take(KILL).unwrap_or(false);
            let headshots = take(HEADSHOT).unwrap_or(false);
            let multi = rules.entry(MULTI_KILL.to_owned()).or_insert(Rule::new(false, 12, 4));
            multi.enabled |= kills || headshots;
        }
        Self {
            rules,
            tiers: Tiers::from_min(min_kills.max(2)),
            fight_kills: min_kills.max(2),
            ..Self::shipped()
        }
    }
}

/// The global level of a file older than version 3, each field as the file holds it. A field
/// the shapes tell apart is an `Option`: version 1 has no `multi_kill`, the tiers alone no
/// `fight_kills`.
#[derive(Default)]
pub(super) struct Globals {
    pub(super) rules: Option<BTreeMap<String, Rule>>,
    pub(super) multi_kill: Option<Tiers>,
    pub(super) fight_kills: Option<u32>,
    pub(super) min_kills: Option<u32>,
    pub(super) game_events: Option<BTreeMap<GameId, BTreeMap<String, bool>>>,
    pub(super) grouping: Grouping,
}

impl Globals {
    /// Whether the file holds a key of the global level: one version 3 never writes.
    pub(super) fn is_empty(&self) -> bool {
        self.rules.is_none()
            && self.multi_kill.is_none()
            && self.fight_kills.is_none()
            && self.min_kills.is_none()
            && self.game_events.is_none()
            && self.grouping.is_empty()
    }

    /// The rule set every game without an entry followed, and the games' own. `entries` are
    /// the game entries of the file, each a full rule set of version 2. A version 1 file has
    /// none and gives a game its own rule set by its switches (module doc, Version 1); where a
    /// file mixed by hand holds both for one game, or entries without a global level, the
    /// entry is that game's rule set.
    pub(super) fn rule_sets(
        self,
        entries: BTreeMap<GameId, RuleSet>,
    ) -> (RuleSet, BTreeMap<GameId, RuleSet>) {
        let Self { rules, multi_kill, fight_kills, min_kills, game_events, grouping } = self;
        let Some(tiers) = multi_kill else {
            let rules = rules.unwrap_or_else(version_1_rules);
            let min_kills = min_kills.unwrap_or(2);
            let of = |rules| grouping.over(RuleSet::from_version_1(rules, min_kills));
            let games = game_events.unwrap_or_default().into_iter().map(|(game, switches)| {
                let mut own = rules.clone();
                for (id, on) in switches {
                    own.entry(id).or_insert(Rule::MISSING).enabled = on;
                }
                (game, of(own).with_later_targets())
            });
            let mut games: BTreeMap<GameId, RuleSet> = games.collect();
            games.extend(entries);
            return (of(rules).with_later_targets(), games);
        };
        let defaults = RuleSet::of_entry(rules, Some(tiers), fight_kills, &grouping);
        (defaults, entries)
    }
}
