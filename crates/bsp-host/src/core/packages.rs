//! The packages on this PC as the core has them: found at the start, switched, installed, removed.

use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, RwLock};

use backspin_contract::link::{Condition, FromHost};
use bsp_ipc::ClientId;
use bsp_store::packages;
use bsp_store::packages::{Choice, Choices, Found};

use super::{Core, Event, Own};
use crate::files;
use crate::keep::Keep;
use crate::net::places::Places;
use crate::takeover;

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for packages")]
impl Core {
    pub(super) fn find_addons(&mut self) {
        packages::sweep(&self.parts.paths, &self.parts.programs);
        let (choices, note) = Choices::load(&self.parts.paths, true);
        if let Some(note) = note {
            tracing::warn!("The switches of the add-ons start over: {note:?}");
        }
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
        for (id, own) in &self.addons {
            if let Err(error) = takeover::collections(&self.parts.paths, id, &own.keep) {
                tracing::error!("The collections from before {id} were not read: {error}");
            }
        }
    }

    /// Takes a package in, in the place of the one of its id.
    fn put(&mut self, found: Found, choice: Choice) {
        let id = found.package.id.clone();
        self.close(&id);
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
            found,
            choice,
            keep: Arc::new(keep),
            usage: Arc::default(),
            stored: Arc::default(),
            up: None,
            condition,
            faults: VecDeque::new(),
        };
        self.addons.insert(id.clone(), own);
        self.bind_storage(&id);
        self.is_told_addons = false;
    }

    pub(super) fn save_choices(&mut self) {
        // Those of an add-on that is not there now stay: it may be back tomorrow.
        let (mut choices, _) = Choices::load(&self.parts.paths, false);
        for (id, own) in &self.addons {
            choices.addons.insert(id.clone(), own.choice.clone());
        }
        choices.taken_over.extend(self.taken.iter().cloned());
        if let Err(error) = choices.save(&self.parts.paths) {
            tracing::error!("The switches of the add-ons were not saved: {error}");
        }
        self.is_told_addons = false;
    }

    /// Whether the user wants it and it can run.
    pub(super) fn is_on(&self, id: &str) -> bool {
        self.addons
            .get(id)
            .is_some_and(|own| own.choice.is_on(&own.found) && own.found.problem.is_none())
    }

    pub(super) fn switch(&mut self, id: &str, is_on: bool) {
        let Some(own) = self.addons.get_mut(id) else {
            if !is_on {
                self.give_up(id);
            }
            return;
        };
        if is_on && own.choice.is_on != Some(true) {
            own.choice.since = Some(self.parts.shared.world.wall().0);
        }
        own.choice.is_on = Some(is_on);
        // "Start again" is the same switch.
        own.faults.clear();
        if !matches!(own.condition, Condition::Cannot(_)) {
            own.condition = Condition::Resting;
        }
        self.save_choices();
        if is_on {
            self.start_needed(id);
        } else {
            self.close(id);
            self.no_storage(id);
        }
    }

    /// The add-on `id` was on and is not installed any more: the user does without it.
    fn give_up(&mut self, id: &str) {
        let (mut choices, _) = Choices::load(&self.parts.paths, false);
        choices.addons.entry(id.to_owned()).or_default().is_on = Some(false);
        if let Err(error) = choices.save(&self.parts.paths) {
            tracing::error!("The switches of the add-ons were not saved: {error}");
        }
    }

    pub(super) fn install(&mut self, client: ClientId, path: &Path) {
        let ours = self.addons.iter().filter(|(_, own)| own.found.is_ours);
        let ours: HashSet<String> = ours.map(|(id, _)| id.clone()).collect();
        let (path, paths) = (path.to_owned(), self.parts.paths.clone());
        let events = self.parts.events.clone();
        self.installing += 1;
        // The host's own work has a share as an add-on has one.
        self.lanes.quick.run("", move || {
            let result = files::install(&path, &paths, |id| ours.contains(id)).map(Box::new);
            let _ending = events.send(Event::Installed { client, result });
        });
    }

    pub(super) fn installed(&mut self, client: ClientId, result: Result<Box<Found>, String>) {
        self.installing -= 1;
        match result {
            Ok(found) => {
                let id = found.package.id.clone();
                let choice = self.addons.get(&id).map(|own| own.choice.clone()).unwrap_or_default();
                tracing::info!("{id} {} was installed.", found.package.version);
                self.put(*found, choice);
                self.parts.librarian.learn_games();
                self.start_needed(&id);
            }
            Err(text) => {
                let (addon, what, detail) = (String::new(), "install".to_owned(), String::new());
                self.send(client, &FromHost::Failed { addon, what, text, detail });
            }
        }
        let removed: Vec<String> = self.removed.keys().cloned().collect();
        for id in removed {
            self.clear_away(&id);
        }
    }

    /// Uninstalls the add-on `id` ([`packages::uninstall`]) and leaves it switched off, for a later
    /// install. A package that does not go stays as it is, and `client` hears why.
    pub(super) fn remove(&mut self, client: ClientId, id: &str) {
        let Some(own) = self.addons.get(id) else { return };
        let folder = own.found.folder.clone();
        if let Err(error) = packages::uninstall(&folder) {
            let (addon, text) = (id.to_owned(), error.to_string());
            let (what, detail) = ("uninstall".to_owned(), String::new());
            self.send(client, &FromHost::Failed { addon, what, text, detail });
            return;
        }
        self.switch(id, false);
        self.addons.remove(id);
        self.end_storage(id);
        self.removed.insert(id.to_owned(), folder);
        self.clear_away(id);
        self.is_told_addons = false;
    }

    /// Deletes what a removed add-on leaves, once no thread of it reads there any more, and none
    /// is putting it there again.
    pub(super) fn clear_away(&mut self, id: &str) {
        let ends = self.going.contains(id) || self.leaving.iter().any(|(own, _)| own == id);
        if self.installing > 0 || ends {
            return;
        }
        let Some(folder) = self.removed.remove(id) else { return };
        self.parts.shared.pictures.forget(id);
        self.parts.shared.codes.forget(id);
        packages::sweep_package(&folder);
    }

    pub(super) fn reload(&mut self, id: &str) {
        let Some(own) = self.addons.get(id) else { return };
        let (folder, is_ours, choice) =
            (own.found.folder.clone(), own.found.is_ours, own.choice.clone());
        if let Some(found) = packages::read(&folder, is_ours) {
            self.put(found, choice);
            self.parts.librarian.learn_games();
        } else {
            tracing::warn!("{id} has no package any more");
        }
        self.start_needed(id);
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
