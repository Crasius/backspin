//! What the add-ons say is true of the running games ([`Known`]), so a clip carries what was true at
//! its cut and not what is true when its file is finished.
//!
//! - **A step** is what one turn of an add-on said, applied as one. A step that changes nothing is
//!   no step.
//! - **Whose clips.** What the add-on of a game says goes into that game's clips; what any other
//!   add-on says goes into every clip.
//! - **Which step a clip takes** ([`Known::of_event`], [`Known::at`]): an auto clip the one its
//!   last event came in, so a kill at 5/2/3 says 5/2/3 although the clip is cut seconds later; a
//!   manual one the last before the key; a recording the last before its end. The step an event came
//!   in is told by its number ([`Known::reads`]): the next one may be known already when the event
//!   is taken.
//! - **Nothing known means nothing said.** What was known at a time before everything held is
//!   forgotten, and no later value stands in for it.
//! - **The end.** A game that ended takes what its add-on said along, as its facets
//!   (`super::facets`): its next run starts without the last match. An add-on that stopped takes
//!   everything it said along.
//! - **Bounds** (our own): the last [`STEPS`] steps and the last [`EVENTS`] events, which share
//!   their facts; [`MOST_FACTS`] facts of at most [`MOST_BYTES`] each, one more is logged and left
//!   out. Only the control thread writes and reads it, and it is empty while no add-on says
//!   anything.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bsp_model::event::Event;
use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

/// The steps held: a source says something new a few times a second at most, and a manual clip
/// looks back by the time a key press takes to arrive.
const STEPS: usize = 64;
/// The events held: more than the longest clip has.
const EVENTS: usize = 256;
const MOST_FACTS: usize = 256;
/// A match with its players is a few kilobytes.
const MOST_BYTES: usize = 64 * 1024;

/// The facts of a clip as its sidecar keeps them (`bsp_model::clip::Sidecar::ext`).
pub(crate) type Ext = BTreeMap<String, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Fact {
    /// The games whose clips take it; every game's without one.
    games: Arc<[GameId]>,
    /// Base64, as the sidecar has it.
    value: Arc<str>,
}

/// The facts of one step by `<add-on>/<name>`.
type Facts = Arc<BTreeMap<String, Fact>>;

/// What was known from a message of the host on, up to the next one that changed it.
#[derive(Clone, Debug)]
struct Step {
    number: u64,
    at: Timestamp,
    facts: Facts,
}

/// What is known and was known lately (module doc).
#[derive(Debug, Default)]
pub(crate) struct Known {
    now: Facts,
    steps: VecDeque<Step>,
    events: VecDeque<(GameId, Event, Facts)>,
    /// The number of the last message of the host.
    last: u64,
    /// The step the events taken now came in.
    reads: Option<u64>,
}

impl Known {
    /// Step `number` of `addon`, which brings `games`, at `at`: each fact with its new value, an
    /// empty one takes it away.
    pub(crate) fn step(
        &mut self,
        (number, at): (u64, Timestamp),
        (addon, games): (&str, &[GameId]),
        said: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) {
        self.last = number;
        let mut next = (*self.now).clone();
        let games: Arc<[GameId]> = games.into();
        for (name, value) in said {
            let name = format!("{addon}/{name}");
            if value.is_empty() {
                next.remove(&name);
            } else if value.len() > MOST_BYTES
                || (next.len() >= MOST_FACTS && !next.contains_key(&name))
            {
                tracing::warn!("`{name}` is too much to keep in a clip: {} bytes", value.len());
            } else {
                let value = STANDARD.encode(value).into();
                next.insert(name, Fact { games: Arc::clone(&games), value });
            }
        }
        self.take(at, next);
    }

    /// The add-ons that are `gone` stopped at `at`, by message `number`.
    pub(crate) fn silent(&mut self, (number, at): (u64, Timestamp), gone: impl Fn(&str) -> bool) {
        self.last = number;
        self.keep(at, |name, _| !name.split('/').next().is_some_and(&gone));
    }

