//! The packages on this PC as the core has them: found at the start, switched, installed ([`swap`]),
//! removed.
//!
//! **The recorder reads the packages itself**, and has to again once others count
//! ([`Core::tell_recorder`]). A window that is there has it do so, as soon as it knows of them itself.
//! Without one the host does, also where the last window went before it came to that.

pub(super) mod swap;

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::Path;
use std::sync::{Arc, PoisonError, RwLock};

use backspin_contract::link::{Agreed, Condition, FromHost, WANTS_MORE, Who};
use backspin_contract::message::{Changed, ToAddon};
use backspin_contract::package::{Package, Permission};
use bsp_i18n::t;
use bsp_ipc::ClientId;
use bsp_store::packages::arriving::put_back;
use bsp_store::packages::needs::{self, Stands};
use bsp_store::packages::{self, Choice, Choices, Found};

use super::{Core, Event, Own, Untold};
use crate::install::bring;
use crate::keep::Keep;
use crate::net::places::Places;
use crate::runner::mail::Letter;

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for packages")]
impl Core {
    pub(super) fn find_addons(&mut self) {
        put_back(&self.parts.paths);
        packages::sweep(&self.parts.paths, &self.parts.programs);
        let (choices, note) = Choices::load(&self.parts.paths, true);
        if let Some(note) = note {
            tracing::warn!("The switches of the add-ons start over: {note:?}");
        }
        self.order = choices.order;
        let (mut choices, done) = (choices.addons, choices.taken_over);
        let mut new = Vec::new();
        for found in packages::find(&self.parts.paths, &self.parts.programs) {
            let choice = choices.remove(&found.package.id);
            if choice.is_none() {
                new.push(found.package.id.clone());
            }
            self.put(found, choice.unwrap_or_default());
        }
        self.take_over(&new, &done);
        self.needs_changed();
        // It reads them when it starts, as the host does.
        self.is_recorder_told = true;
    }

    /// Has the recorder read the packages again (module doc).
    pub(super) fn tell_recorder(&mut self) {
        let has_app = self.clients.values().any(|own| own.who == Who::App);
        if !has_app && !std::mem::replace(&mut self.is_recorder_told, true) {
            (self.parts.rereads)();
        }
    }

    /// Takes a package in, in the place of the one of its id. What that one was still to hear, the new
    /// one hears.
    fn put(&mut self, found: Found, choice: Choice) {
        let id = found.package.id.clone();
        let up = self.addons.get(&id).and_then(|own| own.up.as_ref());
        let left = up.map(|up| up.mail.events_left()).unwrap_or_default();
        self.close(&id);
        self.gives_no_more(&id);
        // It was installed again.
        self.removed.remove(&id);
        self.parts.shared.pictures.package(&id, &found.folder);
        let keep = Keep::open(
            (&self.parts.paths, &self.parts.shared.world),
            &found.package,
            (self.parts.secrets)(&id),
        );
        let condition = match &found.problem {
            Some(why) => Condition::Cannot(why.clone()),
            None => Condition::Resting,
        };
        let own = Own {
            games: found.package.setup.games.iter().filter_map(|game| game_id(game)).collect(),
            refused: Arc::new(RwLock::new(choice.refused.clone())),
            places: Arc::new(Places::of(choice.destinations.clone())),
            package: Arc::new(found.package.clone()),
            code: Arc::default(),
            found,
            choice,
            keep: Arc::new(keep),
            usage: Arc::default(),
            stored: Arc::default(),
            up: None,
            condition,
            rests: None,
            faults: VecDeque::new(),
        };
        let listens = own.package.setup.listens.clone();
        self.addons.insert(id.clone(), own);
        self.is_recorder_told = false;
        self.bind_storage(&id);
        self.untold = Untold::Packages;
        for event in left {
            if matches!(&event, Letter::Event { topic, .. } if listens.contains(topic)) {
                self.wake(&id, event);
            }
        }
    }

    /// Writes what the user chose of the add-ons down; one that is not kept is only logged.
    pub(super) fn save_choices(&mut self) {
        if let Err(error) = self.keep_choices() {
            tracing::error!("The switches of the add-ons were not saved: {error}");
        }
    }

