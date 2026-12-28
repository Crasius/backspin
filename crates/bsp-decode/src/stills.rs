//! Stills of a clip on the GPU's decoder: the library's pictures, the editor's first frames, its
//! film strip and the picture of a saved trim.
//!
//! - **One recipe.** bsp-media chooses the frames (a keyframe, or the exact frame) and keeps the
//!   scaling and the RGBA conversion (`bsp_media::thumbnail_with`); this module hands it the
//!   frames of the process's GPU (`crate::gpu`), copied down to planes ([`Decoded::into_host`]).
//!   One keyframe of a still is one decode on the GPU and one copy of its planes; what runs on
//!   the CPU is the scaling and the colour conversion of the small picture.
//! - **Every clip, every chroma.** 4:2:0 and 4:4:4 decode the same way; there is no other
//!   decoder.
//! - **A refusal** comes back as [`StillError::Decode`] with its sentence, so the card says why
//!   ("Can't play" and the sentence); nothing falls back.
//!
//! Call them off the UI thread: the first still of a process loads the driver and every still
//! retains the decoder's context, as an open clip does.

use std::cell::Cell;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub use bsp_media::RgbaImage;
use bsp_media::{Frame, MediaError, Mp4File, StillDecoder, VideoConfig};
use bsp_model::time::TimeSpan;

use crate::decoder::{Decoded, Decoder};
use crate::error::DecodeError;
use crate::gpu::{Gpu, process};

/// Frames a still holds at once: bsp-media takes each as it comes. Our bound.
const STILL_FRAMES: usize = 4;

/// Whose still decodes now ([`turn`]).
static TURN: Mutex<()> = Mutex::new(());

/// Waits for the stills before this one: an open decoder takes memory for itself (measured with
/// AMF on a Radeon, HEVC at 1440p: 250 MB each), and opening a clip asks for several at once.
fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why a still was not made.
#[derive(Debug)]
pub enum StillError {
    /// The file: missing, unreadable, damaged, without video.
    Media(MediaError),
    /// The GPU's decoder: refused the clip, or failed (its sentence is the user's).
    Decode(DecodeError),
}

impl std::fmt::Display for StillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Media(error) => error.fmt(f),
            Self::Decode(error) => f.write_str(error.sentence()),
        }
    }
}

impl std::error::Error for StillError {}

/// `bsp_media::thumbnail_with` on the process's GPU (module doc).
pub fn thumbnail(
    path: &Path,
    at: TimeSpan,
    earliest: TimeSpan,
    max_width: u32,
) -> Result<RgbaImage, StillError> {
    thumbnail_on(&process().map_err(StillError::Decode)?, path, at, earliest, max_width)
}

/// [`thumbnail`] on `gpu`.
pub fn thumbnail_on(
    gpu: &Gpu,
    path: &Path,
    at: TimeSpan,
    earliest: TimeSpan,
    max_width: u32,
) -> Result<RgbaImage, StillError> {
    let _turn = turn();
    let seen = Cell::new(None);
    let made = bsp_media::thumbnail_with(path, at, earliest, max_width, |config| {
        Still::open(gpu, config, &seen)
    });
    made.map_err(|error| why(error, &seen))
}

/// `bsp_media::filmstrip_with` on the process's GPU (module doc).
pub fn filmstrip(path: &Path, count: usize, height: u32) -> Result<Vec<RgbaImage>, StillError> {
    let _turn = turn();
    let gpu = process().map_err(StillError::Decode)?;
    let seen = Cell::new(None);
    let made =
        bsp_media::filmstrip_with(path, count, height, |config| Still::open(&gpu, config, &seen));
    made.map_err(|error| why(error, &seen))
}

/// [`filmstrip`] of an open file (a copy's stream): it reads the keyframes from `file`, so it
/// waits on wherever the file's bytes come from, and so takes no [`turn`]: a slow network would
/// hold every other picture up.
pub fn filmstrip_from(
    file: &Mp4File,
    count: usize,
    height: u32,
) -> Result<Vec<RgbaImage>, StillError> {
    let gpu = process().map_err(StillError::Decode)?;
    let seen = Cell::new(None);
    let made =
        bsp_media::filmstrip_from(file, count, height, |config| Still::open(&gpu, config, &seen));
    made.map_err(|error| why(error, &seen))
}

/// The decoder's own error when it had one, the file's otherwise.
fn why(error: MediaError, seen: &Cell<Option<DecodeError>>) -> StillError {
    match seen.take() {
        Some(decode) => StillError::Decode(decode),
        None => StillError::Media(error),
    }
}

/// The decoder of one still; it keeps its error for [`why`], since bsp-media's recipe carries a
/// `MediaError`.
struct Still<'a> {
    decoder: Decoder,
    seen: &'a Cell<Option<DecodeError>>,
}

impl<'a> Still<'a> {
    fn open(
        gpu: &Gpu,
        config: &VideoConfig,
        seen: &'a Cell<Option<DecodeError>>,
    ) -> Result<Self, MediaError> {
        match Decoder::open(gpu, config, STILL_FRAMES) {
            Ok(decoder) => Ok(Self { decoder, seen }),
            Err(error) => Err(keep(seen, error)),
        }
    }

    fn kept<T>(&self, result: Result<T, DecodeError>) -> Result<T, MediaError> {
        result.map_err(|error| keep(self.seen, error))
    }
}

/// Keeps `error` for [`why`] and gives bsp-media its stand-in.
fn keep(seen: &Cell<Option<DecodeError>>, error: DecodeError) -> MediaError {
    tracing::info!(%error, "stills: the GPU's decoder did not give the picture");
    seen.set(Some(error));
    MediaError::VideoDecoder { stage: "the GPU's decoder", code: 0 }
}

impl StillDecoder for Still<'_> {
    fn prime(&mut self, _header: &[u8]) -> Result<(), MediaError> {
        let primed = self.decoder.prime();
        self.kept(primed)
    }

    fn send(&mut self, sample: &mut [u8], pts: i64) -> Result<(), MediaError> {
        let sent = self.decoder.send(sample, pts);
        self.kept(sent)
    }

    fn receive(&mut self) -> Result<Option<Frame>, MediaError> {
        let frame =
            self.decoder.receive().and_then(|decoded| decoded.map(Decoded::into_host).transpose());
        self.kept(frame)
    }

    fn drain(&mut self) -> Result<Option<Frame>, MediaError> {
        let frame =
            self.decoder.drain().and_then(|decoded| decoded.map(Decoded::into_host).transpose());
        self.kept(frame)
    }

    fn flush(&mut self) -> Result<(), MediaError> {
        let flushed = self.decoder.flush();
        self.kept(flushed)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn a_still_waits_for_the_one_before_it() {
        let before = turn();
        let (tell, told) = mpsc::channel();
        let ask = |name: &'static str, make: fn() -> bool| {
            let tell = tell.clone();
            std::thread::spawn(move || {
                assert!(make(), "{name}: there is no such clip");
                tell.send(name).unwrap();
            })
        };
        let asked = [
            ask("still", || thumbnail(missing_clip(), TimeSpan::ZERO, TimeSpan::ZERO, 8).is_err()),
            ask("still", || filmstrip(missing_clip(), 2, 8).is_err()),
        ];
        tell.send("before").unwrap();
        drop(before);
        for thread in asked {
            thread.join().unwrap();
        }
        assert_eq!(told.try_iter().collect::<Vec<_>>(), ["before", "still", "still"]);
    }

    fn missing_clip() -> &'static Path {
        Path::new("no such clip.mp4")
    }
}