    /// The run of `game` ended at `at`.
    pub(crate) fn ended(&mut self, at: Timestamp, game: &GameId) {
        self.keep(at, |_, fact| !fact.games.contains(game));
    }

    fn keep(&mut self, at: Timestamp, stays: impl Fn(&str, &Fact) -> bool) {
        let mut next = (*self.now).clone();
        next.retain(|name, fact| stays(name, fact));
        self.take(at, next);
    }

    fn take(&mut self, at: Timestamp, next: BTreeMap<String, Fact>) {
        if next == *self.now {
            return;
        }
        self.now = Arc::new(next);
        let step = Step { number: self.last, at, facts: Arc::clone(&self.now) };
        bounded(&mut self.steps, step, STEPS);
    }

    /// The events taken from now on came in step `number`; `None` ends it.
    pub(crate) const fn reads(&mut self, number: Option<u64>) {
        self.reads = number;
    }

    /// An event of `game` was taken: the clip it triggers says what was known in its step, and what
    /// is known now when it came in none.
    pub(crate) fn saw(&mut self, game: &GameId, event: Event) {
        let facts = match self.reads {
            Some(number) if number < self.last => {
                let step = self.steps.iter().rev().find(|step| step.number <= number);
                step.map(|step| Arc::clone(&step.facts)).unwrap_or_default()
            }
            _ => Arc::clone(&self.now),
        };
        bounded(&mut self.events, (game.clone(), event, facts), EVENTS);
    }

    /// What a clip of `game` says whose last event is `event`.
    pub(crate) fn of_event(&self, game: &GameId, event: &Event) -> Ext {
        let taken = |held: &&(GameId, Event, Facts)| {
            held.0 == *game && held.1.time == event.time && held.1.kind == event.kind
        };
        match self.events.iter().rev().find(taken) {
            Some((_, _, facts)) => of_game(facts, game),
            None => self.at(game, event.time),
        }
    }

    /// What was true for `game` at `at`.
    pub(crate) fn at(&self, game: &GameId, at: Timestamp) -> Ext {
        let step = self.steps.iter().rev().find(|step| step.at <= at);
        step.map(|step| of_game(&step.facts, game)).unwrap_or_default()
    }

    /// What is true for `game` now.
    pub(crate) fn now(&self, game: &GameId) -> Ext {
        of_game(&self.now, game)
    }
}

fn of_game(facts: &Facts, game: &GameId) -> Ext {
    let is_its = |fact: &Fact| fact.games.is_empty() || fact.games.contains(game);
    let own = facts.iter().filter(|(_, fact)| is_its(fact));
    own.map(|(name, fact)| (name.clone(), (*fact.value).to_owned())).collect()
}

fn bounded<T>(held: &mut VecDeque<T>, new: T, most: usize) {
    if held.len() >= most {
        held.pop_front();
    }
    held.push_back(new);
}

#[cfg(test)]
mod tests {
    use bsp_model::event::{BOOKMARK, EventSource};

