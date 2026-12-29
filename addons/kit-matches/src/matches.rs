//! The matches of a game: what is playing, what was played, and which clips are of which.
//!
//! - **Where a match lives.** The running one in `Live`, a finished one in short in `History` (a
//!   few hundred bytes each, for good) with its teams and kills in a value of its own, read only
//!   when its page is open. And on every clip of it ([`InMatch`]): the wall and the cards need
//!   nothing else.
//! - **Which match a clip is of.** The recorder writes what the game says into each clip it cuts.
//!   A clip from before that, or cut after the end, is of the match that ran during most of it.
//! - **Which run of the game it is played in.** The end of a run is told once its last clips are
//!   written. The user may have started the game again by then and play the next match, so a match
//!   keeps its run ([`RunId`]), and only what closes that one ends it.
//! - **How often.** A game reports every second. What the user would not see is not told on, so a
//!   wall of clips is not grouped anew each second: the length counts in minutes, and numbers
//!   such as the minions move with it.

use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::rc::Rc;

use backspin::contract::message::RunId;
use backspin::prelude::*;

use crate::MatchGame;
use crate::known::{
    Detail, InMatch, Kda, Kill, Match, MatchEnded, MatchStarted, Outcome, Part, Standing, Thing,
};
use crate::page::Looking;

/// How long after its end a clip of a match may still be cut (our own number).
const AFTER: Span = mins(1);
/// How far two readings of one match's start may lie apart.
const SAME_START: Span = mins(1);
/// How much earlier a history may say a match began than the game's clock: its loading screen.
const LOADING: Span = mins(5);
/// The longest recording that is looked at for a match in it.
const LONGEST: Span = mins(6 * 60);

/// The finished matches, the newest first.
#[data]
#[derive(Default)]
struct History {
    matches: Vec<Match>,
}

/// The match that runs.
#[data]
#[derive(Default)]
struct Live {
    of: Option<Match>,
    /// The run of the game it is played in, once Backspin knows it.
    run: Option<RunId>,
    detail: Detail,
}

/// The add-on's own pictures: which it has, by their names.
#[data]
#[derive(Default)]
struct Pictures {
    kept: BTreeSet<String>,
}

/// The matches of the game `G`: `inject::<Matches<Self>>()` in the add-on gives the one instance.
pub struct Matches<G> {
    history: Saved<History>,
    live: Saved<Live>,
    /// The running match to the second; `live` follows it when something shows.
    latest: RefCell<Option<(Match, Detail)>>,
    details: SavedMap<Detail>,
    pictures: Saved<Pictures>,
    /// Pictures that do not exist; asked for again after the next start.
    missing: RefCell<BTreeSet<String>>,
    is_fetching: Cell<bool>,
    pub(crate) look: Looking,
    game: PhantomData<G>,
}

impl<G> Default for Matches<G> {
    fn default() -> Self {
        Self {
            history: Saved::default(),
            live: Saved::default(),
            latest: RefCell::default(),
            details: SavedMap::default(),
            pictures: Saved::default(),
            missing: RefCell::default(),
            is_fetching: Cell::default(),
            look: Looking::default(),
            game: PhantomData,
        }
    }
}

impl<G: MatchGame> Matches<G> {
    /// The one instance of the add-on.
    pub fn own() -> Rc<Self> {
        inject()
    }

    // What the game says.

