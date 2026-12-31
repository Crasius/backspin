//! The starts of add-ons and their ends.
//!
//! - **An add-on is started at the first thing it is needed for** ([`Core::wake`]) and rests again
//!   when nothing of it is left to look at or to wait for ([`Core::may_rest`]), and nothing came
//!   for a while after that ([`Core::rest_later`]): who opens a menu and then the next, or goes
//!   from clip to clip, starts it once.
//! - **What the user did in it keeps it** while a window is open ([`Core::runs_on`]): half typed
//!   words are in its `State`, which goes with it, and the user comes back an hour later. Only what
//!   they did counts. What the add-on changed by itself does not, or a clock on a page would keep it
//!   all day, and neither does coming to a page, or whoever loads a list then would never rest.
//! - **It ends as a whole**: its open operations are cancelled, its jobs leave the list, its
//!   questions to the user close. When a view of it is open it starts again at once, since the
//!   view is a need; three ends by itself within [`FAULTS_IN`] pause it until the user switches it
//!   on again.
//! - **How it stands is told before it starts**, so the app hears of a stop and of a switch before
//!   it sees what the new start shows ([`Core::start`]).
//! - **The list of all clips goes when nobody looks at it any more** ([`Core::needs_clips`]): the
//!   last add-on rests, or those left run on whatever happens and show nothing. A storage always
//!   does, so waiting for its end would hold the list all day.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use backspin_contract::link::{Condition, FromHost};
use backspin_contract::op::FaultKind;
use bsp_model::time::TimeSpan;

use super::clients::show;
use super::interfaces::Call;
use super::{Core, Own, Then, Untold, Up};
use crate::library::fault;
use crate::runner::input::Inputs;
use crate::runner::mail::{Letter, Mail};
use crate::runner::walls::Told;
use crate::runner::{Life, Run};
use crate::work::Key;

/// So many ends by itself within [`FAULTS_IN`] pause an add-on.
const FAULTS: usize = 3;

const FAULTS_IN: TimeSpan = TimeSpan::from_secs(600);

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for starts and ends")]
impl Core {
    pub(super) fn start_background(&mut self) {
        let works = |own: &Own| own.package.setup.works_in_background;
        let all = self.addons.iter().filter(|(id, own)| works(own) && self.works(id));
        let ids: Vec<String> = all.map(|(id, _)| id.clone()).collect();
        for id in ids {
            self.start(&id);
        }
    }

    pub(super) fn current(&mut self, addon: &str, run: u64) -> Option<&mut Own> {
        let own = self.addons.get_mut(addon)?;
        own.up.as_ref().is_some_and(|up| up.run == run).then_some(own)
    }

    /// Gives an add-on something, and starts it for it when it does not run.
    pub(super) fn wake(&mut self, id: &str, letter: Letter) {
        if let Some(mail) = self.start(id) {
            mail.send(letter);
        }
    }

    /// Its mail, once it runs; `None` for one that is off, paused, lacks something, or has no code.
    pub(super) fn start(&mut self, id: &str) -> Option<Arc<Mail>> {
        let works = self.works(id);
        let own = self.addons.get(id)?;
        if let Some(up) = &own.up {
            return Some(Arc::clone(&up.mail));
        }
        if !works || !own.package.has_code || matches!(own.condition, Condition::Paused(_)) {
            return None;
        }
        // Before it runs: what it shows goes straight to the window, and once it is up nobody hears
        // any more why the last one ended.
        self.tell();
        self.number += 1;
        let run = self.number;
        let mail = Arc::new(Mail::default());
        mail.stay(self.runs_on(self.addons.get(id)?));
        let own = self.addons.get_mut(id)?;
        let (life, has_clips) = (Arc::<Life>::default(), Arc::<AtomicBool>::default());
        let storage = Arc::clone(&own.package);
        let start = Run {
            package: Arc::clone(&own.package),
            folder: own.found.folder.clone(),
            is_ours: own.found.is_ours,
            code: Arc::clone(&own.code),
            keep: Arc::clone(&own.keep),
            refused: Arc::clone(&own.refused),
            stored: Arc::clone(&own.stored),
            inputs: Inputs::default(),
            walls: Told::default(),
            usage: Arc::clone(&own.usage),
            mail: Arc::clone(&mail),
            life: Arc::clone(&life),
            has_clips: Arc::clone(&has_clips),
            shared: Arc::clone(&self.parts.shared),
            events: self.parts.events.clone(),
            run,
        };
        if let Err(error) = start.start() {
            tracing::error!("{id} did not start: {error}");
            return None;
        }
        own.up = Some(Up {
            run,
            mail: Arc::clone(&mail),
            life,
            has_clips,
            openings: VecDeque::new(),
            is_used: false,
            is_held: false,
            rests: None,
        });
        if let Some(letter) = self.storage_letter(&storage) {
            mail.send(letter);
        }
        Some(mail)
    }