    fn keep_choices(&mut self) -> io::Result<()> {
        #[cfg(test)]
        seam::write();
        // Those of an add-on that is not there now stay: it may be back tomorrow.
        let (mut choices, _) = Choices::load(&self.parts.paths, false);
        for (id, own) in &self.addons {
            choices.addons.insert(id.clone(), own.choice.clone());
        }
        choices.order.clone_from(&self.order);
        choices.taken_over.extend(self.taken.iter().cloned());
        self.untold = self.untold.max(Untold::Stand);
        choices.save(&self.parts.paths)
    }

    /// Whether it works: the user wants it, it can be used here, and nothing it needs is missing.
    pub(super) fn works(&self, id: &str) -> bool {
        self.addons.get(id).is_some_and(Own::works)
    }

    /// An add-on came, went, or was switched: who needs what is missing now rests
    /// (`bsp_store::packages::needs`), and who has all of it again goes on. A storage that rests
    /// keeps its engine, as after a crash: the clips there still play.
    fn needs_changed(&mut self) {
        let all = self.addons.values().map(|own| Stands {
            package: &own.package,
            is_usable: own.found.problem.is_none(),
            is_on: own.choice.is_on(&own.found),
            is_ours: own.found.is_ours,
        });
        let mut resting = needs::resting(&all.collect::<Vec<_>>());
        let (mut stop, mut go_on) = (Vec::new(), Vec::new());
        for (id, own) in &mut self.addons {
            let rests = resting.remove(id);
            match (&own.rests, &rests) {
                (None, Some(_)) => stop.push(id.clone()),
                (Some(_), None) => go_on.push(id.clone()),
                _ => {}
            }
            own.rests = rests;
        }
        for id in stop {
            self.stop(&id);
        }
        self.tell_working();
        for id in go_on {
            self.start_needed(&id);
        }
    }

    /// Who names another add-on hears of it when that one comes, goes or has another version.
    fn tell_working(&self) {
        let working = self.addons.iter().filter(|(_, own)| own.works());
        let now = working.map(|(id, own)| (id.clone(), own.package.version.clone()));
        let now: BTreeMap<_, _> = now.collect();
        let told = &self.parts.shared.working;
        let before = std::mem::replace(
            &mut *told.write().unwrap_or_else(PoisonError::into_inner),
            now.clone(),
        );
        for own in self.addons.values() {
            let is_new = |id: &String| before.get(id) != now.get(id);
            let is_its = own.package.setup.others().any(|other| is_new(&other.addon));
            if let Some(up) = own.up.as_ref().filter(|_| is_its) {
                up.mail.send(Letter::Message(ToAddon::Changed(Changed::Addons)));
            }
        }
    }

    /// Switches the add-on `id`. Off holds before the disk hears of it, and until the host ends when
    /// the disk does not keep it. On counts only once it is kept, for every other program reads the
    /// switch from there: one that is not kept is off, and the windows hear why.
    pub(super) fn switch(&mut self, id: &str, is_on: bool) {
        // A window waits for the word, also when it was so already.
        self.told.remove(id);
        let Some(own) = self.addons.get_mut(id) else {
            if !is_on {
                self.give_up(id);
            }
            return;
        };
        let before = own.choice.clone();
        if is_on && own.choice.is_on != Some(true) {
            own.choice.since = Some(self.parts.shared.world.wall().0);
        }
        own.choice.is_on = Some(is_on);
        // "Start again" is the same switch.
        own.faults.clear();
        if !matches!(own.condition, Condition::Cannot(_)) {
            own.condition = Condition::Resting;
        }
        if !is_on {
            self.switched_off(id);
            self.needs_changed();
        }
        let kept = self.keep_choices();
        if let Err(error) = &kept {
            self.not_kept(id, error);
        }
        if !is_on {
            return;
        }
        if kept.is_ok() {
            self.needs_changed();
            return self.start_needed(id);
        }
        let Some(own) = self.addons.get_mut(id) else { return };
        own.choice = before;
        if own.choice.is_on(&own.found) {
            self.start_needed(id);
        } else {
            self.switched_off(id);
        }
    }

