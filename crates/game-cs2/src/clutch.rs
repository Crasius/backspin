//! Clutches (pure): the player is their side's last one alive, and the side wins the round.
//!
//! Counter-Strike 2 tells a player no count of who is alive (`docs/games.md`, Counter-Strike 2),
//! so two sources meet here. The payloads say everything that is stated: the round and how it was
//! decided, the player's side, health and kills. The picture says the one thing that is not: the
//! two numbers of living players the game prints beside the clock, the Counter-Terrorists' always
//! on the left (`bsp_detect::counts`).
//!
//! - **The last one** ([`ClutchWatch::seen`]): the number of the player's side falls to 1 while
//!   they live, with an enemy alive. 1v1 is one, too. Whoever left the match is not alive.
//! - **Out.** Once the player died or watches somebody else in a round that is played, they are
//!   not its last one alive any more, also not in a bot they take over.
//! - **A clutch** ([`ClutchWatch::won`]): their side wins, and as the last one they defused the
//!   bomb or made a kill. Only the last one alive can defuse it. A round that is won because the
//!   time ran out or the enemies gave up is none, nor is one the bomb's explosion wins without a
//!   kill. A player who died as the last one has it only when their last kill came with their
//!   death and ended the round.
//! - **Against how many** is the number of the other side at that moment. It is said only when
//!   the pictures leave no doubt: when the player's number was read again and again up to its
//!   fall, or the other side's stood still meanwhile. Otherwise the clutch goes without a number:
//!   a wrong "1v3" is worse than none.
//! - **Its time** is the round's decision, its lead the time since the player was the last one
//!   ([`LONGEST`] at most), so its clip shows the whole of it.
//! - **A number that comes late**, after the payload that decides the round, still counts when
//!   its frame was before: the picture is read a few ticks after it was shown.
//! - **The log** has a line per decided round ([`ClutchWatch::verdict`]): the numbers as last
//!   read, whether the player was the last one, and what came of it. So a clutch that was missed
//!   or is none can be traced without a picture.

use bsp_model::detect::{Count, Counts};
use bsp_model::event::{Event, EventSource};
use bsp_model::time::{TimeSpan, Timestamp};
use serde::{Deserialize, Serialize};

use crate::events::CLUTCH;
use crate::payload::Team;

/// Two deaths this close are one moment: a trade, or a kill that comes with the player's death.
const TRADE: TimeSpan = TimeSpan::from_millis(150);
/// The longest a number may have gone unread for its fall to be sure in time.
const GAP: TimeSpan = TimeSpan::from_millis(500);
/// The longest lead: our own bound, about what a bomb site holds out.
const LONGEST: TimeSpan = TimeSpan::from_secs(90);
/// More kills than this in a round only a malformed payload has.
const MAX_KILLS: usize = 32;

/// What a round has shown of a clutch so far (module doc).
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ClutchWatch {
    last: Option<LastOne>,
    /// The player's side's number as it was last told, for the log, and the other side's.
    own: Option<u8>,
    enemies: Option<u8>,
    /// The player's kills of the round.
    kills: Vec<Timestamp>,
    /// When the player died in it, or first watched somebody else.
    out: Option<Timestamp>,
    won: Option<Won>,
    is_told: bool,
}

/// The player is their side's last one alive.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct LastOne {
    since: Timestamp,
    /// `None` when the pictures leave a doubt (module doc, Against how many).
    against: Option<u8>,
}

/// How the player's side won the round.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Won {
    at: Timestamp,
    bomb: Bomb,
}

/// What became of the bomb in a round that is decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bomb {
    Defused,
    Exploded,
    /// Not planted, or still ticking.
    Neither,
}

impl ClutchWatch {
    /// The player made a kill at `at`.
    pub fn kill(&mut self, at: Timestamp) {
        if self.kills.len() < MAX_KILLS {
            self.kills.push(at);
        }
    }