    /// What the game says of the match that runs. The match gets its id here, and keeps its start
    /// and the times of its kills as they were first seen: a pause moves what the game's clock
    /// would say of them. A match whose outcome is told is over with this.
    pub fn now(&self, mut seen: Match, mut detail: Detail) {
        let now = app::now();
        let running = self.running();
        let last = match &running {
            Some((of, _)) => Some(of.clone()),
            None => self.history.read(|history| history.matches.first().cloned()),
        };
        let last = last.filter(|last| G::goes_on(last, &seen, now - last.ended));
        if last.as_ref().is_some_and(|last| last.outcome.is_told()) {
            // The game still shows the end of a match that is over.
            return;
        }
        if last.is_none() && running.is_some() {
            self.gone();
        }
        let is_new = last.is_none();
        let known = match running {
            Some((_, known)) if !is_new => known.kills,
            _ => last.iter().find_map(|last| self.details.get(&last.id)).unwrap_or_default().kills,
        };
        (seen.id, seen.started) = match last {
            Some(last) => (last.id, last.started),
            None => (self.new_id(seen.started), seen.started),
        };
        let known_run = self.live.read(|live| live.run);
        // One that goes on after the game was started again is of the new run.
        let run = known_run
            .filter(|_| runs::<G>(known_run))
            .or_else(|| app::run_of(G::GAME).map(|run| run.id))
            .or(known_run);
        seen.ended = now;
        for kill in &mut detail.kills {
            let same = |own: &&Kill| own.clock == kill.clock && own.victim == kill.victim;
            kill.at = known.iter().find(same).map_or(kill.at, |own| own.at);
        }
        let has_new_kills = detail.kills.len() > known.len();

        if seen.outcome.is_told() {
            if is_new {
                publish(MatchStarted { game: G::GAME.to_owned(), run, of: seen.clone() });
            }
            return self.end(seen, detail, run);
        }
        seen.outcome = Outcome::Running;
        let shows = self.live.read(|live| live.of.as_ref().map(shown)) != Some(shown(&seen));
        if shows || has_new_kills || run != known_run {
            let cut = Some(Standing::of(&seen));
            recorder::now(&InMatch { of: seen.clone(), cut, kills: Vec::new() });
            self.live.set(Live { of: Some(seen.clone()), run, detail: detail.clone() });
        }
        if is_new {
            publish(MatchStarted { game: G::GAME.to_owned(), run, of: seen.clone() });
        }
        if has_new_kills {
            self.settle(&seen, &detail.kills, false);
        }
        self.latest.replace(Some((seen, detail)));
    }

    /// The game says nothing more: the match ended, or the user left it, and nobody said how.
    pub fn gone(&self) {
        if let Some((mut of, detail)) = self.running() {
            of.outcome = Outcome::Unknown;
            self.end(of, detail, self.live.read(|live| live.run));
        }
    }

    /// The match that runs, as far as the add-on was told.
    pub fn running(&self) -> Option<(Match, Detail)> {
        let latest = self.latest.borrow().clone();
        latest.or_else(|| {
            let Live { of, detail, .. } = self.live.get();
            Some((of?, detail))
        })
    }

    fn end(&self, of: Match, detail: Detail, run: Option<RunId>) {
        self.latest.take();
        self.live.set(Live::default());
        self.details.set(&of.id, &detail);
        self.history.update(|history| history.put(of.clone()));
        recorder::no_longer::<InMatch>();
        self.settle(&of, &detail.kills, true);
        publish(MatchEnded { game: G::GAME.to_owned(), run, of });
        self.get_pictures();
    }

    /// Finished matches another source told, such as the game's own history: each completes the
    /// one seen on this PC, or is new. Their clips are found and told.
    pub fn learned(&self, found: Vec<(Match, Detail)>) {
        let mut changed = Vec::new();
        self.history.update(|history| {
            for (mut of, mut detail) in found {
                let is_same = |own: &&Match| {
                    let earlier = own.started - of.started;
                    own.who == of.who && (Span(0) - SAME_START..=LOADING).contains(&earlier)
                };
                if let Some(own) = history.matches.iter().find(is_same) {
                    of = joined(own, of);
                    let known = self.details.get(&own.id).unwrap_or_default();
                    if !known.kills.is_empty() {
                        detail.kills = known.kills;
                    }
                    if detail.teams.is_empty() {
                        detail.teams = known.teams;
                    }
                    if *own == of {
                        continue;
                    }
                } else {
                    of.id = history.free_id(of.started);
                }
                self.details.set(&of.id, &detail);
                history.put(of.clone());
                changed.push((of, detail));
            }
        });
        for (of, detail) in changed {
            self.settle(&of, &detail.kills, true);
        }
        self.get_pictures();
    }

