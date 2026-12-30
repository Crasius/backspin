//! Stills of a clip on the GPU's decoder: the library's pictures, the editor's first frames, its
//! film strip and the picture of a saved trim.
//!
//! - **One recipe.** bsp-media chooses the frames (a keyframe, or the exact frame behind an in
//!   point) and the size (`bsp_media::still`). This module decodes them on the process's GPUs
//!   ([`crate::open`]).
//! - **Made on the card.** The card averages and converts the frame and hands back the small picture
//!   alone (`bsp_gpu::Shrinker`): tens of KB per still in place of a frame of megabytes, and no
//!   conversion on the CPU.
//! - **A [`Maker`]** keeps what one still leaves for the next: the device, the shrinker and the
//!   decoder, which a clip of the same configuration takes over with a flush. It holds one decoder
//!   and its pictures, about 60 MB of video memory at 1440p, for as long as its owner keeps it: a
//!   worker opens one when its queue has work and drops it when the queue is empty. Nothing is kept
//!   behind the owner's back.
//! - **Many at once** ([`Maker::many`]). The stills of a queue overlap: while the card makes one, the
//!   next file is read. At most `bsp_gpu::IN_FLIGHT` wait for the card.
//! - **Every clip, every chroma.** 4:2:0 and 4:4:4 decode the same way; there is no other decoder.
//! - **A refusal** comes back as [`StillError::Decode`] with its sentence, so the card says why
//!   ("Can't play" and the sentence).
//!
//! Call them off the UI thread: a still waits for the card.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

use bsp_gpu::{Colours, GpuDevice, GpuError, IN_FLIGHT, PictureLease, Shrinker};
pub use bsp_media::RgbaImage;
use bsp_media::still::{self, Fit, Shown};
use bsp_media::{MediaError, Mp4File, VideoConfig};
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameSize;

use crate::decoder::{Decoded, Decoder};
use crate::error::DecodeError;
use crate::gpu::{self, Backend, Gpu};

/// Pictures a still holds at once beside the decoder's own: the one the card averages, for each still
/// in flight.
const HELD: usize = IN_FLIGHT + 1;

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

impl From<MediaError> for StillError {
    fn from(error: MediaError) -> Self {
        Self::Media(error)
    }
}

impl From<DecodeError> for StillError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

/// One still: the keyframe of the clip at `path` at or before `at`, or the frame at `at` itself when
/// that keyframe lies before `earliest` (an in point); at most `width` pixels wide.
#[derive(Clone, Copy, Debug)]
pub struct Still<'a> {
    pub path: &'a Path,
    pub at: TimeSpan,
    pub earliest: TimeSpan,
    pub width: u32,
}

/// [`Maker::still`] on the process's GPUs, for a caller that needs one.
pub fn thumbnail(
    path: &Path,
    at: TimeSpan,
    earliest: TimeSpan,
    width: u32,
) -> Result<RgbaImage, StillError> {
    Maker::new().still(Still { path, at, earliest, width })
}

/// [`thumbnail`] on `gpu`.
pub fn thumbnail_on(
    gpu: &Gpu,
    path: &Path,
    at: TimeSpan,
    earliest: TimeSpan,
    width: u32,
) -> Result<RgbaImage, StillError> {
    Maker::on(gpu.clone()).still(Still { path, at, earliest, width })
}

/// [`Maker::strip`] of the clip at `path` on the process's GPUs.
pub fn filmstrip(path: &Path, count: usize, height: u32) -> Result<Vec<RgbaImage>, StillError> {
    filmstrip_from(&Mp4File::open(path)?, count, height)
}

/// [`filmstrip`] of an open file (a copy's stream): it reads the keyframes from `file`, so it
/// waits on wherever the file's bytes come from.
pub fn filmstrip_from(
    file: &Mp4File,
    count: usize,
    height: u32,
) -> Result<Vec<RgbaImage>, StillError> {
    Maker::new().strip(file, count, height)
}

/// Makes stills one after the other (module doc).
pub struct Maker {
    /// The GPU the caller named; none for the process's ([`crate::open`]).
    gpu: Option<Gpu>,
    card: Option<Card>,
    decoder: Option<(VideoConfig, Decoder)>,
}

