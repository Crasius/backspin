//! The clip's lock: one writer of a sidecar at a time, across processes, so that no writer's
//! update is lost.
//!
//! **The lost update.** A writer that holds a sidecar in memory, changes it and writes it whole
//! loses every change another writer made since it read the file: the app's edit of a clip
//! scanned before an upload finished drops the upload's copy, and an add-on's copy written from
//! an old read drops the user's new tags. So every writer of an existing sidecar takes the
//! clip's lock, reads the file as it is now, applies its change to what it read, writes
//! atomically and releases ([`change_file`] under [`ClipLock`]): the app's
//! [`update_sidecar`](super::update_sidecar), [`rename`](super::rename),
//! [`cut_video`](super::cut_video) and [`replace_video`](super::replace_video), and an add-on's
//! [`patch_copy`](super::patch_copy).
//! The recorder takes none: it writes a sidecar only through
//! [`write_new`](super::write_new), which refuses a file that exists.
//!
//! **The lock** is a named mutex, `Local\Backspin-Sidecar.<clip id>`, in the session's
//! namespace (`crate::platform::HeldMutex`): the system releases it when its holder dies, and the
//! next writer takes it as abandoned, which is as good as free since a write is one rename. A
//! writer waits for it at most [`WAIT`] and then fails with a sentence. It is held for one small
//! read and one write; no writer runs on a pipeline thread.
//!
//! **What a write leaves alone.** The app writes a sidecar whole, but a field the change did not
//! touch goes back in the file's own words ([`Held`]), and so does one this build does not know or
//! cannot read: a newer Backspin's, an add-on's, an old overlay's. Only the lists whose shape
//! changed with a version are told anew in a file from before it.
//!
//! **This crate's tests** name their locks apart (`Local\Backspin-Sidecar.test-<scope>.<clip
//! id>`, the scope the test process's id): their clips have small ids such as 1, which the
//! tests of other crates and checkouts use too, and the session's names are shared by every
//! process. A writer here waited out its bound for such a name while other checkouts' tests
//! ran; one held by a process the build guard paused holds it as long. A test that
//! races a child process hands the child its scope.
//!
//! **Weighed and not taken:** compare and retry (read, write a temporary file, check that the
//! sidecar is unchanged, rename). Windows has no rename conditional on the target's content, so
//! the check and the rename would leave the same gap between them.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use bsp_model::clip::{SIDECAR_VERSION, Sidecar};
use bsp_model::ids::ClipId;
use serde_json::{Map, Value};

use super::proven::Change;
use crate::platform::HeldMutex;
use crate::{at_path, atomic};

/// How long a writer waits for another one to finish with the clip (our own bound: a holder
/// reads and writes one small file).
pub(crate) const WAIT: Duration = Duration::from_secs(2);

/// The clip's lock, held until dropped. Bound to the thread that took it.
#[derive(Debug)]
pub(crate) struct ClipLock {
    _held: HeldMutex,
}

impl ClipLock {
    /// Takes the lock of `clip`, waiting up to [`WAIT`] for another writer.
    pub(crate) fn take(clip: ClipId) -> io::Result<Self> {
        Self::take_within(clip, Some(WAIT))
    }

    /// [`Self::take`] with its bound; without one it waits until the lock is free, as the race
    /// of two processes does.
    pub(super) fn take_within(clip: ClipId, wait: Option<Duration>) -> io::Result<Self> {
        #[cfg(test)]
        seam::asked(wait);
        HeldMutex::take(&name(clip), wait).map(|held| Self { _held: held })
    }
}

/// The name of the lock of `clip` (module doc, The lock).
#[cfg(not(test))]
fn name(clip: ClipId) -> String {
    format!(r"Local\Backspin-Sidecar.{clip}")
}

/// The name of the lock of `clip` in this crate's tests (module doc, This crate's tests).
#[cfg(test)]
fn name(clip: ClipId) -> String {
    format!(r"Local\Backspin-Sidecar.test-{}.{clip}", tests::scope())
}

/// A sidecar read to be changed (module doc, What a write leaves alone).
pub(crate) struct Held {
    pub sidecar: Sidecar,
    /// The file's own words, and those this build has for the sidecar it read from them.
    file: Map<String, Value>,
    was: Map<String, Value>,
}

