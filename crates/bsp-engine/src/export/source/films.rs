//! The films of an export: the pictures and the video the user laid over the clip
//! (`bsp_draw::reel::Film`), opened before anything is encoded.
//!
//! - **Frozen.** Which films there are, where and when, stands in the layers' file, as the clip had it when the
//!   export was asked for. Their own files are opened when it begins. One that is gone or does not read
//!   ends the export and is named ([`ExportError::Film`]): a video without it would look finished
//!   and is not. One that shows nowhere in the part is not looked for.
//! - **By the new video's time** ([`times`]). A film shows the picture of the moment each *new* frame stands
//!   for, reckoned from the new rate and the part's start. So a film of 60 pictures a second shows each of
//!   them once in a new video of 60, whatever rate the clip has. What add-ons drew stays with the clip's
//!   frame it was drawn for.
//! - **Which picture that is** says `bsp_media::Track::shown_at`, for the player as well.
//! - Everything here is read and reckoned once an export, however many passes it takes
//!   (`crate::export::pass::films`).

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use bsp_draw::reel::{self, Reel};
use bsp_gpu::Stands;
use bsp_media::MediaTime;
use bsp_model::clip::overlay::films::FilmId;
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameSize;

use super::Clip;
use crate::export::ExportError;
use crate::export::fit::Target;

/// The most pixels a side a still picture has: a file that says more is not one the app took.
const LARGEST: u32 = 4_096;

/// One film, opened (module doc).
pub(crate) struct Film {
    pub id: FilmId,
    /// Its place among all that lies over the clip, 0 the lowest.
    pub place: usize,
    pub stands: Stands,
    pub source: Source,
    /// The number of its picture on each frame of the new video, none where it does not show. A still
    /// picture's is 0; a video's never descend.
    pub pictures: Vec<Option<usize>>,
}

/// Where a film's pictures come from.
pub(crate) enum Source {
    /// Red, green, blue and alpha, the colours not weighted with it.
    Still { size: FrameSize, pixels: Vec<u8> },
    /// The video, its part the pictures from the first that shows to the last.
    Video(Box<Clip>),
}

/// When each frame of the new video shows, in the clip's own time.
pub(crate) fn times(clip: &Clip, target: &Target) -> Vec<TimeSpan> {
    let frames = 0..target.pick.frames();
    if !target.paced {
        return frames.map(|frame| clip.presented_at(clip.first + frame)).collect();
    }
    let (start, rate) = (clip.shown().0, target.plan.frame_rate);
    let after = |frame: usize| {
        let ticks = i64::try_from(frame).unwrap_or(i64::MAX).saturating_mul(rate.den.into());
        MediaTime::new(ticks, rate.num).as_span()
    };
    frames.map(|frame| start + after(frame)).collect()
}

impl Film {
    /// The films of `reel` that show in a new video of `clip`, the lowest first.
    pub(crate) fn all(reel: &Reel, clip: &Clip, target: &Target) -> Result<Vec<Self>, ExportError> {
        if reel.films.is_empty() {
            return Ok(Vec::new());
        }
        let times = times(clip, target);
        let mut films = Vec::new();
        for (number, film) in reel.films.iter().enumerate() {
            let own = |at: &TimeSpan| film.time_at(at.as_hns()).map(TimeSpan::from_hns);
            let own: Vec<Option<TimeSpan>> = times.iter().map(own).collect();
            if own.iter().all(Option::is_none) {
                continue;
            }
            let opened = match film.source {
                reel::Source::Picture => still(&film.file, &own).map(Some),
                reel::Source::Video { .. } => video(&film.file, &own),
            };
            let id = FilmId::from_u32(film.id);
            let opened = opened.map_err(|error| error.of_film(id))?;
            if let (Some((source, pictures)), Some(place)) = (opened, reel.place_of_film(number)) {
                let stands = stands(film, reel.size, clip.size());
                films.push(Self { id, place, stands, source, pictures });
            }
        }
        Ok(films)
    }
}

/// Where `film` stands on a picture of `frame`, from its place on one of `whole`.
#[expect(clippy::cast_precision_loss, reason = "a side has at most 16384 pixels")]
fn stands(film: &reel::Film, whole: [f32; 2], frame: FrameSize) -> Stands {
    let frame = [frame.width as f32, frame.height as f32];
    let scale = [0, 1].map(|axis| frame[axis] / whole[axis]);
    let size = [0, 1].map(|axis| film.stands.size[axis] * scale[axis]);
    let corner =
        [0, 1].map(|axis| film.stands.middle[axis].mul_add(frame[axis], -size[axis] / 2.0));
    Stands { corner, size, radius: film.round * scale[1] }
}

/// What a film's file gives: its source and the number of its picture on each new frame.
type Opened = (Source, Vec<Option<usize>>);

/// The video at `file` with its pictures at `times` of its own; `None` when it has none then.
fn video(file: &Path, times: &[Option<TimeSpan>]) -> Result<Option<Opened>, ExportError> {
    let whole = Clip::find(file, None)?;
    bsp_decode::check(&whole.file, whole.video).map_err(ExportError::Decode)?;
    let pictures: Vec<Option<usize>> =
        times.iter().map(|at| whole.track.shown_at((*at)?)).collect();
    let shown = || pictures.iter().flatten().copied();
    let (Some(first), Some(last)) = (shown().min(), shown().max()) else { return Ok(None) };
    let key = whole.track.keyframe_at_or_before(first);
    let key = key.ok_or(ExportError::Picture("a keyframe before its first frame"))?;
    let clip = Clip { key, first, last, ..whole };
    Ok(Some((Source::Video(Box::new(clip)), pictures)))
}

/// The PNG at `file`, on where `times` has one.
fn still(file: &Path, times: &[Option<TimeSpan>]) -> Result<Opened, ExportError> {
    let file = File::open(file).map_err(ExportError::Still)?;
    let (size, pixels) =
        png(BufReader::new(file)).map_err(|error| ExportError::Still(error.into()))?;
    let pictures = times.iter().map(|at| at.map(|_| 0)).collect();
    Ok((Source::Still { size, pixels }, pictures))
}

/// The size and the pixels of a PNG, whatever kind it is: red, green, blue and alpha of eight bits.
fn png(from: BufReader<File>) -> Result<(FrameSize, Vec<u8>), png::DecodingError> {
    use png::{ColorType, DecodingError, Transformations};
    let mut decoder = png::Decoder::new(from);
    decoder.set_transformations(Transformations::normalize_to_color8() | Transformations::ALPHA);
    let mut reader = decoder.read_info()?;
    let (width, height) = reader.info().size();
    let bytes = reader.output_buffer_size().filter(|_| width.max(height) <= LARGEST);
    let mut pixels = vec![0; bytes.ok_or(DecodingError::LimitsExceeded)?];
    let read = reader.next_frame(&mut pixels)?;
    if read.color_type == ColorType::GrayscaleAlpha {
        let pairs = pixels.as_chunks::<2>().0;
        pixels = pairs.iter().flat_map(|[grey, alpha]| [*grey, *grey, *grey, *alpha]).collect();
    }
    Ok((FrameSize::new(width, height), pixels))
}
