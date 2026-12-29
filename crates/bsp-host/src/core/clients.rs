//! The programs at the other end of the pipe: the app, the recorder and the authors' tool, with the
//! views they have open, and what they are told of how things stand.
//!
//! **The host ends** [`LINGER`] after its last client left, once what somebody started is done. An
//! add-on that works in the background does not hold it: the recorder has a line for those as long
//! as it runs (`bsp_games::Needs`), so who quits Backspin leaves nothing behind.

use std::path::Path;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::time::Duration;

use backspin_contract::link::{About, AddonState, Condition, FromHost, JobState, ToHost, Who};
use backspin_contract::message::{Changed, ToAddon, ViewId};
use backspin_contract::op::{ClipOp, Fault, FaultKind};
use backspin_contract::package::CLIP_SETTINGS;
use backspin_contract::{CONTRACT, answer};
use bsp_i18n::t;
use bsp_ipc::ClientId;

use super::asks::{Ask, Asker};
use super::{Core, Event, Own, Then, clock};
use crate::keep::By;
use crate::library::fault;
use crate::runner::clicks::Click;
use crate::runner::mail::Letter;
use crate::work::Key;

/// How long the host stays without a client: an app that is started again finds it as it was.
const LINGER: Duration = Duration::from_secs(20);

/// Clicks of the user an add-on may still open something for. Our own bound.
const MOST_OPENINGS: usize = 16;

/// An open view: which add-on shows what in it, about what.
pub(super) struct Open {
    pub(super) client: ClientId,
    pub(super) addon: String,
    pub(super) contribution: String,
    pub(super) about: About,
}

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for its clients")]
impl Core {
    pub(super) fn send(&self, client: ClientId, message: &FromHost) {
        if let Err(error) = self.parts.shared.windows.app.send(client, message) {
            tracing::debug!("a message had nobody to go to: {error}");
        }
    }

    pub(super) fn everyone(&self, message: &FromHost) {
        for (&client, _) in self.clients.iter().filter(|(_, who)| who.is_some()) {
            self.send(client, message);
        }
    }

    /// The window of a click while it is there, else the newest.
    pub(super) fn window(&self, by: Option<Click>) -> Option<ClientId> {
        let own = by.map(|click| click.window);
        own.filter(|own| self.clients.get(own) == Some(&Some(Who::App)))
            .or_else(|| self.newest(Who::App))
    }

    /// The window an open operation belongs to.
    pub(super) fn window_of(&self, key: &Key) -> Option<ClientId> {
        self.window(self.open.get(key).and_then(|own| own.by))
    }

    /// The newest one: a program that was started again is there before the old one is gone.
    pub(super) fn newest(&self, who: Who) -> Option<ClientId> {
        let own = self.clients.iter().filter(|(_, own)| **own == Some(who));
        own.map(|(client, _)| *client).max()
    }

    pub(super) fn to_recorder(&self, message: &FromHost) {
        if let Some(recorder) = self.newest(Who::Recorder) {
            self.send(recorder, message);
        }
    }