impl Held {
    /// Reads the sidecar at `path` as it is now, refusing a file of another clip.
    pub fn read(path: &Path, clip: ClipId) -> io::Result<Self> {
        let bytes = fs::read(path).map_err(|e| at_path(e, path))?;
        let bad = |what| at_path(io::Error::new(io::ErrorKind::InvalidData, what), path);
        let sidecar: Sidecar = serde_json::from_slice(&bytes).map_err(|e| bad(e.to_string()))?;
        if sidecar.id != clip {
            return Err(bad("the file holds another clip".to_owned()));
        }
        let file = serde_json::from_slice(&bytes).map_err(|e| bad(e.to_string()))?;
        Ok(Self { was: words(&sidecar)?, sidecar, file })
    }

    /// Applies `change` and takes today's version. The id stays: a change of it is refused.
    pub fn change(&mut self, change: impl FnOnce(&mut Sidecar)) -> io::Result<()> {
        let id = self.sidecar.id;
        change(&mut self.sidecar);
        if self.sidecar.id != id {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a clip's id never changes"));
        }
        self.sidecar.version = self.sidecar.version.max(SIDECAR_VERSION);
        Ok(())
    }

    /// The fields that the change gave another value. The version is none of them: every write raises
    /// it.
    pub fn changed(&self) -> io::Result<Change> {
        let mut now = words(&self.sidecar)?;
        let mut was = self.was.clone();
        let keys: BTreeSet<String> = was.keys().chain(now.keys()).cloned().collect();
        let ends = keys.into_iter().filter(|key| key != "version").map(|key| {
            let ends = [&mut was, &mut now].map(|own| own.remove(&key).unwrap_or_default());
            (key, ends)
        });
        Ok(ends.filter(|(_, [was, becomes])| was != becomes).collect())
    }

    /// Writes the sidecar to `path`, atomically; the caller holds the clip's lock.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let mut now = words(&self.sidecar)?;
        let version = self.file.get("version").and_then(Value::as_u64).unwrap_or(0);
        let is_older = version < u64::from(SIDECAR_VERSION);
        for (key, own) in &self.file {
            let is_told_anew = key == "cloud" || (is_older && RESHAPED.contains(&key.as_str()));
            if !is_told_anew && self.was.get(key) == now.get(key) {
                now.insert(key.clone(), own.clone());
            }
        }
        atomic::write_json(path, &Value::Object(now))
    }
}

/// The fields whose shape changed with a version: a write tells them in today's.
const RESHAPED: [&str; 4] = ["markers", "kinds", "labels", "copies"];

/// The sidecar field by field, in today's words.
pub(super) fn words(sidecar: &Sidecar) -> io::Result<Map<String, Value>> {
    match serde_json::to_value(sidecar)? {
        Value::Object(own) => Ok(own),
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, "a sidecar is an object")),
    }
}

/// Applies `change` to the sidecar of `clip` as the file at `path` holds it now and writes it
/// atomically in today's version; the caller holds the clip's lock. A file of an older version is
/// written with its markers in today's shape and the kinds reading it filled in
/// (`bsp_model::clip`, module `kinds`).
pub(crate) fn change_file(
    path: &Path,
    clip: ClipId,
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<Sidecar> {
    let mut held = Held::read(path, clip)?;
    held.change(change)?;
    held.write(path)?;
    Ok(held.sidecar)
}

/// Where a test hears that a thread is about to take a clip's lock.
#[cfg(test)]
pub(super) mod seam {
    use std::cell::RefCell;
    use std::time::Duration;

    type Hears = dyn Fn(Option<Duration>);

    thread_local! {
        static ASKED: RefCell<Option<Box<Hears>>> = const { RefCell::new(None) };
    }

    /// Has `own` run each time this thread asks for a lock, with the bound of its wait.
    pub(in crate::library) fn hears(own: impl Fn(Option<Duration>) + 'static) {
        ASKED.with_borrow_mut(|asked| *asked = Some(Box::new(own)));
    }

    pub(super) fn asked(wait: Option<Duration>) {
        ASKED.with_borrow(|asked| asked.iter().for_each(|own| own(wait)));
    }
}

#[cfg(test)]
#[path = "lock_tests.rs"]
pub(super) mod tests;