    fn new_id(&self, started: Time) -> String {
        self.history.read(|history| history.free_id(started))
    }

    // The clips.

    /// Writes the match on its clips. While it runs only a clip that misses it, or a kill, is
    /// written: the wall reads the running match itself.
    fn settle(&self, of: &Match, kills: &[Kill], is_over: bool) {
        let clips = clips::find().game(G::GAME);
        for clip in clips.since(of.started - LONGEST).until(of.ended + AFTER).all() {
            settle_clip(&clip, of, kills, is_over);
        }
    }

    /// A clip was saved, perhaps before its last kill was told or after the match's end.
    pub(crate) fn clip_saved(&self, ClipSaved(clip): ClipSaved) {
        if clip.game != G::GAME {
            return;
        }
        if let Some((of, detail)) = self.running()
            && is_of(&clip, &of)
        {
            return settle_clip(&clip, &of, &detail.kills, false);
        }
        let of = self
            .history
            .read(|history| history.matches.iter().take(5).find(|of| is_of(&clip, of)).cloned());
        if let Some(of) = of {
            let kills = self.details.get(&of.id).unwrap_or_default().kills;
            settle_clip(&clip, &of, &kills, true);
        }
    }

    pub(crate) fn game_ended(&self, GameEnded(run): GameEnded) {
        if run.game == G::GAME && !runs::<G>(self.live.read(|live| live.run)) {
            self.gone();
        }
    }

    // What the views read.

    /// The running match, while its game runs.
    pub fn playing(&self) -> Option<Match> {
        let (of, run) = self.live.read(|live| Some((live.of.clone()?, live.run)))?;
        (app::running_game().as_deref() == Some(G::GAME) && runs::<G>(run)).then_some(of)
    }

    /// Whether there is anything to look back at.
    pub(crate) fn has_matches(&self) -> bool {
        self.live.read(|live| live.of.is_some())
            || self.history.read(|history| !history.matches.is_empty())
    }

    /// Every match, the newest first.
    pub fn all(&self) -> Vec<Match> {
        let live = self.live.read(|live| live.of.clone()).map(|of| self.as_shown(of));
        let id = live.as_ref().map(|of| of.id.clone());
        self.history.read(|history| {
            // One that goes on after a pause stands in both.
            let over = history.matches.iter().filter(|of| Some(&of.id) != id.as_ref());
            live.into_iter().chain(over.cloned()).collect()
        })
    }

    /// What a clip knows of its match, with the match as it is known now.
    pub fn of_clip(&self, clip: &Clip) -> Option<InMatch> {
        let InMatch { of, cut, kills } = clip.fact()?;
        let live = self.live.read(|live| live.of.clone().filter(|live| live.id == of.id));
        let known = match live {
            Some(live) => Some(self.as_shown(live)),
            None => self.history.read(|history| history.find(&of).cloned()),
        };
        let mut of = known.unwrap_or(of);
        if of.outcome == Outcome::Running && self.playing().is_none() {
            of.outcome = Outcome::Unknown;
        }
        Some(InMatch { of, cut, kills })
    }

    /// A match its game no longer runs is not shown as running.
    fn as_shown(&self, of: Match) -> Match {
        let outcome = match of.outcome {
            Outcome::Running if self.playing().is_none() => Outcome::Unknown,
            outcome => outcome,
        };
        Match { outcome, ..of }
    }

    pub(crate) fn detail(&self, id: &str) -> Detail {
        let live = self.live.read(|live| match &live.of {
            Some(of) if of.id == id => Some(live.detail.clone()),
            _ => None,
        });
        live.or_else(|| self.details.get(id)).unwrap_or_default()
    }

    // The pictures.

