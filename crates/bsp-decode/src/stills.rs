//! Stills of a clip on the GPU's decoder: the library's pictures, the editor's first frames, its
//! film strip and the picture of a saved trim.
//!
//! - **One recipe.** bsp-media chooses the frames (a keyframe, or the exact frame) and keeps the
//!   scaling and the RGBA conversion (`bsp_media::thumbnail_with`); this module hands it the
//!   frames of the process's GPU (`crate::gpu`), copied down to planes ([`crate::Decoded::into_host`]).
//!   A still is one copy of its frame's planes, also behind an in point, where the frames before
//!   it are decoded and stay on the GPU; what runs on the CPU is the scaling and the colour
//!   conversion of the small picture.
//! - **Every clip, every chroma.** 4:2:0 and 4:4:4 decode the same way; there is no other
//!   decoder.
//! - **A refusal** comes back as [`StillError::Decode`] with its sentence, so the card says why
//!   ("Can't play" and the sentence); nothing falls back.
//!
//! Call them off the UI thread: the first still of a process loads the driver and every still
//! retains the decoder's context, as an open clip does.

use std::cell::Cell;
use std::path::Path;

pub use bsp_media::RgbaImage;
use bsp_media::{Frame, MediaError, Mp4File, StillDecoder, VideoConfig};
use bsp_model::time::TimeSpan;

use crate::decoder::{Decoder, Output, Wanted};
use crate::error::DecodeError;
use crate::gpu::{Gpu, process};

/// Frames a still holds at once: bsp-media takes each as it comes. Our bound.
const STILL_FRAMES: usize = 4;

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
    let seen = Cell::new(None);
    let made = bsp_media::thumbnail_with(path, at, earliest, max_width, |config| {
        Still::open(gpu, config, &seen)
    });
    made.map_err(|error| why(error, &seen))
}

/// `bsp_media::filmstrip_with` on the process's GPU (module doc).
pub fn filmstrip(path: &Path, count: usize, height: u32) -> Result<Vec<RgbaImage>, StillError> {
    let gpu = process().map_err(StillError::Decode)?;
    let seen = Cell::new(None);
    let made =
        bsp_media::filmstrip_with(path, count, height, |config| Still::open(&gpu, config, &seen));
    made.map_err(|error| why(error, &seen))
}

/// [`filmstrip`] of an open file (a copy's stream): it reads the keyframes from `file`, so it
/// waits on wherever the file's bytes come from.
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

    /// The frame of `wanted` among those that come out of `next`, in system memory.
    fn find(
        &mut self,
        wanted: i64,
        next: impl Fn(&mut Decoder, Wanted<'_>) -> Result<Option<Output>, DecodeError>,
    ) -> Result<Option<Frame>, DecodeError> {
        while let Some(output) = next(&mut self.decoder, &|pts| pts == wanted)? {
            if let Some(frame) = output.frame {
                return frame.into_host().map(Some);
            }
        }
        Ok(None)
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

    fn send(
        &mut self,
        sample: &mut [u8],
        pts: i64,
        wanted: i64,
    ) -> Result<Option<Frame>, MediaError> {
        let sent = self.decoder.send(sample, pts, &|pts| pts == wanted);
        let found = sent.and_then(|()| self.find(wanted, Decoder::receive));
        self.kept(found)
    }

    fn drain(&mut self, wanted: i64) -> Result<Option<Frame>, MediaError> {
        let found = self.find(wanted, Decoder::drain);
        self.kept(found)
    }

    fn flush(&mut self) -> Result<(), MediaError> {
        let flushed = self.decoder.flush();
        self.kept(flushed)
    }
}
