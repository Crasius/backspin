//! What an add-on makes from clips ([`MediaOp`]): a video from parts of clips, a copy to share, a
//! clip with other sound, a drawn picture.
//!
//! - **Who does the work.** Everything that writes a video is a job of the export worker
//!   ([`worker`]), a process of its own, so a fault in an encoder never ends the host. Reading
//!   sound and drawing a picture need no graphics card and happen here; only a frame of a clip
//!   in a picture is the worker's.
//! - **Who comes first** is the host's: each call works at once, and one that writes a video takes
//!   an encoder session, of which the graphics card has few and the recorder needs one. So the
//!   host has them wait in a line of their own (`bsp-host`, `work`).
//! - **What comes out.** A new clip lies in the library with its sidecar and its picture before the
//!   add-on hears its id ([`made`]). A copy to share is a file of the add-on that still says which
//!   clip it shows ([`Studio::temp`]), until the add-on gives it back or ends
//!   ([`Studio::forget`]).
//! - **There is an end to it**: an add-on whose files here take [`MOST_MADE`] gets no more until
//!   it gives some back.
//! - **Nothing stays behind.** A job that was cancelled or failed leaves no file; what a crashed
//!   host left goes with the next start ([`Studio::new`]).
//! - **Of the clip it was asked for.** The worker opens a clip's video by its name, which another
//!   clip may have by then. So a job counts only when none has it at the end ([`is_of`]).
//! - **What the host brings** ([`Library`]): where clips and pictures are.
//!
//! [`Studio::run`] blocks until the work is done; the host calls it on a thread for work.

#![forbid(unsafe_code)]

mod cancel;
mod made;
mod pictures;
mod portable;
mod sound;
pub mod worker;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use backspin_contract::clip::ClipId;
use backspin_contract::op::{Fault, FaultKind, Media, MediaOp, Samples};
use backspin_contract::view::Picture;
use bsp_model::clip::Sidecar;
use bsp_model::time::Clock;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{ClipEntry, ClipName, read_listed};

pub use cancel::Cancel;

use crate::worker::Program;

pub type Result<T = (), E = Fault> = std::result::Result<T, E>;

/// The most the files of one add-on take here at once (ours). A copy is known by its size only when
/// it is made, so the last one may go beyond.
const MOST_MADE: u64 = 2 << 30;

/// Where clips and pictures are: the host's library (module doc).
pub trait Library: Send + Sync {
    /// The clip, with its video on this PC, under the name it has now.
    fn clip(&self, clip: ClipId) -> Result<ClipEntry>;
    /// Knows where each clip is by now.
    fn catalogue(&self) -> Arc<Catalogue>;
    /// The name of a new clip, held while it is made (`bsp_store::library::new_clip_path`).
    fn place(&self, sidecar: &Sidecar) -> io::Result<ClipName>;
    /// A new clip lies complete in its folder.
    fn added(&self, entry: ClipEntry);
    /// A picture as `addon` may see it, as the bytes of its JPEG or PNG file. For a clip's
    /// picture that is not there, and its frame at a time, the studio has one made from the video.
    fn picture(&self, addon: &str, picture: &Picture) -> Option<Vec<u8>>;
    /// Keeps a picture (a JPEG) as `addon`'s own under `name`.
    fn keep_picture(&self, addon: &str, name: &str, picture: Vec<u8>) -> Result;
}

/// What an operation answers with, as the contract says beside each [`MediaOp`].
#[derive(Clone, Debug, PartialEq)]
pub enum Made {
    Nothing,
    Clip(ClipId),
    File(Media),
    Samples(Samples),
}

/// One piece of work: who asked for it, how it is stopped, and who hears how far it is, 0 to 1.
#[derive(Clone, Copy)]
pub struct Work<'a> {
    pub addon: &'a str,
    pub cancel: &'a Cancel,
    pub told: &'a dyn Fn(f32),
}

/// Does the work (module doc).
pub struct Studio {
    library: Arc<dyn Library>,
    clock: Arc<dyn Clock>,
    /// Holds a folder per add-on.
    folder: PathBuf,
    program: Box<dyn Program>,
    sounds: Mutex<HashMap<sound::Key, Arc<Mutex<sound::Changed>>>>,
    /// The copies to share, by the add-on and their names, each with its clip.
    copies: Mutex<HashMap<(String, String), (Scratch, ClipId)>>,
    /// Names the files in the folders.
    next: AtomicU64,
}

fn fault(kind: FaultKind, text: impl Into<String>) -> Fault {
    Fault { kind, text: text.into() }
}

fn failed(text: &str, error: &dyn std::fmt::Display) -> Fault {
    fault(FaultKind::Failed, format!("{text}: {error}"))
}

