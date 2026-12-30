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
//!   next file is read. At most `bsp_gpu::IN_FLIGHT` wait for the card, under their names (`queue`).
//! - **Every clip, every chroma.** 4:2:0 and 4:4:4 decode the same way; there is no other decoder.
//! - **A refusal** comes back as [`StillError::Decode`] with its sentence, so the card says why
//!   ("Can't play" and the sentence).
//!
//! Call them off the UI thread: a still waits for the card.

mod queue;

use std::path::Path;
use std::sync::Arc;

use bsp_gpu::{Colours, GpuDevice, GpuError, IN_FLIGHT, PictureLease, Shrinker};
pub use bsp_media::RgbaImage;
use bsp_media::still::{self, Fit, Shown};
use bsp_media::{MediaError, Mp4File, VideoConfig};
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameSize;

use crate::contract::check;
use crate::decoder::{Decoded, Decoder};
use crate::error::DecodeError;
use crate::gpu::{self, Backend, Gpu};
use queue::{Made as Heard, Press, Queue};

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

/// A frame on the card and the small picture it is to become.
struct Piece {
    picture: PictureLease,
    size: FrameSize,
    colours: Colours,
}

/// What a still's frame came as: on the card, or in memory and made small there already.
enum Found {
    OnTheCard(Piece),
    Made(RgbaImage),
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
        made: Heard<'_, T>,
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
            move |maker: &mut Self| maker.find(file, Shown { key, frame: key }, Fit::Height(height))
        };
        let jobs = keys.iter().map(|key| ((), begin(*key)));
        self.run(jobs, &mut |(), made| pictures.push(made));
        let pictures = pictures.into_iter().collect::<Result<Vec<RgbaImage>, StillError>>()?;
        let of = |cell: &usize| keys.iter().position(|key| key == cell);
        Ok(cells.iter().filter_map(|cell| pictures.get(of(cell)?).cloned()).collect())
    }

    /// Decodes each job's frame and hands the pictures on in the jobs' order, several of them on the
    /// card at once.
    fn run<T, F>(&mut self, jobs: impl Iterator<Item = (T, F)>, made: Heard<'_, T>)
    where
        F: FnOnce(&mut Self) -> Result<Found, StillError>,
    {
        let mut queue = Queue::new(made);
        for (name, begin) in jobs {
            match begin(self) {
                Ok(Found::OnTheCard(piece)) => queue.put(self, name, piece),
                Ok(Found::Made(picture)) => queue.pass(self, name, Ok(picture)),
                Err(error) => queue.pass(self, name, Err(error)),
            }
        }
        queue.finish(self);
    }

    /// Starts one still.
    fn begin(&mut self, still: &Still<'_>) -> Result<Found, StillError> {
        let file = Mp4File::open(still.path)?;
        let shown = still::shown(&file, still.at, still.earliest)?;
        self.find(&file, shown, Fit::Width(still.width))
    }

    /// Decodes the frame `shown` of `file` for a small picture of the size `fit`.
    fn find(&mut self, file: &Mp4File, shown: Shown, fit: Fit) -> Result<Found, StillError> {
        let (index, track) = still::video(file)?;
        let config = &track.spec.as_video().ok_or(MediaError::NoVideo)?.config;
        check(file, index)?;
        let decoded = self.decode(file, index, config, shown)?;
        let info = config.info();
        match decoded {
            Decoded::Texture { picture, .. } => {
                let (width, height) = fit.of((picture.shown().width, picture.shown().height));
                let (kr, kb) = still::matrix(&info);
                let colours = Colours { kr, kb, full_range: info.full_range };
                let size = FrameSize::new(width, height);
                Ok(Found::OnTheCard(Piece { picture, size, colours }))
            }
            other => Ok(Found::Made(still::to_rgba(&other.into_host()?, fit, &info))),
        }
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
            if at == shown.key {
                file.read_start(index, at, &mut sample)?;
            } else {
                file.read_sample(index, at, &mut sample)?;
            }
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

impl Press for Maker {
    type Piece = Piece;

    /// The card's buffers lie on one device: a picture on another waits for all of them to leave.
    fn has_room(&self, piece: &Piece) -> bool {
        self.card.as_ref().is_none_or(|card| {
            Arc::ptr_eq(&card.device, piece.picture.device()) && card.shrinker.has_room(piece.size)
        })
    }

    fn put(&mut self, Piece { picture, size, colours }: Piece) -> Result<(), DecodeError> {
        let device = picture.device();
        let made = match self.card.take() {
            Some(card) if Arc::ptr_eq(&card.device, device) => Ok(card),
            _ => {
                Shrinker::new(device).map(|shrinker| Card { device: Arc::clone(device), shrinker })
            }
        };
        let card = self.card.insert(made.map_err(|error| no_picture(&error))?);
        let queued = card.shrinker.submit(&card.device, &picture, size, colours);
        queued.map_err(|error| no_picture(&error))
    }

    fn take(&mut self) -> Result<RgbaImage, DecodeError> {
        let lost =
            DecodeError::Failed { backend: Backend::D3d11, call: "a queued picture", code: 0 };
        let card = self.card.as_mut().ok_or(lost)?;
        let taken = card.shrinker.take(&card.device).map_err(|error| no_picture(&error))?;
        let (FrameSize { width, height }, pixels) = taken.ok_or(lost)?;
        Ok(RgbaImage { width, height, pixels })
    }

    /// A card that was reset fails the stills that were on it and no later one: the next opens the
    /// device anew.
    fn clear(&mut self) {
        (self.decoder, self.card) = (None, None);
    }
}
