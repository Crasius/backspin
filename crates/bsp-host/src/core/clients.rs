//! The programs at the other end of the pipe: the app, the recorder and the authors' tool, with the
//! views they have open, and what they are told of how things stand.
//!
//! **The host ends** [`LINGER`] after its last client left, once what somebody started is done. An
//! add-on that works in the background does not hold it: the recorder has a line for those as long
//! as it runs (`bsp_games::Needs`), so who quits Backspin leaves nothing behind.
//!
//! **What the windows hear of the add-ons** ([`Core::tell`]). Their packages are most of it, some
//! 180 KB of the shipped ones, and change only when one comes or goes or the language does: then
//! the whole list goes out. Every start, rest and changed setting is told as how that one add-on
//! stands ([`FromHost::Stand`]). What the user did is always answered, also when it comes out as it
//! was, since a window waits for the word. The recorder needs none of it.

use std::collections::BTreeMap;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::time::Duration;

use backspin_contract::link::{
    About, AddonState, Cause, Condition, FromHost, JobState, MOVES, STAND, ToHost, Who, Whose,
};
use backspin_contract::message::{Changed, ToAddon, ViewId};
use backspin_contract::op::FaultKind;
use backspin_contract::package::Package;
use backspin_contract::view::Value;
use backspin_contract::{CONTRACT, answer};
use bsp_i18n::t;
use bsp_ipc::ClientId;
use bsp_store::packages::{in_order, needs};

use super::asks::{Ask, Asker};
use super::{Core, Event, Own, Then, Untold};
use crate::keep::By;
use crate::library::fault;
use crate::runner::clicks::Click;
use crate::runner::mail::Letter;
use crate::runner::start_of;
use crate::work::Key;

/// How long the host stays without a client: an app that is started again finds it as it was.
const LINGER: Duration = Duration::from_secs(20);

/// Clicks of the user an add-on may still open something for. Our own bound.
const MOST_OPENINGS: usize = 16;

/// An open view: which add-on shows what in it, about what.
pub(super) struct Open {
    /// Whose window it is in; `None` for one that is asked for a point (`points`).
    pub(super) client: Option<ClientId>,
    pub(super) addon: String,
    pub(super) contribution: String,
    pub(super) about: About,
}

/// Who is at the other end.
#[derive(Clone, Copy, Debug)]
pub(super) struct Peer {
    pub(super) who: Who,
    /// How far it speaks (`backspin_contract::link::SPEAKS`).
    pub(super) speaks: u32,
}

