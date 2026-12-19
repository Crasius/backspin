//! [`Shelf`]: the user's collections as the library page holds them: the definitions,
//! read once on a worker and saved on one after each change, and the index of what every
//! collection shows (`crate::logic::collections::Index`).
//!
//! - **The page changes the definitions in memory** and shows the change at once; a save follows
//!   on a worker as a kept job (`Spawner::spawn_kept`), one at a time: a change made while one
//!   runs saves again after it, with what the definitions are then.
//! - **A file that could not be read is never written over** (`bsp_store::json_file`,
//!   `LoadNote::Unreadable`): the page keeps the collections empty and refuses changes, and the
//!   toast says why. A damaged file was moved aside already; the page starts empty and saves.
//! - **The clips' writes need the definitions** to drop the ids of deleted collections
//!   (`crate::sources::Writes`): [`Shelf::known`] hands a snapshot to each write, `None` until
//!   they loaded cleanly.

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use bsp_model::collection::{Collections, Refusal};
use bsp_store::AppPaths;
use bsp_store::collections::{self as on_disk, CollectionWrites};
use bsp_store::json_file::{JsonLoad, LoadNote};
use ui_base::runtime::{Background, Task, TaskPoll};
use ui_theme::toasts::Toasts;

use bsp_model::time::WallTime;

use crate::logic::Model;
use crate::logic::collections::Index;
use crate::logic::words::Day;

/// The user's collections in the page (module doc).
#[derive(Default)]
pub(crate) struct Shelf {
    collections: Collections,
    /// The snapshot the writes get, made once per change.
    known: Option<Arc<Collections>>,
    load: Option<Task<JsonLoad<Collections>>>,
    state: Loaded,
    /// Rises with every change of the definitions.
    version: u64,
    saving: Option<Receiver<io::Result<()>>>,
    save_again: bool,
    pub index: Index,
}

/// Why a change of the collections did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The definitions did not load cleanly, or not yet (module doc).
    Locked,
    Tree(Refusal),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Locked => f.write_str("Your collections cannot change until they are read."),
            Self::Tree(refusal) => refusal.fmt(f),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Loaded {
    #[default]
    NotYet,
    Clean,
    /// The file is there and could not be read (module doc).
    Unreadable,
}

impl Shelf {
    /// Starts reading the definitions; the page's first frame calls it.
    pub fn load(&mut self, paths: &AppPaths, background: &Background) {
        if self.load.is_some() || self.state != Loaded::NotYet {
            return;
        }
        let paths = paths.clone();
        self.load = Some(background.spawn(move || on_disk::load(&paths)));
    }

    /// Takes the loaded definitions and the saves that ended; a toast says what went wrong.
    pub fn poll(&mut self, toasts: &mut Toasts, now: f64) {
        if let Some(load) = self.load.as_mut() {
            match load.poll() {
                TaskPoll::Pending => {}
                TaskPoll::Done(loaded) => {
                    self.load = None;
                    self.loaded(loaded, toasts, now);
                }
                TaskPoll::Lost => {
                    self.load = None;
                    self.state = Loaded::Unreadable;
                    let text = "Could not read your collections. Restart the app to try again.";
                    toasts.warning(now, text, None);
                }
            }
        }
        let Some(saving) = self.saving.as_ref() else {
            return;
        };
        let result = match saving.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(io::Error::other("the save stopped")),
        };
        self.saving = None;
        if let Err(error) = result {
            toasts.warning(now, format!("Could not save your collections: {error}"), None);
        }
    }

    fn loaded(&mut self, loaded: JsonLoad<Collections>, toasts: &mut Toasts, now: f64) {
        match loaded.note {
            Some(LoadNote::Unreadable { error, .. }) => {
                self.state = Loaded::Unreadable;
                let text =
                    format!("Could not read your collections, so they cannot change now: {error}");
                toasts.warning(now, text, None);
                return;
            }
            Some(LoadNote::Corrupt { .. }) => {
                let text =
                    "Your collections file was damaged and was set aside; you start with none.";
                toasts.warning(now, text, None);
            }
            Some(LoadNote::Repaired { .. }) | None => {}
        }
        self.state = Loaded::Clean;
        self.collections = loaded.value;
        self.touched();
    }

    /// Brings the index up to the library and the definitions (`Index::update`, once per change).
    pub fn update_index(&mut self, model: &Model, today: Day, now: WallTime) -> bool {
        self.index.update(model, (&self.collections, self.version), (today, now))
    }

    pub fn collections(&self) -> &Collections {
        &self.collections
    }

    /// Whether the user can change the collections now (module doc).
    pub fn can_change(&self) -> bool {
        self.state == Loaded::Clean
    }

    /// Whether the definitions are still being read.
    pub fn is_loading(&self) -> bool {
        self.state == Loaded::NotYet
    }

    /// The definitions for a clip's write, `None` until they loaded cleanly (module doc).
    pub fn known(&self) -> Option<Arc<Collections>> {
        self.known.clone()
    }

    /// Makes `change` to the definitions, when they can change; the next [`Self::save`] writes
    /// them. A refused change leaves them as they were.
    pub fn change<T>(
        &mut self,
        change: impl FnOnce(&mut Collections) -> Result<T, Refusal>,
    ) -> Result<T, Refused> {
        if !self.can_change() {
            return Err(Refused::Locked);
        }
        let mut changed = self.collections.clone();
        let done = change(&mut changed).map_err(Refused::Tree)?;
        if changed != self.collections {
            self.collections = changed;
            self.touched();
            self.save_again = true;
        }
        Ok(done)
    }

    fn touched(&mut self) {
        self.version += 1;
        self.known = (self.state == Loaded::Clean).then(|| Arc::new(self.collections.clone()));
    }

    /// Saves the definitions after a change, one save at a time (module doc).
    pub fn save(&mut self, writes: &Arc<dyn CollectionWrites>, background: &Background) {
        if !self.save_again || self.saving.is_some() {
            return;
        }
        self.save_again = false;
        let (sender, result) = mpsc::sync_channel(1);
        let (writes, collections) = (writes.clone(), self.collections.clone());
        background.spawner().spawn_kept(move || {
            // Fails only when the page closed; the save itself has landed then.
            let _page_closed = sender.try_send(writes.save_definitions(&collections));
        });
        self.saving = Some(result);
    }

    /// Whether a load or a save still runs or waits.
    pub fn is_busy(&self) -> bool {
        self.load.is_some() || self.saving.is_some() || self.save_again
    }
}
