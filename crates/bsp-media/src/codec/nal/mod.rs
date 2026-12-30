//! H.264 and HEVC as the container holds them (ISO/IEC 14496-15, sections 5 and 8).
//!
//! - **Two shapes of one stream.** The encoder writes an Annex B byte stream: NAL units behind
//!   start codes, the parameter sets in band on every keyframe. An MP4 sample holds the same
//!   NAL units, each behind its length in four bytes, and for the sample entries `avc1` and
//!   `hvc1` this crate writes the parameter sets live in the sample entry only, so
//!   [`sample_of`](super::sample_of) drops them (and access unit delimiters, which a sample does
//!   not need) on the way in. A decoder that wants the byte stream back gets it from [`to_annex_b`]
//!   and [`NalConfig::parameter_sets`].
//! - **The record** ([`NalConfig`]): `avcC` (`AVCDecoderConfigurationRecord`, 5.3.3.1) or
//!   `hvcC` (`HEVCDecoderConfigurationRecord`, 8.3.3.1), built from the encoder's parameter
//!   sets or read from a file, with the picture facts of its sequence parameter set ([`h264`], [`hevc`]).
//!
//! Nothing here decodes.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

pub mod h264;
pub mod hevc;
mod sps;

use std::ops::Range;

use bsp_model::clip::VideoCodec;

use crate::codec::PictureInfo;
use crate::error::{MediaError, Result};

const START_CODE: [u8; 4] = [0, 0, 0, 1];
/// What every start code ends with; its first zero, if there is one, trails the unit before.
const START_CODE_PREFIX: [u8; 3] = [0, 0, 1];
/// The bytes of a sample's NAL length field, as the records here declare it.
pub(super) const LENGTH_BYTES: usize = 4;

const H264_SPS: u8 = 7;
const H264_PPS: u8 = 8;
const H264_AUD: u8 = 9;
const HEVC_VPS: u8 = 32;
const HEVC_SPS: u8 = 33;
const HEVC_PPS: u8 = 34;
const HEVC_AUD: u8 = 35;

/// What a NAL unit is to the container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Vps,
    Sps,
    Pps,
    Delimiter,
    Other,
}

fn unit(codec: VideoCodec, nal: &[u8]) -> Unit {
    let first = nal.first().copied().unwrap_or(0);
    match codec {
        VideoCodec::H264 => match first & 0x1F {
            H264_SPS => Unit::Sps,
            H264_PPS => Unit::Pps,
            H264_AUD => Unit::Delimiter,
            _ => Unit::Other,
        },
        VideoCodec::Hevc => match (first >> 1) & 0x3F {
            HEVC_VPS => Unit::Vps,
            HEVC_SPS => Unit::Sps,
            HEVC_PPS => Unit::Pps,
            HEVC_AUD => Unit::Delimiter,
            _ => Unit::Other,
        },
        VideoCodec::Av1 => Unit::Other,
    }
}

/// The NAL units of an Annex B byte stream, without their start codes and without the zero
/// bytes that trail a unit (H.264 and H.265, Annex B). Bytes before the first start code are
/// not a unit.
pub fn annex_b_units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    unit_ranges(data).filter_map(|unit| data.get(unit))
}

/// Where the units of [`annex_b_units`] lie in `data`.
fn unit_ranges(data: &[u8]) -> impl Iterator<Item = Range<usize>> {
    let next = |from: usize| start_code(data.get(from..)?).map(|at| from + at);
    let mut start = next(0).map(|at| at + START_CODE_PREFIX.len());
    std::iter::from_fn(move || {
        let from = start?;
        let end = next(from);
        start = end.map(|at| at + START_CODE_PREFIX.len());
        let unit = data.get(from..end.unwrap_or(data.len())).unwrap_or_default();
        let used = unit.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
        Some(from..from + used)
    })
    .filter(|unit| !unit.is_empty())
}

/// Where the next start code of `data` begins. A frame is one long unit most of the time, so what
/// this costs is the way through bytes without one: a stretch of them is asked at once whether two
/// zeros lie side by side in it, which the compiler turns into a few vector instructions.
fn start_code(data: &[u8]) -> Option<usize> {
    const STRETCH: usize = 64;
    let find = |part: &[u8]| part.windows(3).position(|three| three == START_CODE_PREFIX);
    let mut at = 0;
    // With the two bytes behind the stretch that a code beginning in it may reach into.
    while let Some(part) = data.get(at..at + STRETCH + 2) {
        let pairs = part.iter().zip(part.iter().skip(1)).take(STRETCH);
        let is_near = pairs.fold(u8::MAX, |least, (byte, next)| least.min(byte | next)) == 0;
        if is_near && let Some(found) = find(part) {
            return Some(at + found);
        }
        at += STRETCH;
    }
    find(data.get(at..)?).map(|found| at + found)
}

