//! What the add-on does by itself, each only while its switch is on ([`crate::prefs`]): reading
//! Counter-Strike 2's score, recording whole matches, and tagging and the highlights video once a
//! match is over. Nothing here goes past this PC.

use std::sync::PoisonError;

use bsp_ipc::default_pipe_name;

use crate::cs2::{self, Report};
use crate::jobs::Work;
use crate::page::Ask;
use crate::prefs::{self, Prefs};
use crate::{Desk, Mail, clips, discord, now, tagging};

/// How long after a match its last clips may still be written, in milliseconds (our own).
const SETTLES: i64 = 60_000;
/// How long the game may post nothing before its match counts as left, in milliseconds: it posts
/// every 30 s at least.
const SILENT: i64 = 90_000;

impl Desk {
    /// Whether a match of any game runs.
    pub fn is_playing(&self) -> bool {
        self.in_match || self.known.cs2.is_running()
    }

    /// Takes the user's switches from the page.
    pub fn on_ask(&mut self, ask: Ask) {
        let done = match ask {
            Ask::Switch(prefs) => {
                self.is_untagged |= prefs.tags && !self.prefs.tags;
                self.prefs = prefs;
                self.apply();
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
                    tracing::warn!("{problem}");
                    self.cs2_problem = Some(problem);
                }
            }
            let fetched = cs2::feed::config_dir().map(|dir| cs2::emblems::fetch(&folder, &dir));
            if let Some(Err(error)) = fetched {
                tracing::warn!("The sides' emblems were not copied: {error}");
            }
        }
        self.record();
    }

    /// Brings the page's model up to date.
    pub fn show_page(&self) {
        let mut shown = self.page.lock().unwrap_or_else(PoisonError::into_inner);
        shown.prefs = self.prefs;
        shown.has_channel = discord::is_set();
        shown.cs2_problem.clone_from(&self.cs2_problem);
    }

    pub fn on_cs2(&mut self, report: &Report) {
        let was_playing = self.known.cs2.is_running();
        self.keep(|known| known.cs2.see(report, now()));
        self.turned(cs2::GAME.id, was_playing, self.known.cs2.is_running());
    }

    /// A match of `game` ran before and runs now, as said: at its start and its end there is
    /// something to do.
    pub fn turned(&mut self, game: &'static str, was_playing: bool, is_playing: bool) {
        if was_playing == is_playing {
            return;
        }
        self.over = (!is_playing).then(|| (game, now()));
        self.is_untagged |= !is_playing;
        self.record();
        if !is_playing {
            self.push();
        }
    }

    /// Records while a match runs and the user wants it.
    fn record(&mut self) {
        let is_wanted = self.prefs.whole && self.is_playing();
        let post = self.post.clone();
        match default_pipe_name() {
            Ok(pipe) => self.whole.want(is_wanted, &pipe, move |heard| {
                drop(post.send(Mail::Recorder(heard)));
            }),
            Err(error) => tracing::warn!("The recorder's pipe has no name: {error}"),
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
        let is_settled = self.over.is_none_or(|(_, at)| now() - at >= SETTLES);
        if self.is_playing() || !is_settled {
            return;
        }
        let Prefs { tags, highlights, .. } = self.prefs;
        if std::mem::take(&mut self.is_untagged) && tags {
            self.clips = clips::scan(&self.paths);
            match tagging::tag(&self.folder, &self.clips, &self.known) {
                Ok(tagged) => self.changed(&tagged, None),
                Err(error) => tracing::warn!("The clips were not tagged: {error}"),
            }
        }
        if self.working.is_some() {
            return;
        }
        if let Some((game, at)) = self.over.take().filter(|_| highlights) {
            self.clips = clips::scan(&self.paths);
            let told = self.known.at(game, at);
            let video =
                told.and_then(|told| clips::highlights(&told.group.id, &self.clips, &self.known));
            let Some((title, sources)) = video else { return };
            if let Err(error) = self.start(None, Work::Highlights { title, sources }) {
                tracing::warn!("{error}");
            }
        }
    }
}