    /// Whether an add-on runs on whatever its mail says: it works in the background, a game it
    /// brings runs, or the user did something in it and a window is still open.
    fn runs_on(&self, own: &Own) -> bool {
        let is_used = own.up.as_ref().is_some_and(|up| up.is_used);
        let mut games = self.games.iter().chain(&self.ending);
        own.package.setup.works_in_background
            || games.any(|run| own.games.contains(&run.game))
            || is_used && self.clients.values().any(|own| own.is_window())
    }

    /// Whether an add-on that is done with everything up to `until` may rest: nothing keeps it
    /// ([`Self::runs_on`]), no view of it is open and no operation, and nobody waits for its answer.
    /// Its `State` goes with it, what it saved stays.
    pub(super) fn may_rest(&self, id: &str, run: u64, until: u64) -> bool {
        let Some(own) = self.addons.get(id) else { return false };
        let is_done =
            own.up.as_ref().is_some_and(|up| up.run == run && up.mail.is_quiet_since(until));
        is_done
            && !self.runs_on(own)
            && !self.views.values().any(|open| open.addon == id)
            && !self.open.keys().any(|key| key.addon == id)
            && !self.calls.values().any(|call| call.provider == id)
    }

    /// It is done with everything up to `until`: it rests once nothing came for a while. A later
    /// word of the same kind begins the while anew, so there is one time per add-on and nobody
    /// looks.
    pub(super) fn rest_later(&mut self, id: &str, run: u64, until: u64) {
        if !self.may_rest(id, run, until) {
            return;
        }
        let after = self.parts.rests_after;
        if after.is_zero() {
            return self.close(id);
        }
        let addon = id.to_owned();
        let due = self.times.add(self.now(), after, Then::Rest { addon, run, until });
        let up = self.current(id, run).and_then(|own| own.up.as_mut());
        let before = up.and_then(|up| std::mem::replace(&mut up.rests, due));
        if let Some(before) = before {
            self.times.cancel(before);
        }
    }

    /// The while is over. What came meanwhile, or is open now, keeps it.
    pub(super) fn rest(&mut self, id: &str, run: u64, until: u64) {
        if self.may_rest(id, run, until) {
            self.close(id);
        }
    }

    /// Other games run, or a window came or went: those that ran on only for one that is gone hear
    /// that they may rest.
    pub(super) fn let_rest(&self) {
        for own in self.addons.values() {
            if let Some(up) = &own.up {
                up.mail.stay(self.runs_on(own));
            }
        }
    }

    /// Ends a start and everything that belongs to it.
    pub(super) fn close(&mut self, id: &str) {
        let Some(own) = self.addons.get_mut(id) else { return };
        let Some(up) = own.up.take() else { return };
        // From here on nothing it still does counts, and only then may another start begin.
        up.life.end();
        up.mail.close();
        if let Some(due) = up.rests {
            self.times.cancel(due);
        }
        self.leaving.insert((id.to_owned(), up.run));
        own.usage.memory.store(0, Ordering::Relaxed);
        if !matches!(own.condition, Condition::Cannot(_)) {
            own.condition = Condition::Resting;
        }
        self.untold = self.untold.max(Untold::Stand);
        for (view, open) in self.views.iter().filter(|(_, open)| open.addon == id) {
            if let Some(client) = open.client {
                self.parts.shared.windows.forget(client, *view);
            }
        }
        self.drop_open(id, up.run);
    }

