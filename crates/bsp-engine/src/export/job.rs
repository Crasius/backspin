//! What an export is asked for and what it says back: the job, its progress, its report and
//! its failures. The words of `bsp_ipc::protocol::export` mirror these; `bsp-recorder`'s worker
//! maps one to the other, so the engine links no IPC.

use std::io;
use std::path::PathBuf;

use bsp_decode::DecodeError;
use bsp_media::MediaError;
use bsp_model::clip::overlay::films::FilmId;
use bsp_model::clip::{Trim, VideoCodec};
use bsp_model::settings::{GpuChoice, Limit, Picture, Plan, RateCap, RateControl};
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize};

use super::fit;

/// One export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// The clip's video.
    pub source: PathBuf,
    /// The new file, under a free name. Its folder is made when it is not there.
    pub destination: PathBuf,
    /// The part to take: the frames presented at `start` through `end`, as Trim names them;
    /// `None` is everything the clip presents.
    pub range: Option<Trim>,
    pub video: Video,
    pub sound: Sound,
    /// What lies over the clip, to burn in: what add-ons draw there (`super::pass::layers`) and the films
    /// the user laid over it (`super::source::films`).
    pub layers: Option<PathBuf>,
    /// The settings' GPU; `None` takes the high-performance one.
    pub adapter: Option<GpuChoice>,
}

/// The picture a job asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Video {
    /// The clip's own codec, size, frame rate and measured bitrate.
    AsSource,
    /// A preset's values, resolved against the file with `bsp_model::settings::plan`.
    Preset { codec: VideoCodec, limit: Limit, picture: Picture, frame_rate: RateCap },
    /// A re-encode in place: resolved with `bsp_model::settings::Recode::plan`. Its
    /// result replaces a library clip, so a 4:4:4 clip is refused as for [`Video::AsSource`].
    Recode { codec: VideoCodec, rate: RateControl, lines: Option<u32>, fps: Option<u32> },
    /// The clip's picture as bytes, whatever its codec, depth and chroma (`keep`): nothing is
    /// decoded, so no layer is burnt in and no graphics card is asked.
    Keep,
}

/// The sound a job asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sound {
    /// The tracks as bytes. One flag per audio track of the clip in file order; a track past
    /// the list's end is kept.
    Copy { keep: Vec<bool> },
    /// One mixed stereo AAC track at `bitrate` (`mix`). One gain per audio track in file order,
    /// in percent; 0 leaves a track out, a track past the list's end is mixed unchanged.
    Mix { bitrate: Bitrate, gains: Vec<u16> },
}

/// What an export is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Reading and mixing the sound; only a job that keeps the clip's picture has this step.
    Reading,
    /// Decoding and encoding the frames; the sound is mixed beside it.
    Encoding,
    /// Writing the file.
    Writing,
}

/// How far a step of an export is: `frames_done` of `frames`. While reading they are the share
/// of the sound that is mixed, in the same unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub step: Step,
    /// The encode pass, from 1; above 1 the pass before did not fit the job's size.
    pub pass: u8,
    pub frames_done: u64,
    pub frames: u64,
}

/// What [`super::run`] tells while it works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The job is resolved against the file: what the first pass makes, and of how many frames.
    Started {
        plan: Plan,
        frames: u64,
    },
    Progress(Progress),
}

/// Where the time of an export went, summed over its frames and its passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timings {
    /// Waiting for the card's turn and opening its decoder, its encoder and the pass between them.
    pub open: TimeSpan,
    /// Reading the clip's samples, giving them to the card's decoder and the changed layers to its
    /// memory, and waiting for either.
    pub decode: TimeSpan,
    /// Drawing the layers, on a thread beside it.
    pub paint: TimeSpan,
    /// Giving the card the new pictures and the encoder its frames, and the waits for the encoder.
    pub encode: TimeSpan,
    /// Decoding, mixing and encoding the sound, on a thread beside it.
    pub mix: TimeSpan,
    /// Writing the file from the spool and the sound.
    pub write: TimeSpan,
}

/// A finished export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    /// The new file's frames.
    pub frames: u64,
    /// The new file's presented length.
    pub duration: TimeSpan,
    /// How long the export took.
    pub elapsed: TimeSpan,
    pub bytes: ByteSize,
    /// The encode passes: 1, more for a size the first did not fit, 0 for a kept picture.
    pub passes: u8,
    /// What the job was resolved to.
    pub plan: Plan,
    /// The encoded video of each pass in bytes, the last being the one written; a slot of a
    /// pass that was not made is 0.
    pub pass_bytes: [u64; fit::MAX_PASSES as usize],
    /// The pictures of layers drawn: one that looks as on the frame before is not drawn again.
    pub rasters: u64,
    pub timings: Timings,
}