    /// The picture of `thing`, or its letters while there is none.
    pub fn face(&self, thing: &Thing) -> Picture {
        self.picture(thing).unwrap_or_else(|| letters(&thing.name))
    }

    pub(crate) fn picture(&self, thing: &Thing) -> Option<Picture> {
        let has_it = self.pictures.read(|pictures| pictures.kept.contains(&thing.key));
        has_it.then(|| media::kept(&thing.key))
    }

    /// Fetches the pictures that are still missing, one after the other.
    pub fn get_pictures(&self) {
        if self.is_fetching.replace(true) {
            return;
        }
        spawn(async {
            let own = Self::own();
            let mut kept = BTreeSet::new();
            let result = own.fetch(&mut kept).await;
            if !kept.is_empty() {
                own.pictures.update(|pictures| pictures.kept.append(&mut kept));
            }
            own.is_fetching.set(false);
            // A picture is no reason to disturb anybody: its letters stand there.
            if let Err(error) = result {
                info(format!("Some pictures are still missing: {}", error.detail()));
            }
            Ok(())
        });
    }

    async fn fetch(&self, kept: &mut BTreeSet<String>) -> Result {
        let mut wanted: BTreeMap<String, Thing> = BTreeMap::new();
        let mut want = |thing: &Thing| {
            if !thing.key.is_empty() {
                wanted.entry(thing.key.clone()).or_insert_with(|| thing.clone());
            }
        };
        let all = self.all();
        for of in &all {
            std::iter::once(&of.who).chain(&of.items).for_each(&mut want);
        }
        let open = self.look.open.get();
        for id in all.first().map(|of| of.id.clone()).into_iter().chain(open) {
            let detail = self.detail(&id);
            let players = detail.teams.iter().flat_map(|team| &team.players);
            for one in players {
                std::iter::once(&one.who).chain(&one.items).for_each(&mut want);
            }
            for kill in &detail.kills {
                let fighters = kill.killer.iter().chain([&kill.victim]).chain(&kill.helpers);
                fighters.for_each(&mut want);
            }
        }
        self.pictures.read(|pictures| wanted.retain(|key, _| !pictures.kept.contains(key)));
        wanted.retain(|key, _| !self.missing.borrow().contains(key));
        let game = inject::<G>();
        for (key, thing) in wanted {
            match game.picture(&thing).await? {
                Some(data) => {
                    media::keep_picture(&key, data).await?;
                    kept.insert(key);
                }
                None => {
                    self.missing.borrow_mut().insert(key);
                }
            }
        }
        Ok(())
    }
}

impl History {
    fn put(&mut self, of: Match) {
        self.matches.retain(|own| own.id != of.id);
        let at = self.matches.partition_point(|own| own.started > of.started);
        self.matches.insert(at, of);
    }

    /// The match `of` as it is known here; asked for each group of a wall.
    fn find(&self, of: &Match) -> Option<&Match> {
        let at =
            self.matches.binary_search_by_key(&Reverse(of.started), |own| Reverse(own.started));
        let found = at.ok().and_then(|at| self.matches.get(at)).filter(|own| own.id == of.id);
        found.or_else(|| self.matches.iter().find(|own| own.id == of.id))
    }

    fn free_id(&self, started: Time) -> String {
        let is_free = |id: &str| self.matches.iter().all(|own| own.id != id);
        let mut id = started.0;
        while !is_free(&id.to_string()) {
            id += 1;
        }
        id.to_string()
    }
}

/// Whether this run of the game still runs; of one Backspin did not know, whether any does.
fn runs<G: MatchGame>(run: Option<RunId>) -> bool {
    let mut open = app::running_games().into_iter().filter(|own| own.game == G::GAME);
    open.any(|own| run.is_none_or(|run| run == own.id))
}

/// `of` without what moves every second.
fn shown(of: &Match) -> Match {
    let length = mins(of.length.millis() / 60_000);
    Match { ended: Time(0), length, stats: Vec::new(), ..of.clone() }
}