/// Whether what a worker made is of `clips`: it is not known once another clip has the name of one
/// of them (module doc).
fn is_of(clips: &[ClipEntry]) -> Result {
    let is_another =
        |clip: &ClipEntry| read_listed(&clip.video_path).is_ok_and(|now| now.id != clip.id);
    if clips.iter().any(is_another) {
        let text = "A clip got another name while its video was read. Try it again";
        return Err(fault(FaultKind::Failed, text));
    }
    Ok(())
}

/// A file that goes when this does.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        match std::fs::remove_file(&self.0) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!("studio: {} stays: {error}", self.0.display());
            }
            _ => {}
        }
    }
}

impl Studio {
    /// `folder` is for files on their way and belongs to the studio alone: what lies in it goes.
    pub fn new(
        library: Arc<dyn Library>,
        program: Box<dyn Program>,
        clock: Arc<dyn Clock>,
        folder: PathBuf,
    ) -> io::Result<Self> {
        match std::fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        std::fs::create_dir_all(&folder)?;
        Ok(Self {
            library,
            clock,
            folder,
            program,
            sounds: Mutex::default(),
            copies: Mutex::default(),
            next: AtomicU64::new(1),
        })
    }

    /// Does `op` and blocks until it is done.
    pub fn run(&self, op: MediaOp, work: Work<'_>) -> Result<Made> {
        match op {
            MediaOp::Compose(compose) => made::compose(self, &compose, work).map(Made::Clip),
            MediaOp::Portable { clip, max_height, max_bytes } => {
                portable::portable(self, clip, (max_height, max_bytes), work).map(Made::File)
            }
            MediaOp::Draw { name, view, size } => {
                pictures::draw(self, &name, (&view, size), work).map(|()| Made::Nothing)
            }
            MediaOp::ReadSound { clip, track, from, count } => {
                sound::read(self, (clip, track), from, count).map(Made::Samples)
            }
            MediaOp::WriteSound { clip, track, from, samples } => {
                let key = (work.addon.to_owned(), clip, track);
                sound::write(self, key, from, &samples).map(|()| Made::Nothing)
            }
            MediaOp::CopyWithSound { clip, track, title } => {
                sound::copy(self, (clip, track), &title, work).map(Made::Clip)
            }
            MediaOp::GiveBack { name } => {
                let mut copies = self.copies.lock().unwrap_or_else(PoisonError::into_inner);
                copies.remove(&(work.addon.to_owned(), name));
                Ok(Made::Nothing)
            }
        }
    }

    /// The file `name` that `addon` got as [`Media::Temp`], and the clip it is a copy of, while it
    /// is there.
    pub fn temp(&self, addon: &str, name: &str) -> Option<(PathBuf, ClipId)> {
        let copies = self.copies.lock().unwrap_or_else(PoisonError::into_inner);
        let (file, clip) = copies.get(&(addon.to_owned(), name.to_owned()))?;
        Some((file.0.clone(), *clip))
    }

    /// `addon` has ended, its work before it: its files go.
    pub fn forget(&self, addon: &str) {
        let mut sounds = self.sounds.lock().unwrap_or_else(PoisonError::into_inner);
        sounds.retain(|(own, _, _), _| own != addon);
        drop(sounds);
        let mut copies = self.copies.lock().unwrap_or_else(PoisonError::into_inner);
        copies.retain(|(own, _), _| own != addon);
        drop(copies);
        match std::fs::remove_dir_all(self.folder.join(addon)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!("studio: the files of {addon} stay: {error}");
            }
            _ => {}
        }
    }

    /// Whether another file of `bytes` may lie beside those `addon` has here ([`MOST_MADE`]).
    fn has_room(&self, addon: &str, bytes: u64) -> Result {
        let files = std::fs::read_dir(self.folder.join(addon)).into_iter().flatten().flatten();
        // The listing knows the length of an open file only from before it was opened.
        let lengths = files.map(|own| std::fs::metadata(own.path()).map_or(0, |own| own.len()));
        if lengths.sum::<u64>().saturating_add(bytes) > MOST_MADE {
            let text = "The files made for an add-on take at most 2 GB. Drop those you sent";
            return Err(fault(FaultKind::Full, text));
        }
        Ok(())
    }

    /// A new file in `addon`'s folder, not yet made.
    fn scratch(&self, addon: &str, ending: &str) -> Result<Scratch> {
        let folder = self.folder.join(addon);
        std::fs::create_dir_all(&folder)
            .map_err(|error| failed("The folder for files on their way", &error))?;
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        Ok(Scratch(folder.join(format!("{number}.{ending}"))))
    }
}
