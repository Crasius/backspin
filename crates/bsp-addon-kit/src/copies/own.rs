//! What an add-on adds to a clip's menu beside the kit's own entries ([`Own`]): its actions run as
//! jobs like the kit's, on a thread of their own with progress and Cancel, and use the clip's
//! place through [`Hands`].
//!
//! - **The clip's upload** ([`Hands::send_clip`]) is the control thread's, not the job's: the clip
//!   goes as one the user asked for, one at a time with every other, under the gates such a clip
//!   passes (`super::control`), and its card shows it. The job waits for the word how it came out
//!   (`super::sends`). Stopping the job stops the upload.
//! - **The clip's file** ([`Hands::open`]) is the one on this PC, or the copy read over the
//!   network when the video is not here.
//! - **A game.** The work threads run below normal priority and, while a game runs, on the
//!   recorder's processors. What costs the graphics card waits while a game is in front
//!   (`crate::export`).

use std::path::Path;
use std::sync::Arc;

use bsp_addon::message::{Action, Outcome, Step};
use bsp_cloud::CloudCopy;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::source::{RemoteSource, StreamSetup, StreamedClip, fetch_layout};
use bsp_cloud::transfer::Transfer;
use bsp_cloud::wait::StopSignal;
use bsp_decode::stills;
use bsp_i18n::{Kept, Text, kept};
use bsp_media::{MediaError, Mp4File};
use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_model::time::Clock;
use bsp_store::library::ClipEntry;
use bsp_store::library::strip::Strip;

use super::clip::{Site, actions, stream};
use crate::export::InFront;

/// Hears how far a job is, on whichever thread moved it.
pub type Told = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// How a job of the add-on's ended.
#[derive(Debug)]
pub struct Finished {
    pub outcome: Outcome,
    /// The toast's sentence.
    pub sentence: Option<Kept>,
    /// A text for the clipboard (`bsp_addon::message::FromAddon::Done`, `copies`).
    pub copies: Option<String>,
}

/// An add-on's own entries and actions on a clip (module doc).
pub trait Own: Send + Sync {
    /// The entries for the clip of `entry`; `copies_text` while the app copies the text a job
    /// ends with. No call past this PC: a menu waits for it.
    fn offers(&self, entry: &ClipEntry, copies_text: bool) -> Vec<Action>;

    /// Whether `action` is one of its actions.
    fn serves(&self, action: &str) -> bool;

    /// Runs `action`, with the choice of its confirmation; why not, in the user's words.
    fn run(
        &self,
        hands: &Hands<'_>,
        entry: &ClipEntry,
        asked: (&str, Option<&str>),
    ) -> Result<Finished, Kept>;

    /// Why the copy of `entry` stays at the place when the clip comes back to this PC.
    fn keeps(&self, entry: &ClipEntry) -> Option<Text>;

    /// The user deletes the copy of `entry`: what the add-on made on it goes first. Why it could
    /// not, in the user's words; then nothing is deleted.
    fn ends(&self, entry: &ClipEntry) -> Result<(), Kept>;
}

/// What a job works with (module doc).
pub struct Hands<'a> {
    pub(crate) site: &'a Site,
    /// Has the clip uploaded ([`Self::send_clip`]).
    pub(crate) send: &'a dyn Fn(ClipId) -> Result<(), Kept>,
    /// Stops the job; [`StopSignal::on_stop`] ends what blocks.
    pub stop: &'a StopSignal,
    pub told: &'a Told,
    pub(crate) step: &'a dyn Fn(Step),
}