/// What this PC saw of a match and what was told of it later, the later word first.
fn joined(own: &Match, told: Match) -> Match {
    let or = |told: Vec<Thing>, own: &[Thing]| if told.is_empty() { own.to_vec() } else { told };
    Match {
        id: own.id.clone(),
        started: own.started,
        ended: own.ended.max(own.started + told.length),
        mode: if told.mode.is_empty() { own.mode.clone() } else { told.mode },
        outcome: if told.outcome.is_told() { told.outcome } else { own.outcome },
        rounds: told.rounds.or(own.rounds),
        items: or(told.items, &own.items),
        stats: if told.stats.is_empty() { own.stats.clone() } else { told.stats },
        ..told
    }
}

/// Whether `clip` is of the match `of`: by what stands on it, else by the time.
fn is_of(clip: &Clip, of: &Match) -> bool {
    if let Some(own) = clip.fact::<InMatch>() {
        return own.of.id == of.id;
    }
    // A video made from other clips was not played when it was made.
    if clip.origin == Origin::Export {
        return false;
    }
    let from = clip.created.max(of.started - SAME_START);
    let to = clip.ends().min(of.ended + AFTER);
    (to - from).millis() * 2 > clip.length.millis()
}

fn settle_clip(clip: &Clip, of: &Match, all: &[Kill], is_over: bool) {
    if !is_of(clip, of) {
        return;
    }
    let had = clip.fact::<InMatch>();
    let kills = match &had {
        Some(had) if clip.origin == Origin::Export => had.kills.clone(),
        _ => around(clip, all),
    };
    let is_same = had.as_ref().is_some_and(|had| {
        // While it runs, its numbers are read from the match and not from its clips.
        had.kills == kills && (!is_over || had.of == *of)
    });
    if !is_same {
        // How it stood at the cut is written once.
        let cut = match had {
            Some(had) => had.cut,
            None => standing(clip, of, all, is_over),
        };
        clip.set_fact(&InMatch { of: of.clone(), cut, kills });
    }
}

/// How the match stood when `clip` was cut, for one nobody told at that time: its last numbers
/// after its end, else what its kills count up to.
fn standing(clip: &Clip, of: &Match, kills: &[Kill], is_over: bool) -> Option<Standing> {
    if is_over && clip.ends() >= of.ended {
        return Some(Standing::of(of));
    }
    if kills.is_empty() {
        return None;
    }
    let count = |part: Part| {
        let own = kills.iter().filter(|kill| kill.part == part && kill.at <= clip.ends());
        u32::try_from(own.count()).unwrap_or(u32::MAX)
    };
    let kda = Kda::new(count(Part::Kill), count(Part::Death), count(Part::Assist));
    Some(Standing { kda, rounds: None, length: (clip.ends() - of.started).min(of.length) })
}

/// The kills `clip` shows, with those that led up to its first: the third of a run tells all
/// three.
fn around(clip: &Clip, kills: &[Kill]) -> Vec<Kill> {
    const SLACK: Span = secs(2);
    let window = clip.created - SLACK..=clip.ends() + SLACK;
    let is_in = |kill: &Kill| window.contains(&kill.at);
    let Some(first) = kills.iter().position(is_in) else { return Vec::new() };
    let last = kills.iter().rposition(is_in).unwrap_or(first);
    let nth = |kill: &Kill| if kill.part == Part::Kill { kill.nth } else { 0 };
    let shown = kills.get(first..=last).unwrap_or_default();
    let before = kills.get(..first).unwrap_or_default();
    let first = shown.iter().map(nth).find(|nth| *nth > 0).unwrap_or(1);
    let of_run = before.iter().rev().filter(|kill| nth(kill) > 0).take(usize::from(first) - 1);
    let mut found: Vec<Kill> = of_run.cloned().collect();
    found.reverse();
    found.extend(shown.iter().cloned());
    found
}