    #[expect(clippy::too_many_lines, reason = "one arm for each message")]
    pub(super) fn told(&mut self, client: ClientId, message: ToHost) {
        // A program says first who it is; one of another contract never gets that far.
        if !self.clients.contains_key(&client) && !matches!(message, ToHost::Hello { .. }) {
            return;
        }
        match message {
            ToHost::Hello { who, contract } => self.hello(client, who, contract),
            ToHost::Show { view, addon, contribution, about } => {
                self.show(client, view, Open { client, addon, contribution, about });
            }
            ToHost::Hide(view) => {
                if let Some(view) = self.view_of.remove(&(client, view)) {
                    self.hide(view);
                }
            }
            ToHost::Act { view, revision, action, value } => {
                let Some(&view) = self.view_of.get(&(client, view)) else { return };
                let Some(id) = self.views.get(&view).map(|open| open.addon.clone()) else { return };
                // An act never starts one: what it means went with the start that drew it.
                if let Some(click) = self.clicked(client, &id) {
                    let act = Letter::Act { click, view, revision, action, value };
                    self.wake(&id, act);
                }
            }
            ToHost::Run { addon, contribution, about } => {
                self.start(&addon);
                if let Some(click) = self.clicked(client, &addon) {
                    self.wake(&addon, Letter::Run { click, contribution, about });
                }
            }
            ToHost::Answer { ask, result } => self.answered(client, ask, result),
            ToHost::Progress { ask, data } => {
                if let Some(Ask { asker: Asker::Addon(key), .. }) = self.asks.get(&ask) {
                    self.mail(key, ToAddon::Progress { ticket: key.ticket, data });
                }
            }
            ToHost::ClipsChanged(clips) => self.parts.librarian.look(clips),
            ToHost::Switch { addon, is_on } => self.switch(&addon, is_on),
            ToHost::Allow { addon, permission, is_allowed } => {
                if let Some(own) = self.addons.get_mut(&addon) {
                    own.choice.refused.retain(|own| *own != permission);
                    if !is_allowed {
                        own.choice.refused.push(permission);
                    }
                    let refused = own.choice.refused.clone();
                    *own.refused.write().unwrap_or_else(PoisonError::into_inner) = refused;
                    self.save_choices();
                    self.show_again(&addon);
                    self.storage_changed(&addon);
                }
            }
            ToHost::SaveSettings { addon, clip: Some(clip), values, .. } => {
                let op = ClipOp::SetFacts {
                    name: CLIP_SETTINGS.to_owned(),
                    values: vec![(clip, values)],
                };
                let (events, own) = (self.parts.events.clone(), addon.clone());
                self.parts.librarian.change(&addon, op, move |result| {
                    if let Err(Fault { text, .. }) = result {
                        let _ending = events.send(Event::NotKept { addon: own, text });
                    }
                });
            }
            ToHost::SaveSettings { addon, game, clip: None, values } => {
                let Some(own) = self.addons.get(&addon) else { return };
                if let Err(error) = own.keep.change_settings(game.as_deref(), &values, By::User) {
                    self.not_kept(&addon, &error);
                }
                self.changed(&addon, Changed::Settings);
            }
            ToHost::SetSecrets { addon, values } => {
                let Some(own) = self.addons.get(&addon) else { return };
                let mut all = values.into_iter();
                let kept = all.try_for_each(|(name, value)| own.keep.set_secret(&name, value));
                if let Err(error) = kept {
                    self.not_kept(&addon, &error);
                }
                self.changed(&addon, Changed::Settings);
                self.storage_changed(&addon);
            }
            ToHost::CancelJob(job) => self.cancel_job(job),
            ToHost::Install { path } => self.install(client, Path::new(&path)),
            ToHost::Remove { addon } => self.remove(client, &addon),
            ToHost::Reload { addon } => self.reload(&addon),
            ToHost::Running(runs) => self.games_changed(runs),
            ToHost::Heard { ask, game, data } => self.heard(client, ask, &game, data),
            ToHost::Saved(video) => self.parts.librarian.saved(video.into()),
            ToHost::Began(order) => {
                if let Some(key) = self.orders.get(&order) {
                    let data = answer::RECORDS.write(&true);
                    self.mail(key, ToAddon::Progress { ticket: key.ticket, data });
                }
            }
            ToHost::Ended { order, result } => {
                if let Some(key) = self.orders.get(&order).cloned() {
                    self.finish(&key, result);
                }
            }
            ToHost::Language(language) => {
                let own = &self.parts.shared.language;
                own.write().unwrap_or_else(PoisonError::into_inner).clone_from(&language);
                self.parts.librarian.speak(language);
                // Their names and titles are in it too.
                self.is_told_addons = false;
                self.everybody_hears(&ToAddon::Changed(Changed::Language));
            }
        }
    }