/// Why an export did not finish. The app words each for the user (UW-03).
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("the export was cancelled")]
    Cancelled,
    /// "Save with overlay" or a re-encode of a 4:4:4 clip: its result is a library clip, which
    /// must not lose the chroma its source has (`super::fit`). A preset exports such a clip in
    /// 4:2:0.
    #[error("a 4:4:4 clip cannot be encoded again as a library clip")]
    FullChroma,
    /// A 10-bit clip: the blend and the encoder input are eight-bit.
    #[error("a 10-bit clip cannot be exported")]
    TenBit,
    /// The clip's picture lacks what the export needs; the word names it.
    #[error("the clip has not {0}")]
    Picture(&'static str),
    /// The clip's sound lacks what a mixed track needs; the word names it.
    #[error("the clip's sound has not {0}")]
    Sound(&'static str),
    /// The part is too long for the job's size: not even the smallest picture fits.
    #[error("{length} is too long for {limit}")]
    TooLong { length: TimeSpan, limit: ByteSize },
    /// No pass got under the job's size.
    #[error("the encoder made {bytes} for a limit of {limit}")]
    TooLarge { bytes: ByteSize, limit: ByteSize },
    /// The file with the layers of add-ons could not be read.
    #[error("the layers of the add-ons: {0}")]
    Layers(#[source] io::Error),
    /// A film the user laid over the clip is gone or does not read, or the graphics card does not decode it.
    #[error("the film {id}: {source}")]
    Film {
        id: FilmId,
        #[source]
        source: Box<ExportError>,
    },
    /// The file of a still picture among the films.
    #[error("a still picture: {0}")]
    Still(#[source] io::Error),
    /// The destination's folder is not there and could not be made.
    #[error("the destination's folder cannot be made: {0}")]
    Destination(#[source] io::Error),
    /// The clip could not be read, or the new file not be written.
    #[error(transparent)]
    Media(#[from] MediaError),
    /// The graphics card does not decode the clip, or its decoder failed: refused at
    /// the decoder's open, before anything is read.
    #[error("the graphics card's decoder: {0}")]
    Decode(#[from] DecodeError),
    /// The temp file of the encoded video could not be written or read.
    #[error("the encoded video could not be kept: {0}")]
    Write(#[source] io::Error),
    #[error("the graphics card: {0}")]
    Gpu(String),
    /// The graphics card was reset or taken away while the export was on it, twice
    /// (`super::control`).
    #[error("the graphics card went away: {0}")]
    CardLost(String),
    /// The wait for the card's turn among other exports failed.
    #[error("the wait for the graphics card: {0}")]
    Wait(#[source] io::Error),
    /// The graphics card's encoder does not make the job's codec.
    #[error("the graphics card does not encode {}", .0.label())]
    NoCodec(VideoCodec),
    /// No encoder session: no encoder, an old driver, every session taken.
    #[error("no encoder: {0}")]
    NoEncoder(String),
    #[error("the encoder: {0}")]
    Encoder(String),
    /// The mixed track's AAC encoder failed.
    #[error("the mixed sound track: {0}")]
    Mix(String),
    /// A thread beside the pictures, the layers' or the sound's, did not start or ended without its
    /// result.
    #[error("a thread of the export: {0}")]
    Thread(String),
    /// The decoder ended with fewer frames than the part has.
    #[error("the decoder gave {decoded} of the part's {wanted} frames")]
    Frames { decoded: u64, wanted: u64 },
}

/// What kind of failure an [`ExportError`] is, for the side that words it for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Cancelled,
    /// "Save with overlay" or a re-encode of a 4:4:4 clip.
    FullChroma,
    TenBit,
    /// The graphics card does not decode the clip, or its decoder failed; the error says which
    /// and has the user's sentence (`DecodeError::sentence`).
    Undecodable(DecodeError),
    NoEncoder,
    /// The graphics card does not encode the job's codec.
    NoCodec,
    /// The part does not fit the job's size.
    TooLong,
    /// The destination's folder cannot be made.
    Destination,
    DiskFull,
    /// The clip could not be read or decoded.
    Source,
    /// This film over the clip could not.
    Film(FilmId),
    Other,
}

impl From<bsp_gpu::GpuError> for ExportError {
    fn from(error: bsp_gpu::GpuError) -> Self {
        Self::Gpu(error.to_string())
    }
}

impl ExportError {
    /// The same of the film `id`. An export that was cancelled there was cancelled.
    pub(crate) fn of_film(self, id: FilmId) -> Self {
        match self {
            Self::Cancelled => Self::Cancelled,
            error => Self::Film { id, source: Box::new(error) },
        }
    }

    pub fn cause(&self) -> Cause {
        // ERROR_HANDLE_DISK_FULL and ERROR_DISK_FULL.
        let is_full = |error: &io::Error| {
            error.kind() == io::ErrorKind::StorageFull
                || matches!(error.raw_os_error(), Some(39 | 112))
        };
        match self {
            Self::Cancelled => Cause::Cancelled,
            Self::FullChroma => Cause::FullChroma,
            Self::Film { id, .. } => Cause::Film(*id),
            Self::TenBit => Cause::TenBit,
            Self::Decode(DecodeError::Damaged) => Cause::Source,
            Self::Decode(error) => Cause::Undecodable(*error),
            Self::NoEncoder(_) => Cause::NoEncoder,
            Self::NoCodec(_) => Cause::NoCodec,
            Self::TooLong { .. } | Self::TooLarge { .. } => Cause::TooLong,
            Self::Write(source)
            | Self::Destination(source)
            | Self::Media(MediaError::Io { source, .. })
                if is_full(source) =>
            {
                Cause::DiskFull
            }
            Self::Destination(_) => Cause::Destination,
            Self::Media(_) | Self::Picture(_) | Self::Sound(_) => Cause::Source,
            Self::Write(_)
            | Self::Layers(_)
            | Self::Still(_)
            | Self::Gpu(_)
            | Self::CardLost(_)
            | Self::Wait(_)
            | Self::Encoder(_)
            | Self::Mix(_)
            | Self::Thread(_)
            | Self::Frames { .. } => Cause::Other,
        }
    }
}
