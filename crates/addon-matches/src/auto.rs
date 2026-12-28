//! What the add-on does by itself, each only while its switch is on ([`crate::prefs`]): reading
//! Counter-Strike 2's score, following Deadlock, recording whole matches, and tagging and the videos of a match once
//! it is over.

use std::sync::PoisonError;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use bsp_ipc::default_pipe_name;
use bsp_model::time::{Clock, QpcClock, TimeSpan};

use crate::cs2::{self, Report};
use crate::deadlock;
use crate::jobs::Work;
use crate::page::Ask;
use crate::prefs::{self, Prefs};
use crate::preview;
use crate::told::Known;
use crate::{Desk, Mail, clips, discord, montage, now, tagging};

/// How long after a match its last clips may still be written, in milliseconds (our own).
const SETTLES: i64 = 60_000;
/// How long the game may post nothing before its match counts as left, in milliseconds: it posts
/// every 30 s at least.
const SILENT: i64 = 90_000;
/// How long the video of a Deadlock match waits for its summary, in milliseconds (our own).
const TELLS: i64 = 15 * 60_000;
/// How long the program's end waits for the recorder to stop (our own).
const STOPS: TimeSpan = TimeSpan::from_secs(3);

impl Desk {
    /// Whether a match of any game runs.
    pub fn is_playing(&self) -> bool {
        self.in_match || self.known.cs2.is_running() || self.known.deadlock.is_running()
    }

    /// Takes the user's switches from the page.
    pub fn on_ask(&mut self, ask: Ask) {
        let done = match ask {
            Ask::Switch(prefs) => {
                let old = std::mem::replace(&mut self.prefs, prefs);
                self.is_untagged |= prefs.tags && (!old.tags || prefs.tag != old.tag);
                self.apply();
                if prefs.library != old.library {
                    self.push();
                }
                prefs::write(&self.folder, prefs)
            }
            Ask::Channel(address) => discord::keep(&address),
            Ask::ForgetChannel => discord::forget(),
        };
        if let Err(error) = done {
            tracing::warn!("A setting was not kept: {error}");
        }
        self.show_page();
    }

    /// Does what the switches say now.
    pub fn apply(&mut self) {
        let folder = self.known.cs2.folder().to_owned();
        if !self.prefs.cs2 {
            self.feed = None;
            self.cs2_problem = None;
            if let Err(error) = cs2::feed::remove(&folder) {
                tracing::warn!("Counter-Strike 2's file was not removed: {error}");
            }
            self.keep(|known| known.cs2.close());
        } else if self.feed.is_none() {
            let post = self.post.clone();
            let sink = move |report| drop(post.send(Mail::Cs2(Box::new(report))));
            match cs2::feed::open(&folder, sink) {
                Ok(feed) => (self.feed, self.cs2_problem) = (Some(feed), None),
                Err(problem) => {
                    tracing::warn!("{}", problem.source());
                    self.cs2_problem = Some(problem);
                }
            }
            let fetched = cs2::feed::config_dir().map(|dir| cs2::emblems::fetch(&folder, &dir));
            if let Some(Err(error)) = fetched {
                tracing::warn!("The sides' emblems were not copied: {error}");
            }
        }
        self.deadlock.switch(self.prefs.deadlock);
        if !self.prefs.deadlock {
            self.known.deadlock.close();
        }
        self.record();
    }

    /// Finds the plays the page's preview shows.
    pub fn show_sample(&mut self) {
        self.clips = clips::scan(&self.paths);
        let samples = preview::samples(&self.clips, &self.known).into();
        self.page.lock().unwrap_or_else(PoisonError::into_inner).samples = samples;
    }

    /// Brings the page's model up to date.
    pub fn show_page(&self) {
        let mut shown = self.page.lock().unwrap_or_else(PoisonError::into_inner);
        shown.prefs = self.prefs;
        shown.has_channel = discord::is_set();
        shown.cs2_problem.clone_from(&self.cs2_problem);
        shown.deadlock_problem.clone_from(&self.deadlock.problem);
    }

    pub fn on_cs2(&mut self, report: &Report) {
        let was_playing = self.known.cs2.is_running();
        self.keep(|known| known.cs2.see(report, now()));
        self.turned(cs2::GAME.id, was_playing, self.known.cs2.is_running());
    }

    /// When the last match of `game` was over. Counter-Strike 2's is noticed late when the game
    /// just closed, Deadlock's at the next look.
    fn ended(&self, game: &str) -> i64 {
        let last = match game {
            _ if game == cs2::GAME.id => self.known.cs2.last_ended(),
            _ if game == deadlock::GAME.id => self.known.deadlock.last_ended(),
            _ => None,
        };
        last.unwrap_or_else(now)
    }

    /// A match of `game` ran before and runs now, as said: at its start and its end there is
    /// something to do.
    pub fn turned(&mut self, game: &'static str, was_playing: bool, is_playing: bool) {
        if was_playing == is_playing {
            return;
        }
        if !is_playing {
            self.over.push((game, self.ended(game)));
        }
        self.is_untagged |= !is_playing;
        self.record();
        if !is_playing {
            self.push();
        }
    }