    /// The user did something of a running add-on; it may open one thing for it.
    fn clicked(&mut self, window: ClientId, id: &str) -> Option<Click> {
        let click = Click { window, number: self.next_number(), is_waited_for: true };
        let up = self.addons.get_mut(id)?.up.as_mut()?;
        up.openings.truncate(MOST_OPENINGS - 1);
        up.openings.push_front(click.number);
        Some(click)
    }

    fn hello(&mut self, client: ClientId, who: Who, contract: u32) {
        if contract != CONTRACT {
            tracing::warn!("{client} speaks contract {contract}, this host {CONTRACT}");
            self.send(client, &FromHost::Welcome { contract: CONTRACT, addons: Vec::new() });
            // After an update the new programs start a host of theirs once this one is gone; an
            // old program that is still there gets nothing from a new host.
            self.is_over |= contract > CONTRACT;
            return;
        }
        let is_app = who == Who::App;
        self.clients.insert(client, Some(who));
        if let Some(due) = self.leaves.take() {
            self.times.cancel(due);
        }
        let addons = self.states();
        self.send(client, &FromHost::Welcome { contract: CONTRACT, addons });
        // Also when there are none: a window may still show those of the host before.
        self.send(client, &FromHost::Jobs(self.job_list()));
        if is_app {
            self.ask_what_waits();
        }
    }

    pub(super) fn gone(&mut self, client: ClientId) {
        let was = self.clients.remove(&client).flatten();
        if was == Some(Who::Recorder) && self.newest(Who::Recorder).is_none() {
            self.recorder_gone();
        }
        let views: Vec<ViewId> =
            self.views.iter().filter(|(_, open)| open.client == client).map(|(v, _)| *v).collect();
        for view in views {
            self.hide(view);
        }
        self.view_of.retain(|(own, _), _| *own != client);
        let asks: Vec<u64> =
            self.asks.iter().filter(|(_, ask)| ask.client == client).map(|(id, _)| *id).collect();
        for ask in asks {
            if let Some(Ask { asker: Asker::Place(id), .. }) = self.asks.get(&ask) {
                let id = id.clone();
                self.asks.remove(&ask);
                self.unasked(&id);
                continue;
            }
            // Work waits for the user's word, and a closed window is none (`net::places`).
            let is_work = matches!(self.asks.get(&ask), Some(Ask { asker: Asker::Work(..), .. }));
            let kind = if is_work { FaultKind::Unreachable } else { FaultKind::Declined };
            let text = "Backspin was closed before it was answered";
            self.answered(client, ask, Err(fault(kind, text)));
        }
        self.leave_later();
    }

    /// What it did for add-ons ended with it, and nobody says any more which game runs.
    fn recorder_gone(&mut self) {
        let keys: Vec<Key> = self.orders.values().cloned().collect();
        for key in keys {
            self.finish(&key, Err(fault(FaultKind::Unreachable, t!("recorder.ended"))));
        }
        self.games_changed(Vec::new());
    }

    pub(super) fn leave_later(&mut self) {
        if self.clients.is_empty() && !self.parts.stays && self.leaves.is_none() {
            self.leaves = self.times.add(clock(), LINGER, Then::Leave);
        }
    }

    pub(super) fn leave(&mut self) {
        self.leaves = None;
        // Work somebody started goes on after the window was closed.
        if self.clients.is_empty() {
            if self.jobs.is_empty() { self.is_over = true } else { self.leave_later() }
        }
    }

    fn show(&mut self, client: ClientId, own: ViewId, open: Open) {
        let view = if let Some(view) = self.view_of.get(&(client, own)) {
            *view
        } else {
            let view = ViewId(self.next_number());
            self.view_of.insert((client, own), view);
            view
        };
        self.parts.shared.windows.open(view, client, own);
        let (id, letter) = (open.addon.clone(), show(view, &open, false));
        let before = self.views.insert(view, open);
        if let Some(before) = before.filter(|before| before.addon != id) {
            self.hidden(view, &before.addon);
        }
        self.wake(&id, letter);
    }

