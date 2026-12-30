//! What the graphics card cannot do itself: a hardware decoder behind Windows' decoder interface
//! takes one picture at a time, with its parameters and the pictures it refers to. This module
//! reads the headers of a sample (`bsp_media::codec`), keeps the reference pictures and says what
//! the card has to do ([`Step`]), for all three codecs and any vendor's card.
//!
//! - **Pictures live in slots** of the decoder's array, named by their number. A slot is free again
//!   once no reference points at it and its picture was shown: one that is used is copied out right
//!   then.
//! - **One sample, one shown picture.** AV1 may put hidden frames into a sample and show one of them
//!   later without decoding (`show_existing_frame`); then the sample has other steps before its
//!   picture, or none. A sample whose picture is not whole, or that shows none or two, is an error.
//! - **Pictures that are shown later than others behind them** (HEVC, H.264). A sample is then what
//!   `bsp_media::Mp4File::read_sample` gives for a frame: all the pictures it needs, several or none. They
//!   are decoded, and of those that wait ([`Waiting`]) the first in the order shown goes out. More than
//!   the stream says may wait are an error: pictures would come out late and nobody would know.
//! - **A keyframe that others lead** starts a stream as any other. The container leaves those that lead it
//!   out then (`bsp_media::Mp4File::read_start`); one that comes all the same is an error.
//! - **After an error** the stream waits for a keyframe: what the sample would have left behind is
//!   missing, and a picture that refers to it would come out wrong and say nothing.
//! - **Every start is the same.** [`Stream::new`] reads the clip's own parameter sets; one that was
//!   replaced on the way does not outlive a seek, nor get into the next clip of the same decoder.
//! - **No GPU here.** The three streams are plain state, so their tests run on the fixtures without
//!   a card. A sample that contradicts its stream is an error, never a panic (RS-DONT-04): the
//!   caller skips on to the next keyframe.
//! - **What is not represented is refused** ([`StreamError::Refused`]): a card takes any parameters and
//!   says nothing when its picture is not the one the video means, so whatever the parameters here
//!   cannot carry ends the clip with its reason, wherever in the stream it stands.

mod av1;
mod h264;
mod hevc;
#[cfg(test)]
mod tests;

use std::ops::Range;

use bsp_media::codec::av1::Chroma;
use bsp_media::{MediaError, VideoConfig};
use bsp_model::clip::VideoCodec;

use crate::error::Refusal;
use crate::platform::d3d11::dxva;

/// Why a stream or one of its samples gives no picture.
#[derive(Debug)]
pub(crate) enum StreamError {
    /// It does not read, or contradicts itself: from the next keyframe on it may go on.
    Broken(MediaError),
    /// It asks for what is not decoded here (module doc).
    Refused(Refusal),
}

impl From<MediaError> for StreamError {
    /// What the headers' readers do not support is no damage.
    fn from(error: MediaError) -> Self {
        match error {
            MediaError::Unsupported(what) => {
                tracing::info!(what, "decode: refused");
                Self::Refused(Refusal::Kind)
            }
            other => Self::Broken(other),
        }
    }
}

impl From<Refusal> for StreamError {
    fn from(why: Refusal) -> Self {
        Self::Refused(why)
    }
}

/// One picture for the card.
pub(crate) struct Picture {
    pub parameters: Parameters,
    pub matrices: Option<Matrices>,
    /// Where its slices or tiles lie in the sample.
    pub slices: Vec<Slice>,
    /// The slot it is decoded into.
    pub slot: u8,
}

/// The parameters of one picture, as the driver takes them.
pub(crate) enum Parameters {
    Av1(dxva::Av1Parameters),
    Hevc(dxva::HevcParameters),
    /// HEVC with the range extension: 4:4:4 and more than 10 bits.
    HevcRange(dxva::HevcRangeParameters),
    H264(dxva::H264Parameters),
}

#[expect(clippy::large_enum_variant, reason = "one at a time on the way to the driver's buffer")]
pub(crate) enum Matrices {
    Hevc(dxva::HevcMatrices),
    H264(dxva::H264Matrices),
}

/// One slice (HEVC, H.264: a NAL unit without its length) or one tile (AV1) of a sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Slice {
    pub bytes: Range<usize>,
    /// AV1: the tile's row and column.
    pub tile: (u16, u16),
}

/// What the card does for a sample, in order.
pub(crate) enum Step {
    Decode(Box<Picture>),
    /// The sample's picture is the one in this slot.
    Show(u8),
}

impl Step {
    /// Whether the card adds film grain to the picture (AV1).
    pub(crate) fn has_grain(&self) -> bool {
        let Self::Decode(picture) = self else { return false };
        matches!(&picture.parameters, Parameters::Av1(p) if { p.film_grain.flags } & 1 == 1)
    }
}

/// The headers and references of one stream (module doc).
pub(crate) enum Stream {
    Av1(Box<av1::Av1Stream>),
    Hevc(Box<hevc::HevcStream>),
    H264(Box<h264::H264Stream>),
}

impl Stream {
    /// The stream `config` describes, as after its decoder header.
    pub(crate) fn of(config: &VideoConfig) -> Result<Self, StreamError> {
        Self::new(config.codec(), config.decoder_header())
    }

