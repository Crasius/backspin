//! The versions there are of our add-ons, while somebody looks at them: the list of them
//! (`crate::net::updates`), and the packages that come in from there.
//!
//! - **Nothing here begins by itself.** A window asks to look ([`Core::look_for_updates`]) or wants one
//!   version ([`Core::update`]); the list is loaded for that too, where nobody has it yet.
//! - **A package that came is installed as one from a disk is** (`crate::install`): the same
//!   questions, the same last word, and none of it changes anything before. It lies with those on
//!   their way until it is installed, so neither a yes to its question nor a second try loads it
//!   anew.
//! - **What the reserve key called back** holds from the moment the list says it: an update that the
//!   key signed is read again, and the version that came with Backspin counts in its place.
//! - Kept is the last list and how far each wanted version is, and nothing once the last window is
//!   gone.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};

use backspin_contract::link::{FromHost, Looks, NewVersion, Step, UPDATES, Updates};
use bsp_i18n::t;
use bsp_ipc::ClientId;
use bsp_signed::{List, Offer};
use bsp_store::packages::arriving::Arriving;
use bsp_store::packages::{is_newer, why_not_here};

use crate::core::{Core, Event, Own};
use crate::net::updates;

/// What is known of the versions there are (module doc).
#[derive(Default)]
pub(in crate::core) struct Versions {
    looks: Looks,
    list: Option<List>,
    /// Who wanted which add-on while the list was on its way.
    wanted: Vec<(ClientId, String)>,
    /// How far those are that somebody wanted.
    steps: BTreeMap<String, Step>,
    /// The packages that came, by their add-ons.
    loaded: BTreeMap<String, Loaded>,
    pub(in crate::core) is_untold: bool,
}

/// A package that came. It goes with this.
#[derive(Debug)]
pub(crate) struct Loaded {
    sha256: String,
    file: PathBuf,
    _on_its_way: Arriving,
}

impl Versions {
    fn step(&mut self, id: &str, step: Step) {
        self.steps.insert(id.to_owned(), step);
        self.is_untold = true;
    }

    /// Another package of the add-on `id` counts, or none any more: what was said of an earlier one is
    /// over.
    pub(in crate::core) fn changed(&mut self, id: &str) {
        self.steps.retain(|own, step| own != id || *step != Step::Done);
        self.is_untold = true;
    }

    /// The add-on whose package from the list lies at `path`.
    fn of(&self, path: &str) -> Option<String> {
        let mut loaded = self.loaded.iter();
        loaded.find(|(_, own)| own.file.as_os_str() == path).map(|(id, _)| id.clone())
    }