    fn hide(&mut self, view: ViewId) {
        self.parts.shared.windows.close(view);
        if let Some(open) = self.views.remove(&view) {
            self.hidden(view, &open.addon);
        }
    }

    fn hidden(&self, view: ViewId, id: &str) {
        if let Some(up) = self.addons.get(id).and_then(|own| own.up.as_ref()) {
            up.mail.send(Letter::Message(ToAddon::Hide(view)));
        }
    }

    pub(super) fn not_kept(&mut self, id: &str, error: &std::io::Error) {
        tracing::error!("The settings of {id} were not saved: {error}");
        let text = t!("setting.not_saved").to_owned();
        let (addon, what, detail) =
            (id.to_owned(), "settings".to_owned(), format!("{text}: {error}"));
        self.everyone(&FromHost::Failed { addon, what, text, detail });
    }

    /// The add-on hears what changed about it, and the app how it stands.
    pub(super) fn changed(&mut self, id: &str, changed: Changed) {
        if let Some(up) = self.addons.get(id).and_then(|own| own.up.as_ref()) {
            up.mail.send(Letter::Message(ToAddon::Changed(changed)));
        }
        self.is_told_addons = false;
    }

    pub(super) fn everybody_hears(&self, message: &ToAddon) {
        for up in self.addons.values().filter_map(|own| own.up.as_ref()) {
            up.mail.send(Letter::Message(message.clone()));
        }
    }

    pub(super) fn tell(&mut self) {
        if !std::mem::replace(&mut self.is_told_addons, true) {
            self.everyone(&FromHost::Addons(self.states()));
        }
        if !std::mem::replace(&mut self.is_told_jobs, true) {
            self.everyone(&FromHost::Jobs(self.job_list()));
        }
    }

    fn job_list(&self) -> Vec<JobState> {
        self.jobs.values().map(|(_, state)| state.clone()).collect()
    }

    fn states(&self) -> Vec<AddonState> {
        let language = &self.parts.shared.language;
        let language = language.read().unwrap_or_else(PoisonError::into_inner).clone();
        let state = |own: &Own| AddonState {
            package: own.package.in_language(&language),
            folder: own.found.folder.display().to_string(),
            is_on: own.choice.is_on(&own.found),
            condition: self.condition(own),
            refused: own.choice.refused.clone(),
            settings: own.keep.settings(None).unwrap_or_default(),
            games: own.keep.games(),
            secrets: own.keep.secrets_set(),
            entered: own.keep.entered(),
            memory: own.usage.memory.load(Ordering::Relaxed),
            cpu_ms: own.usage.cpu_ms.load(Ordering::Relaxed),
            is_ours: own.found.is_ours,
            storage: self.stores_as(&own.package.id),
        };
        let mut states: Vec<AddonState> = self.addons.values().map(state).collect();
        states.sort_by_key(|state| state.package.name.to_lowercase());
        states
    }

    /// Its condition, or what it lacks: an interface no add-on that is on provides.
    fn condition(&self, own: &Own) -> Condition {
        let is_there = |interface: &String| self.provider(interface).is_some();
        let lacks = own.package.setup.needs.iter().find(|interface| !is_there(interface));
        match lacks {
            Some(interface) if own.choice.is_on(&own.found) && own.found.problem.is_none() => {
                Condition::Cannot(format!("It needs an add-on that provides `{interface}`"))
            }
            _ => own.condition.clone(),
        }
    }
}

pub(super) fn show(view: ViewId, open: &Open, is_again: bool) -> Letter {
    let (contribution, about) = (open.contribution.clone(), open.about.clone());
    Letter::Show { view, contribution, about, is_again }
}
