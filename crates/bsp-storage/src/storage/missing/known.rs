//! The clips at the place that this PC has known ([`Known`]), `known-clips.json` in the storage's
//! data folder: it tells a clip the user deleted here from one this PC never had (`super`).
//!
//! An object gets in when its upload ends here ([`Known::uploaded`]) and when a look finds it named
//! by a sidecar or reads its own. It leaves when a look of its account does not find it in the
//! cloud any more, so the file holds at most the clips that are stored, and between two looks the
//! uploads since. An upload that ended is noted before anyone knows whose clip it was, and also
//! for a picture or a sidecar; the next look sorts that out. The file lost costs no clip: the
//! next look counts what it cannot tell.
//!
//! Beside the file it holds the ids of the uploads that began since the storage started
//! ([`Known::began`]), a few dozen bytes for each file sent and none before the first: what lies in
//! the cloud under one of them is its upload's to record, not a look's (`super::complete`). They are
//! never let go, since a look may still hold a list from before an object was deleted.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use bsp_cloud::TargetId;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_store::AppPaths;
use bsp_store::json_file::{load_json, save_json};
use serde::{Deserialize, Serialize};

/// An object of the cloud this PC has known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Object {
    /// `None` for an upload no look has met yet.
    account: Option<String>,
    clip: Option<ClipId>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    /// The accounts a look of this PC went through.
    #[serde(default)]
    looked_at: BTreeSet<String>,
    #[serde(default)]
    objects: BTreeMap<String, Object>,
}

/// What this PC knows of an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Memory {
    Nothing,
    /// It went up from here; whose clip it was no look has met.
    Upload,
    Clip(ClipId),
}

/// The clips this PC has known (module doc).
pub(in crate::storage) struct Known {
    path: PathBuf,
    file: Mutex<File>,
    /// The uploads of this run (module doc).
    began: Mutex<HashSet<String>>,
}

impl Known {
    pub(in crate::storage) fn load(paths: &AppPaths, addon: &AddonId) -> Self {
        let path = paths.addon_dir(addon).join("known-clips.json");
        let loaded = load_json::<File>(&path);
        if let Some(note) = &loaded.note {
            tracing::warn!("The clips known here: {note:?}");
        }
        Self { path, file: Mutex::new(loaded.value), began: Mutex::default() }
    }

    /// Changes the file; one that cannot be written is only known until the storage ends.
    fn change(&self, change: impl FnOnce(&mut File)) {
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut file);
        if let Err(error) = save_json(&self.path, &*file) {
            tracing::warn!("The clips known here were not kept: {error}");
        }
    }

    /// An upload that becomes `object` goes on here from now on.
    pub(in crate::storage) fn began(&self, object: &str) {
        let mut began = self.began.lock().unwrap_or_else(PoisonError::into_inner);
        began.insert(object.to_owned());
    }

    /// Whether `object` is of an upload of this run.
    pub(super) fn is_sent_here(&self, object: &str) -> bool {
        self.began.lock().unwrap_or_else(PoisonError::into_inner).contains(object)
    }

    /// The upload of `object` ended here.
    pub(in crate::storage) fn uploaded(&self, object: &str) {
        self.change(|file| {
            let unmet = || Object { account: None, clip: None };
            file.objects.entry(object.to_owned()).or_insert_with(unmet);
        });
    }

    /// Whether a look of this PC went through `account`.
    pub(super) fn was_looked_at(&self, account: &TargetId) -> bool {
        let file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        file.looked_at.contains(account.as_str())
    }

    pub(super) fn looked_at(&self, account: &TargetId) {
        self.change(|file| {
            file.looked_at.insert(account.as_str().to_owned());
        });
    }

    /// What this PC knows of `object`.
    pub(super) fn memory_of(&self, object: &str) -> Memory {
        let file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let known = file.objects.get(object);
        known.map_or(Memory::Nothing, |object| object.clip.map_or(Memory::Upload, Memory::Clip))
    }

    /// Of `account` the cloud holds the videos `stored`, and the sidecars here name `named` with
    /// their clips; what belongs to neither it nor another account goes.
    pub(super) fn keep<'a>(
        &self,
        account: &TargetId,
        stored: impl Iterator<Item = &'a str>,
        named: &HashMap<String, ClipId>,
    ) {
        let stored: HashSet<&str> = stored.collect();
        let ours = Some(account.as_str().to_owned());
        self.change(|file| {
            file.objects.retain(|id, object| {
                stored.contains(&**id)
                    || object.account.as_ref().is_some_and(|of| Some(of) != ours.as_ref())
            });
            for (id, object) in &mut file.objects {
                if stored.contains(&**id) {
                    object.account.clone_from(&ours);
                }
            }
            for (id, clip) in named.iter().filter(|(id, _)| stored.contains(&***id)) {
                let object = Object { account: ours.clone(), clip: Some(*clip) };
                file.objects.insert(id.clone(), object);
            }
        });
    }

    /// The sidecars of `objects` of `account` were read.
    pub(super) fn read(&self, account: &TargetId, objects: Vec<(String, ClipId)>) {
        self.change(|file| {
            file.objects.extend(objects.into_iter().map(|(id, clip)| {
                let account = Some(account.as_str().to_owned());
                (id, Object { account, clip: Some(clip) })
            }));
        });
    }
}
