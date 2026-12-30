//! A rename under way. A clip's rename is a rename per file (`super::super::rename`), and a program
//! that dies between two of them leaves the video under one name and the sidecar under the other:
//! nobody finds the clip. So the two names are written down before the first file moves and
//! forgotten after the last, and the next look at the folders ends what it finds written down
//! ([`super::look`]).
//!
//! It goes back rather than on: the sidecar moves last but for the picture, so as long as it has
//! the old name, every file goes back to it; once it has the new one, only the picture may be left
//! behind.
//!
//! The clip's lock says whether the rename still runs, because it is held throughout and falls
//! free when its holder dies. Without a catalogue nothing is written down, and a rename that died
//! stays as it is, as the log says.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bsp_model::ids::ClipId;
use bsp_sqlite::{Database, Error};

use super::super::lock::ClipLock;
use super::super::{input, ops};
use super::{Catalogue, disk, open_for, rows, step};

/// A rename written down (module doc).
pub(in super::super) struct Renaming<'a> {
    clip: ClipId,
    /// The video's path before and after.
    names: [&'a Path; 2],
    known_to: Vec<Arc<Catalogue>>,
}

impl<'a> Renaming<'a> {
    /// Writes down that the files of `clip` go from the name of the video `was` to that of
    /// `becomes`; the caller holds the clip's lock and has moved nothing yet.
    pub fn begin(clip: ClipId, was: &'a Path, becomes: &'a Path) -> Self {
        let known_to = open_for(&[was]);
        for own in &known_to {
            own.with(|own| {
                let id = rows::blob(clip);
                own.prepare("INSERT OR REPLACE INTO renames(id, was, becomes) VALUES (?1, ?2, ?3)")?
                    .run(&[id.as_slice().into(), was.to_str().into(), becomes.to_str().into()])
            });
        }
        Self { clip, names: [was, becomes], known_to }
    }

    /// The rename is over, whatever came of it: both names step into the catalogue.
    pub fn end(self) {
        for own in &self.known_to {
            own.with(|own| forget(own, self.clip));
        }
        step(&self.names);
    }
}

/// Ends every rename whose program died (module doc); whether there was one.
pub(super) fn end_all(library: &Catalogue) -> Option<bool> {
    let mut under_way: Vec<(ClipId, PathBuf, PathBuf)> = Vec::new();
    library.with(|own| {
        under_way.clear();
        own.prepare("SELECT id, was, becomes FROM renames")?.rows(&[], |row| {
            let path = |at| PathBuf::from(row.text(at));
            under_way.extend(rows::id(row, 0).map(|clip| (clip, path(1), path(2))));
            Ok::<(), Error>(())
        })
    })?;
    let mut ended = false;
    for (clip, was, becomes) in under_way {
        // Still held: the rename runs.
        let Ok(_lock) = ClipLock::take_within(clip, Some(Duration::ZERO)) else { continue };
        match end(clip, &was, &becomes) {
            Ok(()) => tracing::info!("Ended the rename of clip {clip} that died."),
            Err(error) => {
                tracing::warn!("The rename of clip {clip} that died stays so: {error}");
            }
        }
        library.with(|own| forget(own, clip))?;
        ended = true;
    }
    Some(ended)
}

fn forget(own: &Database, clip: ClipId) -> Result<(), Error> {
    let id = rows::blob(clip);
    own.prepare("DELETE FROM renames WHERE id = ?1")?.run(&[id.as_slice().into()])
}

/// Brings the files of `clip` under one name (module doc); the caller holds the clip's lock.
fn end(clip: ClipId, was: &Path, becomes: &Path) -> io::Result<()> {
    if holds(clip, becomes) {
        ops::move_picture(was, becomes);
        return Ok(());
    }
    // The clip was moved or deleted since, or the files under the new name are another's.
    if !holds(clip, was) || disk::sidecar_path(becomes).exists() {
        return Ok(());
    }
    if becomes.exists() && !was.exists() {
        fs::rename(becomes, was)?;
    }
    input::follow_rename(becomes, was)
}

/// Whether the sidecar beside `video` is the one of `clip`.
fn holds(clip: ClipId, video: &Path) -> bool {
    matches!(disk::read(video), disk::OnDisk::Clip(own) if own.sidecar.id == clip)
}