    use super::*;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_hns(second * bsp_model::time::HNS_PER_SEC)
    }

    fn said(name: &str, value: &str) -> [(String, Vec<u8>); 1] {
        [(name.to_owned(), value.as_bytes().to_vec())]
    }

    fn read(ext: &Ext, name: &str) -> Option<String> {
        let bytes = STANDARD.decode(ext.get(name)?).unwrap();
        Some(String::from_utf8(bytes).unwrap())
    }

    /// A kill at 5/2/3 says 5/2/3, a key says what was true when it was pressed, and a later step
    /// changes neither.
    #[test]
    fn a_clip_says_what_was_true_at_its_event_or_its_key() {
        let (league, mut known) = (GameId::new("league-of-legends"), Known::default());
        let own = ("league", std::slice::from_ref(&league));
        let kill = Event::new(&BOOKMARK, at(9), EventSource::GameApi);
        known.step((1, at(10)), own, said("score", "5/2/3"));
        known.saw(&league, kill);
        known.step((2, at(12)), own, said("score", "5/3/3"));

        assert_eq!(read(&known.of_event(&league, &kill), "league/score").unwrap(), "5/2/3");
        assert_eq!(read(&known.at(&league, at(11)), "league/score").unwrap(), "5/2/3");
        assert_eq!(read(&known.at(&league, at(12)), "league/score").unwrap(), "5/3/3");
        assert!(known.at(&league, at(5)).is_empty(), "nothing was said yet");
    }

    /// A game's facts are its own clips'; they end with its run, those of an add-on with it.
    #[test]
    fn facts_go_into_their_games_clips_and_end_with_the_run_or_the_add_on() {
        let (league, cs2) = (GameId::new("league-of-legends"), GameId::new("cs2"));
        let mut known = Known::default();
        known.step((1, at(1)), ("league", std::slice::from_ref(&league)), said("match", "ranked"));
        known.step((2, at(2)), ("heart-rate", &[]), said("pulse", "140"));
        let names = |ext: Ext| ext.into_keys().collect::<Vec<_>>();
        assert_eq!(names(known.now(&league)), ["heart-rate/pulse", "league/match"]);
        assert_eq!(names(known.now(&cs2)), ["heart-rate/pulse"]);

        known.ended(at(3), &league);
        assert_eq!(names(known.now(&league)), ["heart-rate/pulse"]);
        assert_eq!(names(known.at(&league, at(2))).len(), 2, "a clip of before keeps it");
        known.silent((3, at(4)), |addon| addon == "heart-rate");
        assert!(known.now(&league).is_empty());
    }

    /// An event is taken after the next step is known: it says what was true in its own, also when
    /// that was nothing, and also after many more.
    #[test]
    fn an_event_says_what_was_true_in_its_own_step() {
        let (game, mut known) = (GameId::new("cs2"), Known::default());
        let event = |second| Event::new(&BOOKMARK, at(second), EventSource::GameApi);
        let taken = |known: &mut Known, number, second| {
            known.reads(Some(number));
            known.saw(&game, event(second));
            known.reads(None);
        };
        known.step((2, at(2)), ("a", &[]), said("n", "one"));
        known.step((3, at(3)), ("a", &[]), said("n", "two"));
        taken(&mut known, 1, 1);
        taken(&mut known, 2, 2);
        taken(&mut known, 3, 3);
        for number in 4..100 {
            known.step((number, at(4)), ("a", &[]), said("n", &number.to_string()));
        }
        let says = |second| read(&known.of_event(&game, &event(second)), "a/n");
        assert_eq!([says(1), says(2), says(3)], [None, Some("one".into()), Some("two".into())]);
    }

    /// The bounds hold, what says nothing new takes no slot, and what is too large stays out.
    #[test]
    fn it_holds_the_last_steps_and_nothing_too_large() {
        let (game, mut known) = (GameId::new("cs2"), Known::default());
        for (number, second) in (1..).zip(0..200) {
            known.step((number, at(second)), ("a", &[]), said("n", &second.to_string()));
            known.step((number, at(second)), ("a", &[]), said("n", &second.to_string()));
            known.saw(&game, Event::new(&BOOKMARK, at(second), EventSource::GameApi));
        }
        assert_eq!((known.steps.len(), known.events.len()), (STEPS, 200));
        assert_eq!(read(&known.at(&game, at(199)), "a/n").unwrap(), "199");
        assert!(known.at(&game, at(1)).is_empty(), "forgotten, and no later value stands in");
        known.step((201, at(300)), ("a", &[]), said("large", &"x".repeat(MOST_BYTES + 1)));
        assert!(!known.now(&game).contains_key("a/large"));
        known.step((202, at(301)), ("a", &[]), said("n", ""));
        assert!(known.now(&game).is_empty(), "an empty value takes it away");
    }
}