    /// Whether an add-on may ask for the list of all clips any moment (module doc). One that asks
    /// all the same has it read again.
    fn needs_clips(&self) -> bool {
        let is_shown = |id: &String| self.views.values().any(|open| open.addon == *id);
        let mut awake = self.addons.iter().filter(|(_, own)| own.up.is_some());
        !self.leaving.is_empty() || awake.any(|(id, own)| !self.runs_on(own) || is_shown(id))
    }

    /// Lets go of the list of all clips unless somebody needs it.
    pub(super) fn let_clips_rest(&self) {
        if !self.needs_clips() {
            self.parts.librarian.rest();
        }
    }

    /// The same once nobody needed it for a while: whoever goes from one page of a storage to the
    /// next has it read once.
    pub(super) fn let_clips_rest_later(&mut self) {
        let is_idle = self.parts.shared.library.known().is_some() && !self.needs_clips();
        if is_idle && self.clips_rest.is_none() {
            self.clips_rest = self.times.add(self.now(), self.parts.rests_after, Then::RestClips);
        } else if !is_idle && let Some(due) = self.clips_rest.take() {
            self.times.cancel(due);
        }
    }

    /// Cancels what a start had open.
    fn drop_open(&mut self, id: &str, run: u64) {
        let is_its = |key: &Key| key.addon == id && key.run == run;
        let keys: Vec<Key> = self.open.keys().filter(|key| is_its(key)).cloned().collect();
        for key in keys {
            self.cancel(&key);
        }
        // Whoever called it hears that nobody answers.
        let calls: Vec<(u64, Call)> =
            self.calls.extract_if(|_, call| call.provider == id).collect();
        for (_, call) in calls {
            // It may have done it already.
            let text = "The add-on that does this stopped";
            self.returned(call.caller, Err(fault(FaultKind::Lost, text)));
        }
        self.parts.media.forget(id);
        self.to_recorder(&FromHost::Silent(id.to_owned()));
    }

    /// A start is over by its own fault. `is_thread_over`: that is its thread's last word; else
    /// the core ends it, and that word is still to come.
    pub(super) fn ended(&mut self, id: &str, run: u64, why: Option<String>, is_thread_over: bool) {
        let Some(up) = self.current(id, run).and_then(|own| own.up.as_ref()) else { return };
        let left = up.mail.events_left();
        self.close(id);
        if is_thread_over {
            self.leaving.remove(&(id.to_owned(), run));
        }
        let why = why.unwrap_or_else(|| "it ended".to_owned());
        tracing::error!("{id} stopped: {why}");
        let now = self.now();
        let Some(own) = self.addons.get_mut(id) else { return };
        own.faults.push_back(now);
        own.faults.retain(|at| now.since(*at) < FAULTS_IN);
        let is_paused = own.faults.len() >= FAULTS;
        own.condition = if is_paused { Condition::Paused(why) } else { Condition::Stopped(why) };
        self.untold = self.untold.max(Untold::Stand);
        for open in self.views.iter().filter(|(_, open)| open.addon == id) {
            let (view, open) = open;
            if let (Some(client), Some(own)) = (open.client, self.parts.shared.windows.own(*view)) {
                self.send(client, &FromHost::Resting(own));
            }
        }
        if is_paused {
            return self.gives_no_more(id);
        }
        self.gives_again(id);
        for event in left {
            self.wake(id, event);
        }
        self.start_needed(id);
    }

    /// Starts an add-on that somebody needs right now: it works in the background, or a view of
    /// it is open.
    pub(super) fn start_needed(&mut self, id: &str) {
        if self.addons.get(id).is_some_and(|own| own.package.setup.works_in_background) {
            self.start(id);
        }
        self.show_again(id);
    }

    /// Shows every open view of an add-on anew, which starts it.
    pub(super) fn show_again(&mut self, id: &str) {
        let own = self.views.iter().filter(|(_, open)| open.addon == id);
        let letters: Vec<Letter> = own.map(|(view, open)| show(*view, open, false)).collect();
        for letter in letters {
            self.wake(id, letter);
        }
    }
}

#[cfg(test)]
#[path = "starts_tests.rs"]
mod tests;
