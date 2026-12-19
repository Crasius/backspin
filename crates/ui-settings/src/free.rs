//! The free space of the clips folder's drive, for the head of Storage's "Clips folder" card ("612
//! GB free on this drive.").
//!
//! The shell passes the reading as a [`FreeSpace`] (`bsp_store::free_space` in the app, a fixed one
//! in the shots). A read can wait on a slow or sleeping drive, so it runs on a background worker:
//! when Storage shows, again after [`REREAD`] seconds while it stays (on the frames the user's
//! input draws; nothing asks for a frame), and at once for another folder. Until the first read is
//! in, the head says that it is being read; a failed read says so instead of a number.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_model::units::ByteSize;
use egui::Context;
use ui_base::runtime::Spawner;

use crate::logic::lists;

/// Reads the bytes free on the drive of a folder (module doc).
pub type FreeSpace = fn(&Path) -> io::Result<ByteSize>;

/// How old a reading may get while Storage shows, in seconds (our own number: a clip saved
/// meanwhile shows within a few frames of input).
pub const REREAD: f64 = 10.0;

/// A finished read: the folder and what its drive had free.
type Read = (PathBuf, Option<ByteSize>);

/// The last reading and the read under way (module doc).
pub(crate) struct FreeSpaceReader {
    read: FreeSpace,
    spawner: Spawner,
    /// The folder of the last read started, and when (egui's time).
    asked: Option<(PathBuf, f64)>,
    is_reading: bool,
    last: Option<Read>,
    send: Sender<Read>,
    done: Receiver<Read>,
}

impl FreeSpaceReader {
    pub(crate) fn new(read: FreeSpace, spawner: Spawner) -> Self {
        let (send, done) = mpsc::channel();
        Self { read, spawner, asked: None, is_reading: false, last: None, send, done }
    }

    /// Starts a read of `folder`'s drive unless one runs or the last one of this folder is
    /// younger than [`REREAD`].
    pub(crate) fn want(&mut self, ctx: &Context, folder: &Path, now: f64) {
        self.take();
        let is_fresh =
            self.asked.as_ref().is_some_and(|(asked, at)| asked == folder && now - at < REREAD);
        if self.is_reading || is_fresh {
            return;
        }
        self.asked = Some((folder.to_path_buf(), now));
        self.is_reading = true;
        let (read, send, ctx, folder) =
            (self.read, self.send.clone(), ctx.clone(), folder.to_owned());
        self.spawner.spawn(move || {
            let free = read(&folder).ok();
            // The page went away when nobody receives; nothing waits for the reading then.
            let _gone = send.send((folder, free));
            ctx.request_repaint();
        });
    }

    /// Takes a finished read.
    pub(crate) fn take(&mut self) {
        while let Ok(read) = self.done.try_recv() {
            self.is_reading = false;
            self.last = Some(read);
        }
    }

    /// Whether a read runs (the shots wait for it).
    pub(crate) const fn is_reading(&self) -> bool {
        self.is_reading
    }

    /// The head's words for `folder` (module doc).
    pub(crate) fn words(&self, folder: &Path) -> String {
        match &self.last {
            Some((read, Some(free))) if read == folder => {
                format!("{} free on this drive.", lists::size_words(*free))
            }
            Some((read, None)) if read == folder => {
                "The free space of this drive could not be read.".to_owned()
            }
            _ => "Reading the free space of this drive.".to_owned(),
        }
    }
}