/// Where the units of an Annex B access unit that its MP4 sample holds lie in it: all but the
/// parameter sets and the access unit delimiters (module doc).
pub(super) fn sample_units_of(
    codec: VideoCodec,
    access_unit: &[u8],
) -> impl Iterator<Item = Range<usize>> {
    unit_ranges(access_unit).filter(move |range| {
        unit(codec, access_unit.get(range.clone()).unwrap_or_default()) == Unit::Other
    })
}

/// The NAL units of an MP4 sample (four-byte lengths).
pub fn sample_units(sample: &[u8]) -> impl Iterator<Item = Result<&[u8]>> {
    let mut rest = sample;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let Some((length, tail)) = rest.split_first_chunk::<LENGTH_BYTES>() else {
            rest = &[];
            return Some(Err(MediaError::Truncated("NAL length")));
        };
        let length = usize::try_from(u32::from_be_bytes(*length)).unwrap_or(usize::MAX);
        let Some((nal, tail)) = tail.split_at_checked(length) else {
            rest = &[];
            return Some(Err(MediaError::Truncated("NAL unit")));
        };
        rest = tail;
        Some(Ok(nal))
    })
}

/// Turns an MP4 sample into an Annex B byte stream in place: a start code of four bytes takes
/// the place of each length. A sample whose lengths do not add up is left as it was.
pub fn to_annex_b(sample: &mut [u8]) -> Result<()> {
    for nal in sample_units(sample) {
        nal?;
    }
    let mut at = 0;
    while let Some(length) =
        sample.get_mut(at..).and_then(|rest| rest.first_chunk_mut::<LENGTH_BYTES>())
    {
        let size = usize::try_from(u32::from_be_bytes(*length)).unwrap_or(usize::MAX);
        *length = START_CODE;
        at = at.saturating_add(LENGTH_BYTES).saturating_add(size);
    }
    Ok(())
}

/// The `avcC` or `hvcC` record of a track, the parameter sets it holds and what they say about
/// the pictures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NalConfig {
    codec: VideoCodec,
    record: Vec<u8>,
    /// The parameter sets as an Annex B byte stream: video (HEVC), sequence, picture.
    sets: Vec<u8>,
    info: PictureInfo,
}

impl NalConfig {
    /// Builds the record from the encoder's parameter sets, an Annex B byte stream (anything
    /// else in it is passed over).
    pub fn from_parameter_sets(codec: VideoCodec, byte_stream: &[u8]) -> Result<Self> {
        let of = |kind| annex_b_units(byte_stream).filter(move |nal| unit(codec, nal) == kind);
        let sets = Sets {
            vps: of(Unit::Vps).next(),
            sps: of(Unit::Sps).next(),
            pps: of(Unit::Pps).next(),
        };
        Self::from_sets(codec, &sets)
    }

    /// Parses an `avcC` or `hvcC` box body as read from a file.
    pub fn from_record(codec: VideoCodec, record: &[u8]) -> Result<Self> {
        let mut found = Sets::default();
        let mut keep = |nal| match unit(codec, nal) {
            Unit::Vps => found.vps = found.vps.or(Some(nal)),
            Unit::Sps => found.sps = found.sps.or(Some(nal)),
            Unit::Pps => found.pps = found.pps.or(Some(nal)),
            Unit::Delimiter | Unit::Other => {}
        };
        let mut r = Bytes(record);
        match codec {
            VideoCodec::H264 => {
                if r.u8()? != 1 {
                    return Err(MediaError::Unsupported("avcC version"));
                }
                r.take(3)?;
                if usize::from(r.u8()? & 0x03) + 1 != LENGTH_BYTES {
                    return Err(MediaError::Unsupported("NAL lengths other than four bytes"));
                }
                for _ in 0..r.u8()? & 0x1F {
                    keep(r.unit()?);
                }
                for _ in 0..r.u8()? {
                    keep(r.unit()?);
                }
            }
            VideoCodec::Hevc => {
                if r.u8()? != 1 {
                    return Err(MediaError::Unsupported("hvcC version"));
                }
                r.take(20)?;
                if usize::from(r.u8()? & 0x03) + 1 != LENGTH_BYTES {
                    return Err(MediaError::Unsupported("NAL lengths other than four bytes"));
                }
                for _ in 0..r.u8()? {
                    r.u8()?; // array_completeness, NAL_unit_type
                    for _ in 0..r.u16()? {
                        keep(r.unit()?);
                    }
                }
            }
            VideoCodec::Av1 => return Err(MediaError::InvalidInput("AV1 has no NAL units")),
        }
        let built = Self::from_sets(codec, &found)?;
        Ok(Self { record: record.to_vec(), ..built })
    }