    /// Records while a match runs and the user wants it.
    fn record(&mut self) {
        let is_wanted = self.prefs.records(self.in_match, self.known.cs2.is_running());
        let post = self.post.clone();
        match default_pipe_name() {
            Ok(pipe) => self.whole.want(is_wanted, &pipe, move |heard| {
                drop(post.send(Mail::Recorder(heard)));
            }),
            Err(error) => tracing::warn!("The recorder's pipe has no name: {error}"),
        }
    }

    /// Stops a recording the add-on started, before the program ends: nobody else would. Waits
    /// [`STOPS`] at most for the recorder's answer.
    pub fn stop_recording(&mut self, mail: &Receiver<Mail>) {
        if !self.whole.is_busy() {
            return;
        }
        self.prefs.whole = false;
        self.record();
        let until = QpcClock.now() + STOPS;
        while self.whole.is_busy() {
            let left = u64::try_from((until - QpcClock.now()).as_millis()).unwrap_or(0);
            match mail.recv_timeout(Duration::from_millis(left)) {
                Ok(Mail::Recorder(heard)) => self.whole.hear(&heard),
                Ok(_) => {}
                Err(_) => {
                    tracing::warn!("The recorder did not say that the recording stopped.");
                    return;
                }
            }
        }
    }

    /// Between matches: tags the clips and makes the last match's video, once its clips are
    /// written.
    pub fn settle(&mut self) {
        if self.known.cs2.is_silent(now(), SILENT) {
            self.keep(|known| known.cs2.close());
            self.turned(cs2::GAME.id, true, false);
        }
        // A recorder that was not there yet, or went away.
        self.record();
        let is_settled = |(_, at): &(&str, i64)| now() - at >= SETTLES;
        let is_settled = self.over.iter().all(is_settled);
        if self.is_playing() || !is_settled {
            return;
        }
        let Prefs { tags, tag, highlights, fewest, cut, play, .. } = self.prefs;
        if std::mem::take(&mut self.is_untagged) && tags {
            self.clips = clips::scan(&self.paths);
            match tagging::tag(&self.folder, &self.clips, &self.known, tag) {
                Ok(tagged) => self.changed(&tagged, None),
                Err(error) => tracing::warn!("The clips were not tagged: {error}"),
            }
        }
        if self.working.is_some() {
            return;
        }
        if !(highlights || play) {
            self.over.clear();
        }
        // One a round: the next waits until this one's video is made.
        if self.waiting.is_empty()
            && let Some(id) = self.next_told()
        {
            self.clips = clips::scan(&self.paths);
            let (clips, known) = (&self.clips, &self.known);
            // The last one is made first.
            let play = play.then(|| clips::play(&id, clips, known)).flatten();
            let highlights = highlights.then(|| clips::highlights(&id, clips, known, &cut));
            let is_worth = |work: &Work| match work {
                Work::Highlights { sources, .. } => montage::kills(sources) >= fewest as usize,
                _ => true,
            };
            let highlights = highlights.flatten().filter(is_worth);
            self.waiting.extend([highlights, play].into_iter().flatten());
        }
        if let Some(work) = self.waiting.pop()
            && let Err(error) = self.start(None, work)
        {
            tracing::warn!("{error}");
        }
    }

    /// Takes the next match that is over; one of Deadlock waits for its summary, and holds up none.
    fn next_told(&mut self) -> Option<String> {
        let games = &self.known.deadlock;
        let is_untold = |(game, at): &(&str, i64)| {
            self.prefs.deadlock && *game == deadlock::GAME.id && games.is_open(*at, now(), TELLS)
        };
        let over = std::mem::take(&mut self.over);
        let (untold, mut told): (Vec<_>, Vec<_>) = over.into_iter().partition(is_untold);
        let next = next_over(&mut told, &self.known);
        self.over = told.into_iter().chain(untold).collect();
        next
    }
}

/// Takes the first match that is over out of `over`, with every other end noted for the same one
/// (its game's API was silent for a moment); its id.
fn next_over(over: &mut Vec<(&'static str, i64)>, known: &Known) -> Option<String> {
    let id = |(game, at): (&str, i64)| known.at(game, at).map(|told| told.group.id);
    while !over.is_empty() {
        if let Some(first) = id(over.remove(0)) {
            over.retain(|other| id(*other).as_ref() != Some(&first));
            return Some(first);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_match_that_is_over_gets_its_turn_once() {
        let root = std::env::temp_dir().join(format!("bsp-auto-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&root));
        let mut known = Known::open(&root);
        let found = |started: i64| {
            serde_json::from_value(serde_json::json!({
                "started": started, "ended": started + 600_000, "champion": "Ahri", "kills": 5,
                "deaths": 1, "assists": 7, "mode": "KIWI"
            }))
            .unwrap()
        };
        known.league.join(vec![found(1_000_000), found(9_000_000)]).unwrap();
        let game = game_league::GAME.id;
        // The first one's API was silent once before its end; a match nobody knows is skipped.
        let mut over = vec![(game, 5), (game, 1_200_000), (game, 1_600_000), (game, 9_600_000)];
        let first = next_over(&mut over, &known).unwrap();
        assert_eq!(over.len(), 1);
        let second = next_over(&mut over, &known).unwrap();
        assert_ne!(first, second);
        assert_eq!(next_over(&mut over, &known), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
