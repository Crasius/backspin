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
//! # Written as little as can be
//! The file is written anew only by a look. An upload that ends adds its object as one line to
//! `known-clips.log` beside it, which the next writing of the file takes in and removes. A line
//! that a crash cut off is none: its upload is one the next look counts, or asks about.
//!
//! Beside the file it holds the ids of the uploads that began since the storage started
//! ([`Known::began`]), a few dozen bytes for each file sent and none before the first: what lies in
//! the cloud under one of them is its upload's to record, not a look's (`super::complete`). They are
//! never let go, since a look may still hold a list from before an object was deleted.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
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

impl File {
    /// `object` went up from here; whether that is new.
    fn sent(&mut self, object: &str) -> bool {
        let is_new = !object.is_empty() && !self.objects.contains_key(object);
        if is_new {
            self.objects.insert(object.to_owned(), Object { account: None, clip: None });
        }
        is_new
    }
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
    /// The uploads since the file was written (module doc, Written as little as can be).
    log: PathBuf,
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
        let (mut file, log) = (loaded.value, path.with_extension("log"));
        let lines = fs::read(&log).unwrap_or_default();
        let whole = lines.iter().rposition(|byte| *byte == b'\n').map_or(0, |last| last + 1);
        for line in lines.get(..whole).unwrap_or_default().split(|byte| *byte == b'\n') {
            file.sent(str::from_utf8(line).unwrap_or_default());
        }
        if whole < lines.len() {
            // The next line begins where the one that was cut off did.
            let cut = OpenOptions::new().write(true).open(&log);
            let cut = cut.and_then(|log| log.set_len(u64::try_from(whole).unwrap_or(0)));
            if let Err(error) = cut {
                tracing::warn!("A line of the clips known here stays cut off: {error}");
            }
        }
        Self { path, log, file: Mutex::new(file), began: Mutex::default() }
    }

    /// Changes the file; one that cannot be written is only known until the storage ends.
    fn change(&self, change: impl FnOnce(&mut File)) {
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut file);
        match save_json(&self.path, &*file) {
            // What stays of it is in the file already.
            Ok(()) => drop(fs::remove_file(&self.log)),
            Err(error) => tracing::warn!("The clips known here were not kept: {error}"),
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
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if !file.sent(object) {
            return;
        }
        let log = OpenOptions::new().create(true).append(true).open(&self.log);
        if let Err(error) = log.and_then(|mut log| log.write_all(format!("{object}\n").as_bytes()))
        {
            tracing::warn!("The upload of {object} was not noted: {error}");
        }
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

#[cfg(test)]
mod tests {
    use bsp_media::test_support::TempDir;

    use super::*;

    #[test]
    fn an_upload_is_known_after_a_crash_and_the_file_is_written_by_looks_alone() {
        let dir = TempDir::new("known-clips");
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let addon = AddonId::new("test").unwrap();
        fs::create_dir_all(paths.addon_dir(&addon)).unwrap();
        let known = Known::load(&paths, &addon);
        known.uploaded("one");
        known.uploaded("two");
        known.uploaded("one");
        assert!(!known.path.exists(), "no look yet");
        assert_eq!(fs::read(&known.log).unwrap(), b"one\ntwo\n");

        // A crash cut the last line off.
        let mut cut = OpenOptions::new().append(true).open(&known.log).unwrap();
        cut.write_all(b"thr").unwrap();
        let again = Known::load(&paths, &addon);
        assert_eq!([again.memory_of("one"), again.memory_of("two")], [Memory::Upload; 2]);
        assert_eq!(again.memory_of("thr"), Memory::Nothing);
        again.uploaded("three");
        assert_eq!(fs::read(&again.log).unwrap(), b"one\ntwo\nthree\n");

        let account = TargetId::new("main").unwrap();
        let named = HashMap::from([("one".to_owned(), ClipId::from_u128(1))]);
        again.keep(&account, ["one"].into_iter(), &named);
        assert!(!again.log.exists(), "taken in");
        let last = Known::load(&paths, &addon);
        assert_eq!(last.memory_of("one"), Memory::Clip(ClipId::from_u128(1)));
        assert_eq!(last.memory_of("two"), Memory::Nothing, "the cloud does not have it");
    }
}