    fn is_going(&self, id: &str) -> bool {
        matches!(self.steps.get(id), Some(Step::Loading(_) | Step::Installing))
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for updates")]
impl Core {
    /// Somebody wants to know which versions there are.
    pub(in crate::core) fn look_for_updates(&mut self) {
        let versions = &mut self.versions;
        if std::mem::replace(&mut versions.looks, Looks::Looking) == Looks::Looking {
            return;
        }
        versions.is_untold = true;
        versions.steps.retain(|_, step| matches!(step, Step::Loading(_) | Step::Installing));
        // Whoever clicked reads that at once, however fast the answer comes.
        self.tell_updates(None);
        let (shared, events) = (Arc::clone(&self.parts.shared), self.parts.events.clone());
        self.lanes.quick.run("", move || {
            let result = updates::look(&shared.lines, &shared.paths).map(Box::new);
            let _ending = events.send(Event::Listed(result));
        });
    }

    /// The list is here, or why it is not.
    pub(in crate::core) fn listed(&mut self, result: Result<Box<updates::Looked>, String>) {
        let wanted = std::mem::take(&mut self.versions.wanted);
        self.versions.is_untold = true;
        match result {
            Ok(looked) => {
                let updates::Looked { list, is_calling_back } = *looked;
                self.versions.looks = Looks::Done;
                self.versions.list = Some(list);
                if is_calling_back {
                    let own = self.addons.iter();
                    let own = own.filter(|(_, own)| own.found.is_ours && !own.found.is_shipped);
                    for id in own.map(|(id, _)| id.clone()).collect::<Vec<_>>() {
                        self.reload(&id);
                    }
                }
                for (client, id) in wanted {
                    self.update(client, id);
                }
            }
            Err(why) => {
                self.versions.looks = Looks::Failed(why.clone());
                for (client, _) in wanted {
                    self.says_not_installed(client, why.clone());
                }
            }
        }
    }

    /// `client` wants the newest version of the add-on `id`, in the place of the one that is here or as
    /// the first.
    pub(in crate::core) fn update(&mut self, client: ClientId, id: String) {
        if self.versions.is_going(&id) {
            return;
        }
        let list = self.versions.list.as_ref().filter(|_| self.versions.looks != Looks::Looking);
        let Some(list) = list else {
            self.versions.wanted.push((client, id));
            return self.look_for_updates();
        };
        let Some(offer) = list.addons.get(&id).cloned() else {
            return self.says_not_installed(client, t!("updates.not_there", id));
        };
        if self.versions.loaded.get(&id).is_some_and(|own| own.sha256 == offer.sha256) {
            return self.install_loaded(client, &id);
        }
        self.versions.step(&id, Step::Loading(0));
        let (shared, events) = (Arc::clone(&self.parts.shared), self.parts.events.clone());
        self.lanes.quick.run("", move || {
            let tell = |part| {
                let _ending = events.send(Event::Loading { addon: id.clone(), part });
            };
            let result = load(&offer, &shared, &tell);
            let _ending = events.send(Event::Loaded { client, addon: id, result });
        });
    }

    /// So much of the package of the add-on `id` is here, in hundredths.
    pub(in crate::core) fn loading(&mut self, id: &str, part: u8) {
        if self.versions.is_going(id) {
            self.versions.step(id, Step::Loading(part));
        }
    }

    /// The package of the add-on `id` is here, or why it is not.
    pub(in crate::core) fn loaded(
        &mut self,
        client: ClientId,
        id: &str,
        result: Result<Loaded, String>,
    ) {
        match result {
            Ok(loaded) => {
                self.versions.loaded.insert(id.to_owned(), loaded);
                self.install_loaded(client, id);
            }
            Err(why) => self.did_not_come(client, id, why),
        }
    }

    fn install_loaded(&mut self, client: ClientId, id: &str) {
        let Some(loaded) = self.versions.loaded.get(id) else { return };
        let path = loaded.file.display().to_string();
        self.install(client, path, None);
    }

    /// The add-on `id` did not come from the list, and `client` wanted it: it reads that at the
    /// version, or, of an add-on that is not here and has no line, as a word of its own.
    fn did_not_come(&mut self, client: ClientId, id: &str, why: String) {
        self.versions.loaded.remove(id);
        if self.addons.contains_key(id) {
            self.versions.step(id, Step::Failed(why));
        } else {
            self.versions.steps.remove(id);
            self.versions.is_untold = true;
            self.says_not_installed(client, why);
        }
    }

    /// The package at `path` is being installed.
    pub(in crate::core) fn installs(&mut self, path: &str) {
        if let Some(id) = self.versions.of(path) {
            self.versions.step(&id, Step::Installing);
        }
    }

    /// The package at `path` is installed.
    pub(in crate::core) fn installed(&mut self, path: &str) {
        if let Some(id) = self.versions.of(path) {
            self.versions.loaded.remove(&id);
            self.versions.step(&id, Step::Done);
        }
    }

    /// The package at `path` waits for a yes. Without one everything is as it was.
    pub(in crate::core) fn asked_about(&mut self, path: &str) {
        if let Some(id) = self.versions.of(path) {
            self.versions.step(&id, Step::Offered);
        }
    }

    /// The package at `path`, which `client` wanted, is not installed, for the reason `why`.
    pub(in crate::core) fn not_installed(&mut self, client: ClientId, path: &str, why: String) {
        match self.versions.of(path) {
            Some(id) => self.did_not_come(client, &id, why),
            None => self.says_not_installed(client, why),
        }
    }

    /// The windows hear what changed of it since; `client` alone hears all, once somebody looked.
    pub(in crate::core) fn tell_updates(&mut self, client: Option<ClientId>) {
        if self.versions.looks == Looks::Not {
            return;
        }
        if client.is_none() && !std::mem::take(&mut self.versions.is_untold) {
            return;
        }
        let message = FromHost::Updates(self.updates());
        let hears = |id: ClientId| client.is_none_or(|own| own == id);
        let windows = self.clients.iter().filter(|(_, own)| own.is_window());
        for (&id, _) in windows.filter(|(id, own)| own.speaks >= UPDATES && hears(**id)) {
            self.send(id, &message);
        }
    }

    /// The last window is gone: whoever comes looks anew.
    pub(in crate::core) fn forget_updates(&mut self) {
        if !self.clients.values().any(|own| own.is_window()) {
            self.versions = Versions::default();
        }
    }

    fn updates(&self) -> Updates {
        let language = &self.parts.shared.language;
        let language = language.read().unwrap_or_else(PoisonError::into_inner).clone();
        let offers = self.versions.list.iter().flat_map(|list| &list.addons);
        let versions = offers.filter_map(|(id, offer)| self.new_version(id, offer, &language));
        Updates { looks: self.versions.looks.clone(), versions: versions.collect() }
    }

    /// What `offer` is to the add-on `id` here; `None` where there is nothing to do with it.
    fn new_version(&self, id: &str, offer: &Offer, language: &str) -> Option<NewVersion> {
        let here = self.addons.get(id);
        if here.is_some_and(|own| !own.found.is_ours) {
            return None;
        }
        let step = self.versions.steps.get(id).cloned().unwrap_or_default();
        let works = here.filter(|own| own.found.problem.is_none());
        let is_new = |own: &Own| is_newer(&offer.version, &own.package.version);
        if step != Step::Done && works.is_some_and(|own| !is_new(own)) {
            return None;
        }
        let news = offer.news.get(language).or_else(|| offer.news.get("en"));
        Some(NewVersion {
            addon: id.to_owned(),
            name: offer.name.clone(),
            version: offer.version.to_string(),
            before: here.map(|own| own.package.version.clone()),
            bytes: offer.bytes,
            news: news.cloned().unwrap_or_default(),
            needs: offer.needs.clone(),
            cannot: why_not_here(offer.contract, &offer.backspin),
            step,
        })
    }
}

/// Loads the package of `offer` to a place among those on their way.
fn load(
    offer: &Offer,
    shared: &crate::runner::Shared,
    tell: &dyn Fn(u8),
) -> Result<Loaded, String> {
    let on_its_way = Arriving::new(&shared.paths).map_err(|error| {
        tracing::error!("{} was not loaded: {error}", offer.name);
        t!("install.not_copied", name = offer.name.as_str())
    })?;
    let file = on_its_way.folder().join(&offer.file);
    updates::package(offer, &file, &shared.lines, tell)?;
    Ok(Loaded { sha256: offer.sha256.clone(), file, _on_its_way: on_its_way })
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
