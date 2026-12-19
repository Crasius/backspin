//! The Exports folder's use and its Empty, for the Export section's "When an export is done" card.
//!
//! A read lists the folder on a background worker (a slow or sleeping drive must not stall a
//! frame): when the section shows, again after [`REREAD`] seconds while it stays (on the frames the
//! user's input draws; nothing asks for a frame), at once for another folder, and after an Empty.
//! Only the exports right in the folder count (`logic::export::is_export`); a missing folder holds
//! none, since the first export makes it.
//!
//! **Empty** deletes those files for good (`bsp_store::library::delete_files`, the way clip deletes
//! go: no dialog, no Recycle Bin), after a question that names their count, their size and the
//! folder and says so (`ui::export::done`). A file another program holds open (an upload dialog)
//! stays, and the card names it (`logic::export::emptied_words`). An export is a re-encoded copy,
//! so the clip it came from stays either way.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_model::units::ByteSize;
use bsp_store::library::{DeletedFiles, delete_files};
use egui::Context;
use ui_base::runtime::Spawner;

use crate::logic::export::{Emptied, FolderRead, FolderUse, is_export};

/// How old a reading may get while the section shows, in seconds (our own number, as Storage's
/// free space: an export finished meanwhile shows within a few frames of input).
pub const REREAD: f64 = 10.0;

/// A finished job: the folder, what it holds now, and what an Empty did when it was one.
type Done = (PathBuf, Option<FolderUse>, Option<Emptied>);

/// The exports right in `folder` (module doc).
pub fn read(folder: &Path) -> io::Result<FolderUse> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(FolderUse::default()),
        Err(error) => return Err(error),
    };
    let mut found = FolderUse::default();
    for entry in entries {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_file() && is_export(&entry.path()) {
            found.files += 1;
            found.bytes = found.bytes.saturating_add(ByteSize::from_bytes(meta.len()));
        }
    }
    Ok(found)
}

/// The exports right in `folder` (module doc); none when it cannot be listed.
fn exports_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    entries.flatten().map(|entry| entry.path()).filter(|p| p.is_file() && is_export(p)).collect()
}

/// Deletes the exports right in `folder` for good (module doc); a folder that cannot be listed
/// deletes nothing.
fn empty(folder: &Path) -> Emptied {
    tally(&delete_files(&exports_in(folder)))
}

/// Counts what [`delete_files`] did.
fn tally(done: &DeletedFiles) -> Emptied {
    Emptied { deleted: done.deleted.len(), kept: done.kept.len() }
}

/// The last reading, the job under way and the last Empty's outcome (module doc).
pub(crate) struct FolderReader {
    spawner: Spawner,
    /// The folder of the last read started, and when (egui's time).
    asked: Option<(PathBuf, f64)>,
    is_busy: bool,
    last: Option<(PathBuf, Option<FolderUse>)>,
    emptied: Option<(PathBuf, Emptied)>,
    send: Sender<Done>,
    done: Receiver<Done>,
}

impl FolderReader {
    pub(crate) fn new(spawner: Spawner) -> Self {
        let (send, done) = mpsc::channel();
        Self { spawner, asked: None, is_busy: false, last: None, emptied: None, send, done }
    }

    /// Starts a read of `folder` unless a job runs or the last read of it is younger than
    /// [`REREAD`].
    pub(crate) fn want(&mut self, ctx: &Context, folder: &Path, now: f64) {
        self.take();
        let is_fresh =
            self.asked.as_ref().is_some_and(|(asked, at)| asked == folder && now - at < REREAD);
        if self.is_busy || is_fresh {
            return;
        }
        self.start(ctx, folder, now, false);
    }

    /// Empties `folder` (module doc), then reads it again.
    pub(crate) fn empty(&mut self, ctx: &Context, folder: &Path, now: f64) {
        self.take();
        self.emptied = None;
        self.start(ctx, folder, now, true);
    }

    fn start(&mut self, ctx: &Context, folder: &Path, now: f64, is_empty: bool) {
        self.asked = Some((folder.to_path_buf(), now));
        self.is_busy = true;
        let (send, ctx, folder) = (self.send.clone(), ctx.clone(), folder.to_owned());
        self.spawner.spawn(move || {
            let emptied = is_empty.then(|| empty(&folder));
            let found = read(&folder).ok();
            // The page went away when nobody receives; nothing waits for the job then.
            let _gone = send.send((folder, found, emptied));
            ctx.request_repaint();
        });
    }

    /// Takes a finished job. The page calls it every frame (`SettingsPage::poll`), not only while
    /// Export shows: a job that ended after the user left the page kept the reader busy for good,
    /// and the page loading with it.
    pub(crate) fn take(&mut self) {
        while let Ok((folder, found, emptied)) = self.done.try_recv() {
            self.is_busy = false;
            if let Some(emptied) = emptied {
                self.emptied = Some((folder.clone(), emptied));
            }
            self.last = Some((folder, found));
        }
    }

    /// Whether a job runs (the shots wait for it).
    pub(crate) const fn is_busy(&self) -> bool {
        self.is_busy
    }

    /// What `folder` held at the last read.
    pub(crate) fn of(&self, folder: &Path) -> FolderRead {
        match &self.last {
            Some((read, Some(found))) if read == folder => FolderRead::Read(*found),
            Some((read, None)) if read == folder => FolderRead::Failed,
            _ => FolderRead::Reading,
        }
    }

    /// What the last Empty of `folder` did, until the next one.
    pub(crate) fn emptied(&self, folder: &Path) -> Option<Emptied> {
        self.emptied.as_ref().filter(|(at, _)| at == folder).map(|(_, emptied)| *emptied)
    }

    /// The user read the line about the last Empty: it goes.
    pub(crate) fn forget_emptied(&mut self) {
        self.emptied = None;
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bsp_store::library::{DeletedFiles, KeptReason};

    use super::{exports_in, read, tally};
    use crate::logic::export::Emptied;
    use crate::tests::Scratch;

    #[test]
    fn only_the_exports_right_in_the_folder_count_and_are_emptied() {
        let scratch = Scratch::new("export-folder");
        let folder = scratch.root().join("Exports");
        assert_eq!(read(&folder).unwrap().files, 0, "a missing folder holds none");
        std::fs::create_dir_all(folder.join("inner")).unwrap();
        std::fs::write(folder.join("a - Discord.mp4"), [0u8; 10]).unwrap();
        std::fs::write(folder.join("b - YouTube.MP4"), [0u8; 5]).unwrap();
        std::fs::write(folder.join("c - Discord.mp4.part"), [0u8; 7]).unwrap();
        std::fs::write(folder.join("notes.txt"), [0u8; 3]).unwrap();
        std::fs::write(folder.join("inner").join("d.mp4"), [0u8; 3]).unwrap();
        let found = read(&folder).unwrap();
        assert_eq!((found.files, found.bytes.as_bytes()), (2, 15));
        let mut exports = exports_in(&folder);
        exports.sort();
        assert_eq!(exports, [folder.join("a - Discord.mp4"), folder.join("b - YouTube.MP4")]);
    }

    #[test]
    fn an_empty_counts_deleted_and_kept_files() {
        let path = PathBuf::from;
        let done = DeletedFiles {
            deleted: vec![path("a.mp4"), path("b.mp4")],
            kept: vec![(path("d.mp4"), KeptReason::Failed("in use".to_owned()))],
        };
        assert_eq!(tally(&done), Emptied { deleted: 2, kept: 1 });
    }
}