    /// The player is not alive in the round at `at`.
    pub fn out(&mut self, at: Timestamp) {
        self.out.get_or_insert(at);
    }

    /// Whether the player still can be the last one alive: the picture is worth a look.
    pub const fn is_open(&self) -> bool {
        self.out.is_none() && self.won.is_none()
    }

    /// The player's side won the round at `at`; the clutch, when it was one.
    pub fn won(&mut self, at: Timestamp, bomb: Bomb) -> Option<Event> {
        self.won = Some(Won { at, bomb });
        self.clutch()
    }

    /// The numbers of the living, the player on `side`; the clutch, when the round is won already
    /// (module doc, A number that comes late).
    pub fn seen(&mut self, counts: &Counts, side: Team) -> Option<Event> {
        let (own, enemy) = match side {
            Team::CounterTerrorists => (counts.left, counts.right),
            Team::Terrorists => (counts.right, counts.left),
            Team::Other => return None,
        };
        self.own = Some(own.value);
        let before = self.enemies.replace(enemy.value);
        let is_alive = self.out.is_none_or(|out| out > own.since);
        if own.value != 1 {
            // Nobody comes back in a round: a 1 before a higher number was none.
            self.last = None;
        } else if self.last.is_none() && is_alive {
            // An enemy who fell after the player was left alone was there at that moment.
            let was_there = enemy.value > 0 || enemy.since > own.since;
            let against = against(own, enemy, before).filter(|against| *against > 0);
            self.last = was_there.then_some(LastOne { since: own.since, against });
        }
        self.clutch()
    }

    /// What the round decided at `at` came to, for the log (module doc).
    pub fn verdict(&self, at: Timestamp) -> String {
        let (Some(own), Some(enemies)) = (self.own, self.enemies) else {
            return "no number of living players read".to_owned();
        };
        let alone = self.last.map_or_else(
            || "never the last one alive".to_owned(),
            |last| {
                let against = last.against.map_or("?".to_owned(), |against| against.to_string());
                let kills = self.kills.iter().filter(|kill| **kill >= last.since).count();
                let alone_s = at.since(last.since).as_secs_f64();
                format!("the last one for {alone_s:.1} s against {against} (kills since: {kills})")
            },
        );
        let clutch = if self.is_told { "a clutch" } else { "no clutch" };
        format!("living last read as {own} to {enemies}, {alone}: {clutch}")
    }

    /// The clutch, once (module doc).
    fn clutch(&mut self) -> Option<Event> {
        let (last, won) = (self.last?, self.won?);
        if self.is_told || last.since >= won.at {
            return None;
        }
        let decided = last.since..=won.at;
        let kill = self.kills.iter().copied().filter(|kill| decided.contains(kill)).max();
        let is_decisive = match self.out {
            None => won.bomb == Bomb::Defused || kill.is_some(),
            Some(out) => won.bomb == Bomb::Neither && kill.is_some_and(|kill| kill >= out - TRADE),
        };
        if !is_decisive {
            return None;
        }
        self.is_told = true;
        let clutch = Event::new(&CLUTCH, won.at, EventSource::GameApi);
        let clutch = clutch.after(won.at.since(last.since).min(LONGEST));
        Some(Event { value: last.against.map_or(0, u32::from), ..clutch })
    }
}

/// The other side's number at the moment the player's side fell to one; `before` is the one told
/// before it. `None` when the pictures leave a doubt (module doc, Against how many).
fn against(own: Count, enemy: Count, before: Option<u8>) -> Option<u8> {
    let read = own.before?;
    let is_timed = own.since.since(read) <= GAP;
    if enemy.since <= own.since + TRADE {
        (is_timed || enemy.since <= read).then_some(enemy.value)
    } else {
        // It fell since; what it was then counts when it was read then.
        before.filter(|_| is_timed && enemy.before.is_some_and(|read| read >= own.since))
    }
}