/// What makes the small pictures on the card.
struct Card {
    device: Arc<GpuDevice>,
    shrinker: Shrinker,
}

fn no_picture(error: &GpuError) -> DecodeError {
    tracing::warn!(%error, "stills: the card did not make the picture");
    let code = match error {
        GpuError::Call { source, .. } => i64::from(source.code().0),
        _ => 0,
    };
    DecodeError::Failed { backend: Backend::D3d11, call: "the small picture", code }
}

/// A still on its way: made already, or the next one the card hands back.
enum Made {
    Now(RgbaImage),
    OnTheCard,
}

impl Default for Maker {
    fn default() -> Self {
        Self::new()
    }
}

impl Maker {
    /// Stills on the process's GPUs; nothing is opened before the first.
    pub const fn new() -> Self {
        Self { gpu: None, card: None, decoder: None }
    }

    /// Stills on `gpu` and no other.
    pub const fn on(gpu: Gpu) -> Self {
        Self { gpu: Some(gpu), card: None, decoder: None }
    }

    /// One still.
    pub fn still(&mut self, still: Still<'_>) -> Result<RgbaImage, StillError> {
        let mut result = None;
        self.many([((), still)], &mut |(), made| result = Some(made));
        result.unwrap_or(Err(StillError::Media(MediaError::NoVideo)))
    }

    /// The stills in their order, several on the card at once; `made` hears each with its name. One
    /// that fails does not end the others.
    pub fn many<'a, T>(
        &mut self,
        stills: impl IntoIterator<Item = (T, Still<'a>)>,
        made: &mut dyn FnMut(T, Result<RgbaImage, StillError>),
    ) {
        let stills = stills.into_iter();
        let begin = |still: Still<'a>| move |maker: &mut Self| maker.begin(&still);
        self.run(stills.map(|(name, still)| (name, begin(still))), made);
    }

    /// `count` pictures of `file`, `height` pixels high, spread evenly over what it presents: the
    /// keyframe under each cell. Cells between two keyframes repeat the earlier one.
    pub fn strip(
        &mut self,
        file: &Mp4File,
        count: usize,
        height: u32,
    ) -> Result<Vec<RgbaImage>, StillError> {
        let cells = still::strip(file, count)?;
        let mut keys = cells.clone();
        keys.dedup();
        let mut pictures = Vec::with_capacity(keys.len());
        let begin = |key: usize| {
            move |maker: &mut Self| {
                maker.queue(file, Shown { key, frame: key }, Fit::Height(height))
            }
        };
        let jobs = keys.iter().map(|key| ((), begin(*key)));
        self.run(jobs, &mut |(), made| pictures.push(made));
        let pictures = pictures.into_iter().collect::<Result<Vec<RgbaImage>, StillError>>()?;
        let of = |cell: &usize| keys.iter().position(|key| key == cell);
        Ok(cells.iter().filter_map(|cell| pictures.get(of(cell)?).cloned()).collect())
    }

    /// Begins each job and hands the pictures on in the jobs' order, with at most
    /// [`IN_FLIGHT`] on the card.
    fn run<T, F>(
        &mut self,
        jobs: impl Iterator<Item = (T, F)>,
        made: &mut dyn FnMut(T, Result<RgbaImage, StillError>),
    ) where
        F: FnOnce(&mut Self) -> Result<Made, StillError>,
    {
        let mut waiting = VecDeque::with_capacity(IN_FLIGHT);
        for (name, begin) in jobs {
            if waiting.len() == IN_FLIGHT {
                self.hand_on(&mut waiting, made);
            }
            let ready = match begin(self) {
                Ok(Made::OnTheCard) => {
                    waiting.push_back(name);
                    continue;
                }
                Ok(Made::Now(picture)) => Ok(picture),
                Err(error) => Err(error),
            };
            // One that needs no card, or failed, comes after those before it.
            while !waiting.is_empty() {
                self.hand_on(&mut waiting, made);
            }
            made(name, ready);
        }
        while !waiting.is_empty() {
            self.hand_on(&mut waiting, made);
        }
    }

    /// Starts one still.
    fn begin(&mut self, still: &Still<'_>) -> Result<Made, StillError> {
        let file = Mp4File::open(still.path)?;
        let shown = still::shown(&file, still.at, still.earliest)?;
        self.queue(&file, shown, Fit::Width(still.width))
    }