    /// Nothing of the add-on `id` goes on.
    fn switched_off(&mut self, id: &str) {
        self.stop(id);
        self.no_storage(id);
    }

    /// The same but for its storage.
    fn stop(&mut self, id: &str) {
        self.close(id);
        self.gives_no_more(id);
        if let Some(own) = self.addons.get_mut(id) {
            own.code = Arc::default();
        }
    }

    /// The user takes a permission back from the add-on `id`, or gives it again. What is taken back
    /// holds before the disk hears of it, and also when the disk does not keep it; what is given
    /// counts only once it is kept.
    pub(super) fn allow(&mut self, id: &str, permission: Permission, is_allowed: bool) {
        let Some(own) = self.addons.get_mut(id) else { return };
        let before = own.choice.refused.clone();
        own.choice.refused.retain(|own| *own != permission);
        if !is_allowed {
            own.choice.refused.push(permission);
            own.refuses_now();
        }
        if let Err(error) = self.keep_choices() {
            self.not_kept(id, &error);
            if let Some(own) = self.addons.get_mut(id).filter(|_| is_allowed) {
                own.choice.refused = before;
            }
        }
        self.told.remove(id);
        // Before the add-on: what it shows from then on goes straight to the windows.
        self.tell();
        if let Some(own) = self.addons.get(id) {
            own.refuses_now();
        }
        self.show_again(id);
        self.storage_changed(id);
    }

    /// The user does not want to see `piece` of the add-on `id`, or does again; as before when the
    /// disk does not keep it.
    pub(super) fn hide_piece(&mut self, id: &str, piece: String, is_hidden: bool) {
        // A window waits for the word, also when it was so already.
        self.told.remove(id);
        let Some(own) = self.addons.get_mut(id) else { return };
        let before = own.choice.hidden.clone();
        if is_hidden {
            own.choice.hidden.insert(piece);
        } else {
            own.choice.hidden.remove(&piece);
        }
        if let Err(error) = self.keep_choices() {
            self.not_kept(id, &error);
            if let Some(own) = self.addons.get_mut(id) {
                own.choice.hidden = before;
            }
        }
    }

    /// The user put the add-ons in this order; as before when the disk does not keep it.
    pub(super) fn put_in_order(&mut self, order: Vec<String>) {
        let before = std::mem::replace(&mut self.order, order);
        if let Err(error) = self.keep_choices() {
            tracing::error!("The order of the add-ons was not saved: {error}");
            self.order = before;
        }
        self.untold = Untold::Packages;
    }

    /// The add-on `id` was on and is not installed any more: the user does without it.
    fn give_up(&mut self, id: &str) {
        let (mut choices, _) = Choices::load(&self.parts.paths, false);
        choices.addons.entry(id.to_owned()).or_default().is_on = Some(false);
        if let Err(error) = choices.save(&self.parts.paths) {
            self.not_kept(id, &error);
        }
    }

    /// Installs the package at `path` (`crate::install`): what reads and copies it has a thread of its
    /// own, and [`Self::swap`] the last word.
    pub(super) fn install(&mut self, client: ClientId, path: String, agreed: Option<Agreed>) {
        let (paths, events) = (self.parts.paths.clone(), self.parts.events.clone());
        // The host's own work has a share as an add-on has one.
        self.lanes.quick.run("", move || {
            let result = bring(Path::new(&path), &paths).map(Box::new);
            let _ending = events.send(Event::Arrived { client, path, agreed, result });
        });
    }

    /// What the user chose of the add-on `id`, also of one that is not here now: the setup may have
    /// taken it out.
    fn choice_of(&self, id: &str) -> Choice {
        if let Some(own) = self.addons.get(id) {
            return own.choice.clone();
        }
        let (mut choices, _) = Choices::load(&self.parts.paths, false);
        choices.addons.remove(id).unwrap_or_default()
    }

