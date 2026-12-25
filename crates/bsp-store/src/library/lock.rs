//! The clip's lock: one writer of a sidecar at a time, across processes, so that no writer's
//! update is lost.
//!
//! **The lost update.** A writer that holds a sidecar in memory, changes it and writes it whole
//! loses every change another writer made since it read the file: the app's edit of a clip
//! scanned before an upload finished drops the upload's copy, and an add-on's copy written from
//! an old read drops the user's new tags. So every writer of an existing sidecar takes the
//! clip's lock, reads the file as it is now, applies its change to what it read, writes
//! atomically and releases ([`change_file`] under [`ClipLock`]): the app's
//! [`update_sidecar`](super::update_sidecar), [`rename`](super::rename) and
//! [`replace_video`](super::replace_video), and an add-on's [`patch_copy`](super::patch_copy).
//! The recorder takes none: it writes a sidecar only through
//! [`write_new`](super::write_new), which refuses a file that exists.
//!
//! **The lock** is a named mutex, `Local\Backspin-Sidecar.<clip id>`, in the session's
//! namespace (`crate::platform::HeldMutex`): the system releases it when its holder dies, and the
//! next writer takes it as abandoned, which is as good as free since a write is one rename. A
//! writer waits for it at most [`WAIT`] and then fails with a sentence. It is held for one small
//! read and one write; no writer runs on a pipeline thread.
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

use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use bsp_model::clip::{SIDECAR_VERSION, Sidecar};
use bsp_model::ids::ClipId;

use crate::platform::HeldMutex;
use crate::{at_path, atomic};

/// How long a writer waits for another one to finish with the clip (our own bound: a holder
/// reads and writes one small file).
#[cfg(not(test))]
pub(crate) const WAIT: Duration = Duration::from_secs(2);
/// In this crate's tests longer than any pause. Two processes race for one lock there, and the
/// resource guard suspends both for minutes on a loaded machine, which the product's bound counts
/// as waiting. The race's `Watchdog` is its hang guard, and the bound itself is tested with a
/// short one (`take_within`).
#[cfg(test)]
pub(crate) const WAIT: Duration = Duration::from_secs(3600);

/// The clip's lock, held until dropped. Bound to the thread that took it.
#[derive(Debug)]
pub(crate) struct ClipLock {
    _held: HeldMutex,
}

impl ClipLock {
    /// Takes the lock of `clip`, waiting up to [`WAIT`] for another writer.
    pub(crate) fn take(clip: ClipId) -> io::Result<Self> {
        Self::take_within(clip, WAIT)
    }

    /// Takes the lock of `clip`, waiting up to `wait` for another writer: [`Self::take`] with
    /// its bound, a test with a short one.
    fn take_within(clip: ClipId, wait: Duration) -> io::Result<Self> {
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

/// Reads the sidecar at `path` as it is now, refusing a file of another clip.
pub(crate) fn read_now(path: &Path, clip: ClipId) -> io::Result<Sidecar> {
    let bytes = fs::read(path).map_err(|e| at_path(e, path))?;
    let sidecar: Sidecar = serde_json::from_slice(&bytes)
        .map_err(|e| at_path(io::Error::new(io::ErrorKind::InvalidData, e), path))?;
    if sidecar.id != clip {
        let other = io::Error::new(io::ErrorKind::InvalidData, "the file holds another clip");
        return Err(at_path(other, path));
    }
    Ok(sidecar)
}

/// Applies `change` to the sidecar of `clip` as the file at `path` holds it now and writes it
/// atomically in today's version; the caller holds the clip's lock. The id stays: a change of
/// it is refused, and nothing is written. A file of an older version is written with its markers
/// in today's shape and the kinds reading it filled in (`bsp_model::clip`, module `kinds`).
pub(crate) fn change_file(
    path: &Path,
    clip: ClipId,
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<Sidecar> {
    let mut sidecar = read_now(path, clip)?;
    change(&mut sidecar);
    if sidecar.id != clip {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a clip's id never changes"));
    }
    sidecar.version = sidecar.version.max(SIDECAR_VERSION);
    atomic::write_json(path, &sidecar)?;
    Ok(sidecar)
}

#[cfg(test)]
#[path = "lock_tests.rs"]
mod tests;
