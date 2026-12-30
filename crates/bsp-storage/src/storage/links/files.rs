//! Which files at the place exist for a link alone ([`LinkFiles`]; `super`, What is left over).

use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use bsp_cloud::TargetId;
use bsp_cloud::target::{ErrorClass, Problem, Recorded, Target};
use bsp_model::addon::AddonId;
use bsp_store::AppPaths;
use bsp_store::json_file::{load_json, save_json};
use serde::{Deserialize, Serialize};

/// A file of a link at the place of `account`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Own {
    account: TargetId,
    object: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Pages {
    files: Vec<Own>,
    /// The objects that go next.
    #[serde(skip)]
    due: Vec<String>,
}

/// The files that exist for a link alone (module doc, What is left over).
pub(in crate::storage) struct LinkFiles {
    file: PathBuf,
    pages: Mutex<Pages>,
}

fn file_of(paths: &AppPaths, addon: &AddonId) -> PathBuf {
    paths.addon_dir(addon).join("links.json")
}

/// Writes down the `files` of links to the place of `account` that were made before the storages
/// were add-ons of the host.
pub fn keep_link_files(
    paths: &AppPaths,
    addon: &AddonId,
    files: Vec<(TargetId, String)>,
) -> io::Result<()> {
    let files = files.into_iter().map(|(account, object)| Own { account, object }).collect();
    save_json(&file_of(paths, addon), &Pages { files, due: Vec::new() })
}

impl LinkFiles {
    /// Those the last run knew; each that `keeps` does not name is due.
    pub(in crate::storage) fn load(paths: &AppPaths, addon: &AddonId, keeps: &[String]) -> Self {
        let file = file_of(paths, addon);
        let loaded = load_json::<Pages>(&file);
        if let Some(note) = &loaded.note {
            tracing::warn!("The files of links: {note:?}");
        }
        let mut pages = loaded.value;
        let objects = pages.files.iter().map(|own| own.object.clone());
        pages.due = objects.filter(|object| !keeps.contains(object)).collect();
        Self { file, pages: Mutex::new(pages) }
    }

    fn pages(&self) -> MutexGuard<'_, Pages> {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Vec<Own>)) {
        let mut pages = self.pages();
        change(&mut pages.files);
        if let Err(error) = save_json(&self.file, &*pages) {
            tracing::warn!("The files of links were not saved: {error}");
        }
    }

    pub(in crate::storage) fn made(&self, account: &TargetId, object: &str) {
        let own = Own { account: account.clone(), object: object.to_owned() };
        self.change(|files| files.push(own));
    }

    /// Lets go of those among `objects` that exist for a link alone.
    pub(in crate::storage) fn give_up(&self, objects: &[String]) {
        let mut pages = self.pages();
        let Pages { files, due } = &mut *pages;
        let is_own = |object: &&String| files.iter().any(|own| own.object == **object);
        due.extend(objects.iter().filter(is_own).cloned());
    }

    /// Whether something is due at the place of `account`.
    pub(in crate::storage) fn has_due(&self, account: &TargetId) -> bool {
        let pages = self.pages();
        pages.files.iter().any(|own| own.account == *account && pages.due.contains(&own.object))
    }

    /// Deletes what is due at the place `target` of `account`. What the place does not confirm stays
    /// due.
    pub(in crate::storage) fn clear(&self, account: &TargetId, target: &dyn Target) {
        let due: Vec<String> = {
            let pages = self.pages();
            let own = pages.files.iter().filter(|own| own.account == *account);
            own.map(|own| own.object.clone()).filter(|own| pages.due.contains(own)).collect()
        };
        for object in due {
            // Only a service that names each object by itself makes links.
            match target.delete(&Recorded { object: object.clone(), ..Recorded::default() }) {
                Err(error) if !error.is(Problem::Missing) => {
                    tracing::info!("A link's file stays for now: {error}");
                    // One the place refuses is no reason to leave the others.
                    if error.class() != ErrorClass::Clip {
                        break;
                    }
                }
                Ok(()) | Err(_) => {
                    self.pages().due.retain(|own| *own != object);
                    self.change(|files| files.retain(|own| own.object != object));
                }
            }
        }
    }
}