impl Hands<'_> {
    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.site.clock
    }

    pub fn in_front(&self) -> &Arc<InFront> {
        &self.site.facts.in_front
    }

    /// The job begins `step`; what [`Self::told`] hears from now on is of it.
    pub fn begin(&self, step: Step) {
        (self.step)(step);
    }

    /// The clip as its sidecar says now.
    pub fn entry(&self, clip: ClipId) -> Result<ClipEntry, Kept> {
        self.site.entry(&clip.to_string())
    }

    /// Has the clip uploaded as one the user asked for, and blocks until it is or why it is not
    /// (module doc).
    pub fn send_clip(&self, clip: ClipId) -> Result<(), Kept> {
        (self.send)(clip)
    }

    /// The clip's file (module doc).
    pub fn open(&self, entry: &ClipEntry) -> Result<Mp4File, Kept> {
        let unread = |error: Kept| kept!("clip.not_read", error);
        let bad_file = |error: MediaError| unread(error.to_string().into());
        if entry.video_path.exists() {
            return Mp4File::open(&entry.video_path).map_err(bad_file);
        }
        let copy = self.copy(entry)?;
        let line = self.site.place.reach(&copy)?;
        let hung = Arc::downgrade(&line);
        self.stop.on_stop(move || {
            if let Some(line) = hung.upgrade() {
                line.hang_up();
            }
        });
        let layout = if entry.sidecar.kind == ClipKind::Recording {
            fetch_layout(line.as_ref(), &copy).map_err(|error| unread(error.what))?
        } else {
            None
        };
        let streamed = StreamedClip {
            clip: entry.id,
            copy: &copy,
            path: &entry.video_path,
            bitrate: stream::bitrate_of(copy.size, entry.sidecar.duration),
        };
        let env = stream::env(self.site, StreamSetup::near());
        let (source, _handle) = RemoteSource::open(line, self.site.cache(), &streamed, env)
            .map_err(|error| unread(error.to_string().into()))?;
        let source = Box::new(source);
        let opened = match layout {
            Some(layout) => Mp4File::from_layout(source, &layout),
            None => Mp4File::from_source(source),
        };
        opened.map_err(bad_file)
    }

    fn copy(&self, entry: &ClipEntry) -> Result<CloudCopy, Kept> {
        let copy = self.site.place.copy_of(entry);
        copy.ok_or_else(|| actions::no_copy(self.site.place.words()))
    }

    /// Downloads the video of the copy of `entry` to `dest`; `told` hears how far it is.
    pub fn download(
        &self,
        entry: &ClipEntry,
        dest: &Path,
        told: &dyn Fn(u64, u64),
    ) -> Result<(), Kept> {
        let copy = self.copy(entry)?;
        let line = self.site.place.reach(&copy)?;
        let hung = Arc::downgrade(&line);
        self.stop.on_stop(move || {
            if let Some(line) = hung.upgrade() {
                line.hang_up();
            }
        });
        let (pace, progress) =
            (Pace::free(self.site.clock.as_ref(), self.stop), Progress::default());
        Transfer::new(line.as_ref(), &pace, &progress)
            .download_told(&copy, dest, told)
            .map(|_proven| ())
            .map_err(|error| kept!("clip.not_downloaded", error = error.words()))
    }
}

/// Makes a clip's preview strip ([`film_strip`]), or a test's stand-in for the graphics card.
pub type FilmStrip = fn(&Mp4File, (u32, u32)) -> Option<Vec<u8>>;

/// `count` pictures of `file`, evenly over it, side by side in one JPEG, none wider than `width`;
/// `None` when the graphics card does not make them.
pub fn film_strip(file: &Mp4File, (count, width): (u32, u32)) -> Option<Vec<u8>> {
    let spec = file.video_track().and_then(|at| file.track(at))?.spec.as_video()?;
    let height = width * spec.height / spec.width.max(1);
    let made = stills::filmstrip_from(file, usize::try_from(count).ok()?, height.max(2));
    let cells = match made {
        Ok(cells) => cells,
        Err(error) => {
            tracing::info!("The clip gets no preview strip: {error}");
            return None;
        }
    };
    let (cell, high) = cells.first().map(|cell| (cell.width, cell.height))?;
    let pixels: Vec<&[u8]> = cells.iter().map(|cell| cell.pixels.as_slice()).collect();
    let strip =
        Strip::join(cell, high, &pixels).filter(|strip| strip.cells == count && cell <= width)?;
    strip.to_jpeg().map_err(|error| tracing::info!("No preview strip: {error}")).ok()
}