    /// Decodes the frame `shown` of `file` and has the card make its small picture.
    fn queue(&mut self, file: &Mp4File, shown: Shown, fit: Fit) -> Result<Made, StillError> {
        let (index, track) = still::video(file)?;
        let config = &track.spec.as_video().ok_or(MediaError::NoVideo)?.config;
        let decoded = self.decode(file, index, config, shown)?;
        let info = config.info();
        match decoded {
            Decoded::Texture { picture, .. } => {
                let (width, height) = fit.of((picture.shown().width, picture.shown().height));
                let (kr, kb) = still::matrix(&info);
                let colours = Colours { kr, kb, full_range: info.full_range };
                self.shrink(&picture, FrameSize::new(width, height), colours)?;
                Ok(Made::OnTheCard)
            }
            other => Ok(Made::Now(still::to_rgba(&other.into_host()?, fit, &info))),
        }
    }

    fn shrink(
        &mut self,
        picture: &PictureLease,
        size: FrameSize,
        colours: Colours,
    ) -> Result<(), DecodeError> {
        let device = picture.device();
        let made = match self.card.take() {
            Some(card) if Arc::ptr_eq(&card.device, device) => Ok(card),
            _ => {
                Shrinker::new(device).map(|shrinker| Card { device: Arc::clone(device), shrinker })
            }
        };
        let card = self.card.insert(made.map_err(|error| no_picture(&error))?);
        let queued = card.shrinker.submit(&card.device, picture, size, colours);
        queued.map_err(|error| no_picture(&error))
    }

    /// The oldest still on the card, handed to `made`.
    fn hand_on<T>(
        &mut self,
        waiting: &mut VecDeque<T>,
        made: &mut dyn FnMut(T, Result<RgbaImage, StillError>),
    ) {
        let Some(name) = waiting.pop_front() else { return };
        let taken = match &mut self.card {
            Some(card) => card.shrinker.take(&card.device).map_err(|error| no_picture(&error)),
            None => Ok(None),
        };
        let lost =
            DecodeError::Failed { backend: Backend::D3d11, call: "a queued picture", code: 0 };
        let picture = taken.and_then(|taken| taken.ok_or(lost)).map(|(size, pixels)| RgbaImage {
            width: size.width,
            height: size.height,
            pixels,
        });
        if picture.is_err() {
            // A card that was reset fails the stills that were on it and no later one: the next opens
            // the device anew.
            (self.decoder, self.card) = (None, None);
        }
        made(name, picture.map_err(StillError::Decode));
    }

    /// The frame `shown` of the track: from its keyframe on, only that one taken out. A decoder that
    /// failed is not kept.
    fn decode(
        &mut self,
        file: &Mp4File,
        index: usize,
        config: &VideoConfig,
        shown: Shown,
    ) -> Result<Decoded, StillError> {
        let mut decoder = match self.decoder.take() {
            Some((own, mut decoder)) if own == *config => {
                decoder.flush()?;
                decoder
            }
            _ => match &self.gpu {
                Some(gpu) => Decoder::textures(gpu, config, HELD)?,
                None => gpu::open(config, HELD)?.0,
            },
        };
        decoder.prime()?;
        let wanted = i64::try_from(shown.frame).unwrap_or(i64::MAX);
        let is_wanted = |pts| pts == wanted;
        let (mut sample, mut found) = (Vec::new(), None);
        for at in shown.key..=shown.frame {
            file.read_sample(index, at, &mut sample)?;
            decoder.send(&mut sample, i64::try_from(at).unwrap_or(i64::MAX), &is_wanted)?;
            while let Some(output) = decoder.receive(&is_wanted)? {
                found = found.or(output.frame);
            }
        }
        while found.is_none() {
            let Some(output) = decoder.drain(&is_wanted)? else { break };
            found = output.frame;
        }
        self.decoder = Some((config.clone(), decoder));
        let backend = self.gpu.as_ref().map_or(Backend::D3d11, Gpu::backend);
        let call = "the requested frame";
        Ok(found.ok_or(DecodeError::Failed { backend, call, code: 0 })?)
    }
}