    /// The stream that starts with the decoder header `header`.
    pub(crate) fn new(codec: VideoCodec, header: &[u8]) -> Result<Self, StreamError> {
        Ok(match codec {
            VideoCodec::Av1 => Self::Av1(Box::new(av1::Av1Stream::new(header)?)),
            VideoCodec::Hevc => Self::Hevc(Box::new(hevc::HevcStream::new(header)?)),
            VideoCodec::H264 => Self::H264(Box::new(h264::H264Stream::new(header)?)),
        })
    }

    /// The slots the stream needs: its references, the pictures that wait to be shown and the one that is
    /// decoded.
    pub(crate) fn slots(&self) -> u8 {
        match self {
            Self::Av1(_) => av1::Av1Stream::slots(),
            Self::Hevc(stream) => stream.slots(),
            Self::H264(stream) => stream.slots(),
        }
    }

    /// The size the pictures are coded in, before cropping.
    pub(crate) fn coded_size(&self) -> (u32, u32) {
        match self {
            Self::Av1(stream) => stream.coded_size(),
            Self::Hevc(stream) => stream.coded_size(),
            Self::H264(stream) => stream.coded_size(),
        }
    }

    /// The first sample of a picture that is shown.
    pub(crate) fn origin(&self) -> (u32, u32) {
        match self {
            Self::Av1(_) => (0, 0),
            Self::Hevc(stream) => stream.origin(),
            Self::H264(stream) => stream.origin(),
        }
    }

    /// Reads one MP4 sample and says what the card has to do for it. After an error the next one is a
    /// keyframe (module doc).
    pub(crate) fn read(&mut self, sample: &[u8]) -> Result<Vec<Step>, StreamError> {
        let steps = match self {
            Self::Av1(stream) => stream.read(sample),
            Self::Hevc(stream) => stream.read(sample),
            Self::H264(stream) => stream.read(sample),
        };
        steps.inspect_err(|_| self.flush())
    }

    /// Forgets the references; the next sample starts at a keyframe.
    pub(crate) fn flush(&mut self) {
        match self {
            Self::Av1(stream) => stream.flush(),
            Self::Hevc(stream) => stream.flush(),
            Self::H264(stream) => stream.flush(),
        }
    }
}

/// The pictures that were decoded and not shown yet, each with its place in the order shown: how often the
/// count of the order began anew before it, and its picture order.
#[derive(Debug, Default)]
struct Waiting {
    round: u64,
    pictures: Vec<((u64, i32), u8)>,
}

impl Waiting {
    /// The count begins anew: whatever comes now is shown after all that waits.
    fn restart(&mut self) {
        self.round += 1;
    }

    fn put(&mut self, order: i32, slot: u8) {
        self.pictures.push(((self.round, order), slot));
    }

    fn slots(&self) -> impl Iterator<Item = u8> {
        self.pictures.iter().map(|(_, slot)| *slot)
    }

    /// The picture that is shown first, once all that a sample holds were decoded; `most` may wait
    /// behind it.
    fn show(&mut self, most: u8) -> Result<Step, MediaError> {
        let first = (0..self.pictures.len()).min_by_key(|at| self.pictures.get(*at).map(|p| p.0));
        let first = first.ok_or(MediaError::Malformed("a sample without a picture"))?;
        let (_, slot) = self.pictures.swap_remove(first);
        if self.pictures.len() > usize::from(most) {
            return Err(MediaError::Malformed("more pictures than are shown"));
        }
        Ok(Step::Show(slot))
    }
}

/// The first slot below `count` that is not in `used`: every reference and the picture a sample shows
/// are.
fn free_slot(count: u8, used: impl Iterator<Item = u8>) -> Result<u8, MediaError> {
    let used = used.fold(0_u32, |mask, slot| mask | 1 << (slot & 31));
    (0..count)
        .find(|slot| used >> slot & 1 == 0)
        .ok_or(MediaError::Malformed("no free picture for the next one"))
}

/// Whether pictures with this chroma and these depths, luma's and chroma's, have a format to be
/// decoded into. Which card decodes them is the card's to say.
fn represented(chroma: Chroma, (luma, other): (u8, u8)) -> Result<(), Refusal> {
    match (chroma, luma) {
        (Chroma::Mono | Chroma::Yuv422, _) => Err(Refusal::Chroma),
        (Chroma::Yuv420 | Chroma::Yuv444, 8 | 10) if luma == other => Ok(()),
        _ => Err(Refusal::Kind),
    }
}

/// Where `part` lies in `whole`, of which it is a piece.
fn range_in(whole: &[u8], part: &[u8]) -> Range<usize> {
    let start = part.as_ptr().addr().saturating_sub(whole.as_ptr().addr()).min(whole.len());
    start..(start + part.len()).min(whole.len())
}

/// The flags as a number, the first one in the lowest bit.
fn flags(values: &[bool]) -> u32 {
    values.iter().rev().fold(0, |number, flag| number << 1 | u32::from(*flag))
}

/// A number of a header that fits the driver's byte; the parsers bound it.
fn byte(value: impl TryInto<u8>) -> u8 {
    value.try_into().unwrap_or(u8::MAX)
}

fn short(value: impl TryInto<u16>) -> u16 {
    value.try_into().unwrap_or(u16::MAX)
}