    fn asks_first(
        &self,
        (client, path): (ClientId, String),
        package: &Package,
        sum: String,
        more: &[Permission],
    ) {
        let language = &self.parts.shared.language;
        let language = language.read().unwrap_or_else(PoisonError::into_inner).clone();
        let package = Box::new(package.in_language(&language));
        if self.clients.get(&client).is_some_and(|own| own.speaks < WANTS_MORE) {
            let text = t!("install.asks_first", name = package.name.as_str());
            return self.says_not_installed(client, text);
        }
        let mut wishes = package.setup.permissions.clone();
        wishes.retain(|own| more.contains(&own.permission));
        self.send(client, &FromHost::WantsMore { path, package, sum, wishes });
    }

    fn says_not_installed(&self, client: ClientId, text: String) {
        let (addon, what, detail) = (String::new(), "install".to_owned(), String::new());
        self.send(client, &FromHost::Failed { addon, what, text, detail });
    }

    /// Another package of an add-on counts from now on, or its first one.
    fn takes(&mut self, found: Found, choice: Choice) {
        let id = found.package.id.clone();
        tracing::info!("{id} {} counts from now on.", found.package.version);
        self.put(found, choice);
        self.needs_changed();
        self.parts.librarian.learn_games();
        self.start_needed(&id);
    }

    /// Uninstalls the add-on `id` ([`packages::uninstall`]) and leaves it switched off, for a later
    /// install; one that is on until the user says otherwise is on again when the setup brings it back.
    /// A package that does not go stays as it is, and `client` hears why.
    pub(super) fn remove(&mut self, client: ClientId, id: &str) {
        let Some(own) = self.addons.get(id) else { return };
        let folder = own.found.folder.clone();
        if let Err(error) = packages::uninstall(&folder) {
            tracing::error!("{id}, uninstall: {error}");
            let text = t!("install.not_removed", name = own.package.name.as_str());
            let detail = format!("{text}: {error}");
            let (addon, what) = (id.to_owned(), "uninstall".to_owned());
            return self.send(client, &FromHost::Failed { addon, what, text, detail });
        }
        // Another one of this id is asked about the places anew.
        if let Some(own) = self.addons.get_mut(id) {
            own.choice.destinations.clear();
        }
        self.switch(id, false);
        if let Some(own) =
            self.addons.get_mut(id).filter(|own| own.package.setup.enabled_by_default)
        {
            own.choice.is_on = None;
            self.save_choices();
        }
        self.addons.remove(id);
        self.needs_changed();
        self.end_storage(id);
        self.removed.insert(id.to_owned(), folder);
        self.clear_away(id);
        self.untold = Untold::Packages;
        self.is_recorder_told = false;
        self.wants_no_more(id);
    }

    /// Deletes what a removed add-on leaves, once no thread of it reads there any more.
    pub(super) fn clear_away(&mut self, id: &str) {
        if self.going.contains(id) || self.leaving.iter().any(|(own, _)| own == id) {
            return;
        }
        let Some(folder) = self.removed.remove(id) else { return };
        self.parts.shared.pictures.forget(id);
        self.parts.shared.codes.forget(id);
        packages::sweep_package(&folder);
    }

    pub(super) fn reload(&mut self, id: &str) {
        if !self.addons.contains_key(id) {
            return;
        }
        let choice = self.choice_of(id);
        if let Some(found) = packages::one(&self.parts.paths, &self.parts.programs, id) {
            self.takes(found, choice);
        } else {
            tracing::warn!("{id} has no package any more");
            self.start_needed(id);
        }
    }
}

/// The id in a game's description (`Setup::games`).
fn game_id(game: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Game {
        id: String,
    }
    serde_json::from_str::<Game>(game).ok().map(|game| game.id)
}

/// Where a test stands in the middle of the write of what the user chose.
#[cfg(test)]
pub(super) mod seam {
    use std::cell::RefCell;

    thread_local! {
        static AT: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    /// Has `own` run once, in the next write of this thread.
    pub(in crate::core) fn at_the_next_write(own: impl FnOnce() + 'static) {
        AT.with_borrow_mut(|at| *at = Some(Box::new(own)));
    }

    pub(super) fn write() {
        if let Some(own) = AT.with_borrow_mut(Option::take) {
            own();
        }
    }
}
