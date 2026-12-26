//! [`Viewed`]: a clip only on a copy as the stage opens it, and its strip from the same stream.
//!
//! The strip of a clip that left this PC before strips were kept is made from the copy's keyframes.
//! It once opened a stream of its own, so the add-on fetched the clip twice into two cache folders.
//! Now the strip job reads the sources the player reads (`open::Again`): one stream a clip, one
//! cache folder.
//!
//! - **After the clip is held.** The job waits until the add-on holds the whole clip, so its
//!   reads fetch nothing from the add-on's target and move no fetch front under the player; an
//!   add-on without a map of what it holds is read at once. Its reads move the app's block
//!   window as a seek does, and the player's next read moves it back: one round trip on the
//!   local pipe each.
//! - **Never beside a game**: the job asks when it starts and again once the clip is held; and
//!   not after the clip closed or its stream was lost. It ends with the sentence why.
//! - **No polling.** The end of [`Viewed::open`] wakes the job ([`Viewed::opened`]), then the
//!   stream itself (`super::PipeStream::wait_held`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use bsp_i18n::{Kept, text};
use bsp_store::library::ClipEntry;
use ui_player::stills::RgbaImage;

use super::super::Streamer;
use super::open::{Again, Prepared};

/// Where the open of the clip stands, for the strip job.
enum Stream {
    Opening,
    Open(Again),
    Failed(Kept),
}

/// One clip only on a copy, opened through `streamer` (module doc).
pub struct Viewed {
    streamer: Option<Streamer>,
    entry: ClipEntry,
    /// A game may run: no strip is made from the copy meanwhile.
    game: Arc<AtomicBool>,
    stream: Mutex<Stream>,
    /// [`Self::open`] changed `stream`.
    opened: Condvar,
}

impl Viewed {
    pub fn new(streamer: Option<Streamer>, entry: ClipEntry, game: Arc<AtomicBool>) -> Self {
        let stream = Mutex::new(Stream::Opening);
        Self { streamer, entry, game, stream, opened: Condvar::new() }
    }

    fn set(&self, stream: Stream) {
        *self.stream.lock().unwrap_or_else(PoisonError::into_inner) = stream;
        self.opened.notify_all();
    }

    /// Opens the clip's copy for the player. It blocks: call it on a worker.
    pub fn open(&self) -> Result<Prepared, Kept> {
        self.set(Stream::Opening);
        let streamer = self.streamer.as_ref().ok_or_else(|| text!("stream.no_addon").into());
        let opened = streamer.and_then(|streamer| streamer.open(&self.entry));
        self.set(match &opened {
            Ok(prepared) => Stream::Open(prepared.again.clone()),
            Err(sentence) => Stream::Failed(sentence.clone()),
        });
        opened
    }

    fn no_game(&self) -> Result<(), String> {
        if self.game.load(Ordering::Relaxed) {
            return Err("a game may run: no strip is made from the copy".to_owned());
        }
        Ok(())
    }

    /// The stream to read the strip from, once it may be read (module doc).
    fn held(&self) -> Result<Again, String> {
        self.no_game()?;
        let stream = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        let opening = |stream: &mut Stream| matches!(stream, Stream::Opening);
        let stream = self.opened.wait_while(stream, opening);
        let again = match &*stream.unwrap_or_else(PoisonError::into_inner) {
            Stream::Open(again) => again.clone(),
            Stream::Failed(sentence) => return Err(sentence.said()),
            Stream::Opening => return Err("the clip is still opening".to_owned()),
        };
        again.wait_held()?;
        self.no_game()?;
        Ok(again)
    }

    /// `cells` pictures of the clip, `height` pixels high, from the stream [`Viewed::open`]
    /// opened. It waits for that stream (module doc), so it runs on a strip job.
    pub fn strip(&self, cells: usize, height: u32) -> Result<Vec<RgbaImage>, String> {
        let clip = self.held()?.clip().ok_or_else(|| "the copy has no track".to_owned())?;
        ui_player::stills::filmstrip_of(clip, cells, height).map_err(|error| error.to_string())
    }
}