impl Peer {
    /// Whether somebody looks at the add-ons there.
    pub(super) fn is_window(self) -> bool {
        self.who != Who::Recorder
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for its clients")]
impl Core {
    pub(super) fn send(&self, client: ClientId, message: &FromHost) {
        if let Err(error) = self.parts.shared.windows.app.send(client, message) {
            tracing::debug!("a message had nobody to go to: {error}");
        }
    }

    /// The app and the authors' tool hear it; for the recorder it would be nothing.
    pub(super) fn windows_hear(&self, message: &FromHost) {
        for (&client, _) in self.clients.iter().filter(|(_, own)| own.is_window()) {
            self.send(client, message);
        }
    }

    /// The window of a click while it is there, else the newest.
    pub(super) fn window(&self, by: Option<Click>) -> Option<ClientId> {
        let own = by.map(|click| click.window);
        own.filter(|own| self.clients.get(own).is_some_and(|own| own.who == Who::App))
            .or_else(|| self.newest(Who::App))
    }

    /// The window an open operation belongs to.
    pub(super) fn window_of(&self, key: &Key) -> Option<ClientId> {
        self.window(self.open.get(key).and_then(|own| own.by))
    }

    /// The newest one: a program that was started again is there before the old one is gone.
    pub(super) fn newest(&self, who: Who) -> Option<ClientId> {
        let own = self.clients.iter().filter(|(_, own)| own.who == who);
        own.map(|(client, _)| *client).max()
    }

    pub(super) fn to_recorder(&self, message: &FromHost) {
        if let Some(recorder) = self.newest(Who::Recorder) {
            self.send(recorder, message);
        }
    }

    pub(super) fn told(&mut self, client: ClientId, message: ToHost) {
        // A program says first who it is; one of another contract never gets that far.
        if !self.clients.contains_key(&client) && !matches!(message, ToHost::Hello { .. }) {
            return;
        }
        match message {
            ToHost::Hello { who, contract, speaks } => {
                self.hello(client, Peer { who, speaks }, contract);
            }
            ToHost::Show { view, addon, contribution, about } => {
                self.show(client, view, Open { client: Some(client), addon, contribution, about });
            }
            ToHost::Hide(view) => {
                if let Some(view) = self.view_of.remove(&(client, view)) {
                    self.hide(view);
                }
            }
            ToHost::Act { view, revision, action, value, cause } => {
                self.act((client, view), cause, (revision, action, value));
            }
            ToHost::Run(whose) => self.picked(client, whose),
            ToHost::Answer { ask, result } => self.answered(client, ask, result),
            ToHost::Progress { ask, data } => {
                if let Some(Ask { asker: Asker::Addon(key), .. }) = self.asks.get(&ask) {
                    self.mail(key, ToAddon::Progress { ticket: key.ticket, data });
                }
            }
            ToHost::ClipsChanged(clips) => self.parts.librarian.look(clips),
            ToHost::Wall(shown) => self.wall_changed(*shown),
            ToHost::Switch { addon, is_on } => self.switch(&addon, is_on),
            ToHost::Allow { addon, permission, is_allowed } => {
                self.allow(&addon, permission, is_allowed);
            }
            ToHost::HidePiece { addon, piece, is_hidden } => {
                self.hide_piece(&addon, piece, is_hidden);
            }
            ToHost::OrderAddons(order) => self.put_in_order(order),
            ToHost::SaveSettings { addon, game, values } => {
                let Some(own) = self.addons.get(&addon) else { return };
                if let Err(error) = own.keep.change_settings(game.as_deref(), &values, By::User) {
                    self.not_kept(&addon, &error);
                }
                self.changed(&addon, Changed::Settings);
            }
            ToHost::SetSecrets { addon, values } => self.set_secrets(&addon, values),
            ToHost::CancelJob(job) => self.cancel_job(job),
            ToHost::Move(ask) => self.move_asked(client, ask),
            ToHost::Install { path, agreed } => self.install(client, path, agreed),
            ToHost::LookForUpdates => self.look_for_updates(),
            ToHost::Update { addon } => self.update(client, addon),
            ToHost::GoBack { addon } => self.go_back(client, &addon),
            ToHost::Remove { addon } => self.remove(client, &addon),
            ToHost::Reload { addon } => self.reload(&addon),
            ToHost::Running(runs) => self.games_changed(runs),
            ToHost::Heard { ask, game, data } => self.heard(client, ask, &game, data),
            ToHost::Saved { clip, video } => self.saved(client, clip, video.into()),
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
            ToHost::Language(language) => self.speak(language),
            ToHost::Day => self.everybody_hears(&ToAddon::Changed(Changed::Day)),
        }
    }

    /// The user reads everything in this language from now on.
    fn speak(&mut self, language: String) {
        let own = &self.parts.shared.language;
        own.write().unwrap_or_else(PoisonError::into_inner).clone_from(&language);
        self.parts.librarian.speak(language);
        let events = self.parts.events.clone();
        self.parts.librarian.after(move || {
            let _ending = events.send(Event::Spoken);
        });
        // The names and titles of the add-ons are in it too.
        self.untold = Untold::Packages;
        self.tell();
        self.everybody_hears(&ToAddon::Changed(Changed::Language));
    }

    fn set_secrets(&mut self, id: &str, values: Vec<(String, String)>) {
        let Some(own) = self.addons.get(id) else { return };
        let mut all = values.into_iter();
        let kept = all.try_for_each(|(name, value)| own.keep.set_secret(&name, value));
        if let Err(error) = kept {
            self.not_kept(id, &error);
        }
        self.changed(id, Changed::Settings);
        self.storage_changed(id);
    }

    /// Something happened in a view, which has a number of the window's own. It never starts an
    /// add-on: what it means went with the start that drew it.
    fn act(
        &mut self,
        (window, view): (ClientId, ViewId),
        cause: Cause,
        (revision, action, value): (u64, u32, Value),
    ) {
        let Some(&view) = self.view_of.get(&(window, view)) else { return };
        let Some(id) = self.views.get(&view).map(|open| open.addon.clone()) else { return };
        let up = self.addons.get(&id).and_then(|own| own.up.as_ref());
        let is_its = up.is_some_and(|up| up.run == start_of(revision));
        let click = match (is_its, cause) {
            (true, Cause::User) => self.used(window, &id),
            (true, Cause::Arrival) => self.clicked(window, &id),
            (true, Cause::Page) => self.passed(window, &id),
            (false, Cause::User | Cause::Arrival) => return self.is_stale(window, &id),
            (false, Cause::Page) => None,
        };
        if let Some(click) = click {
            self.wake(&id, Letter::Act { click, view, revision, action, value });
        }
    }

    /// Runs what the user picked, where that is what they read ([`Whose`]).
    fn picked(&mut self, window: ClientId, whose: Whose) {
        let Whose { addon, stamp, contribution, about, .. } = whose;
        let is_it = |own: &Own| stamp == 0 || stamp == own.found.stamp;
        let runs = self.addons.get(&addon).is_some_and(is_it) && self.start(&addon).is_some();
        let Some(click) = runs.then(|| self.used(window, &addon)).flatten() else {
            return self.is_stale(window, &addon);
        };
        let wall = self.parts.shared.wall();
        self.wake(&addon, Letter::Run { click, contribution, about, wall });
    }

    /// The user picked something that is not there any more, or is something else by now: nothing
    /// is done, and `window` says so.
    fn is_stale(&self, window: ClientId, id: &str) {
        let text = t!("pick.gone").to_owned();
        let is_recorder = self.clients.get(&window).is_some_and(|own| own.who == Who::Recorder);
        let message = if is_recorder {
            FromHost::Say { from: self.name_of(id), text, is_warning: true }
        } else {
            let (addon, what, detail) = (id.to_owned(), "pick".to_owned(), String::new());
            FromHost::Failed { addon, what, text, detail }
        };
        self.send(window, &message);
    }

    /// The user did something of a running add-on, which its `State` may hold ([`Core::runs_on`]).
    fn used(&mut self, window: ClientId, id: &str) -> Option<Click> {
        let is_in_a_window = self.clients.get(&window).is_some_and(|own| own.is_window());
        let up = self.addons.get_mut(id)?.up.as_mut()?;
        if is_in_a_window && !std::mem::replace(&mut up.is_used, true) {
            up.mail.stay(true);
        }
        self.clicked(window, id)
    }

    /// The user came to a view of a running add-on, or did something in it; it may open one thing
    /// for it.
    fn clicked(&mut self, window: ClientId, id: &str) -> Option<Click> {
        let click = Click { window, number: self.next_number(), is_waited_for: true };
        let up = self.addons.get_mut(id)?.up.as_mut()?;
        up.openings.truncate(MOST_OPENINGS - 1);
        up.openings.push_front(click.number);
        Some(click)
    }

    /// Something happened in the window of a running add-on by which the user decided nothing: it
    /// opens nothing for it, and nobody waits.
    fn passed(&mut self, window: ClientId, id: &str) -> Option<Click> {
        self.addons.get(id)?.up.as_ref()?;
        Some(Click { window, number: self.next_number(), is_waited_for: false })
    }

    fn hello(&mut self, client: ClientId, peer: Peer, contract: u32) {
        if contract != CONTRACT {
            tracing::warn!("{client} speaks contract {contract}, this host {CONTRACT}");
            self.send(client, &FromHost::Welcome { contract: CONTRACT, addons: Vec::new() });
            // After an update the new programs start a host of theirs once this one is gone; an
            // old program that is still there gets nothing from a new host.
            self.is_over |= contract > CONTRACT;
            return;
        }
        // The others first: who comes is welcomed with how things stand now, and hears no word of
        // before.
        self.tell();
        if peer.is_window() && self.told.is_empty() {
            self.told = self.stands();
        }
        self.clients.insert(client, peer);
        self.let_rest();
        self.behave();
        if let Some(due) = self.leaves.take() {
            self.times.cancel(due);
        }
        let addons = if peer.is_window() { self.states() } else { Vec::new() };
        self.send(client, &FromHost::Welcome { contract: CONTRACT, addons });
        if peer.is_window() {
            // Also when there are none: a window may still show those of the host before.
            self.send(client, &FromHost::Jobs(self.job_list()));
            if peer.speaks >= MOVES {
                self.send(client, &self.move_now());
            }
            self.tell_updates(Some(client));
        }
        if peer.who == Who::App {
            self.ask_what_waits();
        }
    }

    pub(super) fn gone(&mut self, client: ClientId) {
        let was = self.clients.remove(&client);
        if was.is_some_and(|own| own.who == Who::Recorder) && self.newest(Who::Recorder).is_none() {
            self.recorder_gone();
        }
        self.forget_updates();
        self.behave();
        let views: Vec<ViewId> = self
            .views
            .iter()
            .filter(|(_, open)| open.client == Some(client))
            .map(|(v, _)| *v)
            .collect();
        for view in views {
            self.hide(view);
        }
        self.let_rest();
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
            self.leaves = self.times.add(self.now(), LINGER, Then::Leave);
        }
    }

    pub(super) fn leave(&mut self) {
        self.leaves = None;
        // Work somebody started goes on after the window was closed.
        if self.clients.is_empty() {
            let is_done = self.jobs.is_empty() && !self.is_carrying();
            if is_done { self.is_over = true } else { self.leave_later() }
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

    pub(super) fn hidden(&self, view: ViewId, id: &str) {
        if let Some(up) = self.addons.get(id).and_then(|own| own.up.as_ref()) {
            up.mail.send(Letter::Message(ToAddon::Hide(view)));
        }
    }

    pub(super) fn not_kept(&mut self, id: &str, error: &std::io::Error) {
        tracing::error!("The settings of {id} were not saved: {error}");
        let text = t!("setting.not_saved").to_owned();
        let (addon, what, detail) =
            (id.to_owned(), "settings".to_owned(), format!("{text}: {error}"));
        self.windows_hear(&FromHost::Failed { addon, what, text, detail });
    }

    /// The windows hear how the add-on stands, and then it what changed about it: what it shows
    /// from then on goes straight to them.
    pub(super) fn changed(&mut self, id: &str, changed: Changed) {
        self.told.remove(id);
        self.untold = self.untold.max(Untold::Stand);
        self.tell();
        if let Some(up) = self.addons.get(id).and_then(|own| own.up.as_ref()) {
            up.mail.send(Letter::Message(ToAddon::Changed(changed)));
        }
    }

    pub(super) fn everybody_hears(&self, message: &ToAddon) {
        for up in self.addons.values().filter_map(|own| own.up.as_ref()) {
            up.mail.send(Letter::Message(message.clone()));
        }
    }

    /// The windows hear how things stand, if that changed since the last time (module doc).
    pub(super) fn tell(&mut self) {
        match std::mem::replace(&mut self.untold, Untold::Nothing) {
            Untold::Nothing => {}
            untold => {
                self.tell_guests();
                self.tell_points();
                self.tell_addons(untold == Untold::Packages);
            }
        }
        if !std::mem::replace(&mut self.is_told_jobs, true) {
            self.windows_hear(&FromHost::Jobs(self.job_list()));
        }
        self.tell_updates(None);
    }

    fn tell_addons(&mut self, is_whole: bool) {
        if !self.clients.values().any(|own| own.is_window()) {
            // Whoever comes is welcomed with all of it.
            self.told.clear();
            return;
        }
        let now = self.stands();
        let is_new = |own: &&AddonState| self.told.get(&own.package.id) != Some(*own);
        let changed: Vec<AddonState> = now.values().filter(is_new).cloned().collect();
        self.told = now;
        let is_told_whole = |own: &Peer| is_whole || own.speaks < STAND;
        let windows = || self.clients.iter().filter(|(_, own)| own.is_window());
        if windows().any(|(_, own)| is_told_whole(own)) {
            let whole = FromHost::Addons(self.states());
            windows()
                .filter(|(_, own)| is_told_whole(own))
                .for_each(|(&client, _)| self.send(client, &whole));
        }
        if !is_whole && !changed.is_empty() {
            let changed = FromHost::Stand(changed);
            windows()
                .filter(|(_, own)| !is_told_whole(own))
                .for_each(|(&client, _)| self.send(client, &changed));
        }
    }

    fn job_list(&self) -> Vec<JobState> {
        self.jobs.values().map(|(_, state)| state.clone()).collect()
    }

    fn states(&self) -> Vec<AddonState> {
        let language = &self.parts.shared.language;
        let language = language.read().unwrap_or_else(PoisonError::into_inner).clone();
        let state = |own: &Own| self.state(own, own.package.in_language(&language));
        let mut states: Vec<AddonState> = self.addons.values().map(state).collect();
        in_order(&mut states, &self.order, |state| &state.package.id);
        states
    }

    /// How each stands, with nothing of its package but the id.
    fn stands(&self) -> BTreeMap<String, AddonState> {
        let without = |own: &Own| Package { id: own.package.id.clone(), ..Package::default() };
        let each = self.addons.iter();
        each.map(|(id, own)| (id.clone(), self.state(own, without(own)))).collect()
    }

    /// How it stands, with `package` as its package.
    fn state(&self, own: &Own, package: Package) -> AddonState {
        AddonState {
            package,
            stamp: own.found.stamp,
            folder: own.found.folder.display().to_string(),
            is_on: own.choice.is_on(&own.found),
            condition: self.condition(own),
            rests: own.rests.clone(),
            refused: own.choice.refused.clone(),
            hidden: own.choice.hidden.iter().cloned().collect(),
            settings: own.keep.settings(None).unwrap_or_default(),
            games: own.keep.games(),
            secrets: own.keep.secrets_set(),
            entered: own.keep.entered(),
            memory: own.usage.memory.load(Ordering::Relaxed),
            cpu_ms: own.usage.cpu_ms.load(Ordering::Relaxed),
            is_ours: own.found.is_ours,
            is_loaded: own.found.is_ours && !own.found.is_shipped && own.found.came_with.is_none(),
            came_with: own.found.came_with.clone(),
            storage: self.stores_as(&own.package.id),
        }
    }

    /// Its condition, or what it lacks in words.
    fn condition(&self, own: &Own) -> Condition {
        let Some(rests) = &own.rests else { return own.condition.clone() };
        let language = &self.parts.shared.language;
        let language = language.read().unwrap_or_else(PoisonError::into_inner).clone();
        let name = |id: &str| Some(self.addons.get(id)?.package.name_in(&language).to_owned());
        Condition::Cannot(needs::line(&own.package.id, rests, name))
    }
}

pub(super) fn show(view: ViewId, open: &Open, is_again: bool) -> Letter {
    let (contribution, about) = (open.contribution.clone(), open.about.clone());
    Letter::Show { view, contribution, about, is_again }
}