    fn from_sets(codec: VideoCodec, sets: &Sets<'_>) -> Result<Self> {
        let sps = sets.sps.ok_or(MediaError::InvalidInput("no sequence parameter set"))?;
        let pps = sets.pps.ok_or(MediaError::InvalidInput("no picture parameter set"))?;
        let mut record = Vec::with_capacity(64 + sps.len() + pps.len());
        let (info, units) = match codec {
            VideoCodec::H264 => {
                let parsed = h264::sps(sps)?;
                record.push(1); // configurationVersion
                record.extend_from_slice(&parsed.profile);
                record.push(0xFF); // reserved, lengthSizeMinusOne 3
                record.push(0xE1); // reserved, one sequence parameter set
                push_unit(&mut record, sps)?;
                record.push(1); // one picture parameter set
                push_unit(&mut record, pps)?;
                // The high profiles repeat the chroma format and the bit depths (5.3.3.1.2).
                if matches!(parsed.profile.first(), Some(100 | 110 | 122 | 144)) {
                    record.push(0xFC | parsed.chroma_format_idc);
                    record.push(0xF8 | (parsed.info.bit_depth - 8));
                    record.push(0xF8 | (parsed.bit_depth_chroma - 8));
                    record.push(0); // no sequence parameter set extensions
                }
                (parsed.info, vec![sps, pps])
            }
            VideoCodec::Hevc => {
                let vps = sets.vps.ok_or(MediaError::InvalidInput("no video parameter set"))?;
                let parsed = hevc::sps(sps)?;
                let (sub_layers, nesting) = parsed.sub_layers;
                record.push(1); // configurationVersion
                record.extend_from_slice(&parsed.profile);
                record.extend_from_slice(&[0xF0, 0x00]); // min_spatial_segmentation_idc 0
                record.push(0xFC); // parallelismType: unknown
                record.push(0xFC | parsed.chroma_format_idc);
                record.push(0xF8 | (parsed.info.bit_depth - 8));
                record.push(0xF8 | (parsed.bit_depth_chroma - 8));
                record.extend_from_slice(&[0, 0]); // avgFrameRate: unspecified
                // constantFrameRate 0, numTemporalLayers, temporalIdNested, lengthSizeMinusOne 3
                record.push(((sub_layers + 1) << 3) | (u8::from(nesting) << 2) | 0x03);
                record.push(3); // numOfArrays
                for (kind, nal) in [(HEVC_VPS, vps), (HEVC_SPS, sps), (HEVC_PPS, pps)] {
                    record.push(0x80 | kind); // array_completeness: every set is here
                    record.extend_from_slice(&[0, 1]); // numNalus
                    push_unit(&mut record, nal)?;
                }
                (parsed.info, vec![vps, sps, pps])
            }
            VideoCodec::Av1 => return Err(MediaError::InvalidInput("AV1 has no NAL units")),
        };
        let mut byte_stream = Vec::with_capacity(units.iter().map(|nal| nal.len() + 4).sum());
        for nal in units {
            byte_stream.extend_from_slice(&START_CODE);
            byte_stream.extend_from_slice(nal);
        }
        Ok(Self { codec, record, sets: byte_stream, info })
    }

    pub fn codec(&self) -> VideoCodec {
        self.codec
    }

    /// The `avcC` or `hvcC` box body.
    pub fn record(&self) -> &[u8] {
        &self.record
    }

    /// The parameter sets as an Annex B byte stream, for a decoder that reads one: it needs
    /// them before the first sample and after every seek, since the samples carry none.
    pub fn parameter_sets(&self) -> &[u8] {
        &self.sets
    }

    pub fn info(&self) -> &PictureInfo {
        &self.info
    }
}

/// The first parameter set of each kind.
#[derive(Default)]
struct Sets<'a> {
    vps: Option<&'a [u8]>,
    sps: Option<&'a [u8]>,
    pps: Option<&'a [u8]>,
}

/// A NAL unit behind its length in two bytes, as both records hold their sets.
fn push_unit(record: &mut Vec<u8>, nal: &[u8]) -> Result<()> {
    let length = u16::try_from(nal.len()).map_err(|_| MediaError::TooLarge("parameter set"))?;
    record.extend_from_slice(&length.to_be_bytes());
    record.extend_from_slice(nal);
    Ok(())
}

/// A record's bytes, read front to back.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (head, tail) =
            self.0.split_at_checked(count).ok_or(MediaError::Truncated("decoder configuration"))?;
        self.0 = tail;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?.first().copied().unwrap_or(0))
    }

    fn u16(&mut self) -> Result<u16> {
        let bytes = self.take(2)?;
        Ok(u16::from_be_bytes([0, 1].map(|i| bytes.get(i).copied().unwrap_or(0))))
    }

    fn unit(&mut self) -> Result<&'a [u8]> {
        let length = usize::from(self.u16()?);
        self.take(length)
    }
}

#[cfg(test)]
mod tests;
