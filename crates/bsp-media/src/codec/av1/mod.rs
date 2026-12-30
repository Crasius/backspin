//! AV1 bitstream pieces the container needs (AV1 spec, section 5, and the AV1 Codec ISO Media
//! File Format Binding v1.2.0): walking the OBUs of a temporal unit, the sequence header fields
//! that fill the `av1C` record and the `av01` sample entry, stripping temporal delimiters (MP4
//! samples carry none), and the sync-sample test (a key frame with `show_frame` and a sequence
//! header).
//!
//! The sequence header parser lives in `sequence`, that of the frame headers in [`frame`]; nothing
//! here decodes.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

pub mod frame;
mod sequence;

pub use sequence::{Chroma, ColorDescription, OperatingPoint, Sequence, SequenceInfo};

use crate::codec::bits::Bits;
use crate::error::{MediaError, Result};

pub const OBU_SEQUENCE_HEADER: u8 = 1;
pub const OBU_TEMPORAL_DELIMITER: u8 = 2;
pub const OBU_FRAME_HEADER: u8 = 3;
pub const OBU_TILE_GROUP: u8 = 4;
pub const OBU_FRAME: u8 = 6;
pub const OBU_REDUNDANT_FRAME_HEADER: u8 = 7;

const KEY_FRAME: u32 = 0;

/// One OBU: its type, its header bytes (one or two, without the size field) and its payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Obu<'a> {
    pub kind: u8,
    pub header: &'a [u8],
    pub payload: &'a [u8],
    /// The whole OBU as it sits in the stream, size field included.
    pub raw: &'a [u8],
}

impl Obu<'_> {
    /// `temporal_id` and `spatial_id`; an OBU without the extension belongs to the first layers.
    pub fn layer(&self) -> (u32, u32) {
        let extension = u32::from(self.header.get(1).copied().unwrap_or(0));
        (extension >> 5, extension >> 3 & 3)
    }
}

/// The OBUs of a low-overhead bitstream (a temporal unit, `av1C` config OBUs). An OBU without
/// a size field extends to the end of `data`. Yields one error and stops on a broken OBU.
pub fn obus(data: &[u8]) -> Obus<'_> {
    Obus { data, pos: 0, failed: false }
}

pub struct Obus<'a> {
    data: &'a [u8],
    pos: usize,
    failed: bool,
}

impl<'a> Iterator for Obus<'a> {
    type Item = Result<Obu<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.pos >= self.data.len() {
            return None;
        }
        let item = self.next_obu();
        self.failed = item.is_err();
        Some(item)
    }
}

impl<'a> Obus<'a> {
    fn next_obu(&mut self) -> Result<Obu<'a>> {
        let rest = self.data.get(self.pos..).unwrap_or_default();
        let first = *rest.first().ok_or(MediaError::Truncated("OBU header"))?;
        if first & 0x80 != 0 {
            return Err(MediaError::Malformed("OBU forbidden bit"));
        }
        let kind = (first >> 3) & 0x0F;
        let header_len = if first & 0x04 != 0 { 2 } else { 1 };
        let header = rest.get(..header_len).ok_or(MediaError::Truncated("OBU header"))?;
        let (payload_start, payload_len) = if first & 0x02 != 0 {
            let after = rest.get(header_len..).unwrap_or_default();
            let (len, used) = leb128(after)?;
            (header_len + used, len)
        } else {
            (header_len, rest.len().saturating_sub(header_len))
        };
        let end = payload_start.checked_add(payload_len).ok_or(MediaError::Truncated("OBU"))?;
        let payload = rest.get(payload_start..end).ok_or(MediaError::Truncated("OBU payload"))?;
        let raw = rest.get(..end).ok_or(MediaError::Truncated("OBU"))?;
        self.pos += end;
        Ok(Obu { kind, header, payload, raw })
    }
}

/// An unsigned LEB128 value (at most 8 bytes, at most `2^32 - 1`) and the bytes it used.
fn leb128(data: &[u8]) -> Result<(usize, usize)> {
    let mut value: u64 = 0;
    for (i, byte) in data.iter().take(8).enumerate() {
        value |= u64::from(byte & 0x7F) << (i * 7);
        if byte & 0x80 == 0 {
            let value = u32::try_from(value).map_err(|_| MediaError::Malformed("leb128"))?;
            let value = usize::try_from(value).map_err(|_| MediaError::TooLarge("OBU"))?;
            return Ok((value, i + 1));
        }
    }
    Err(MediaError::Truncated("leb128"))
}

fn write_leb128(out: &mut Vec<u8>, mut value: usize) {
    loop {
        let low = u8::try_from(value & 0x7F).unwrap_or(0);
        value >>= 7;
        if value == 0 {
            out.push(low);
            return;
        }
        out.push(low | 0x80);
    }
}

/// The sample without its leading temporal delimiter OBUs. MP4 samples are temporal units
/// without temporal delimiters (the binding, 2.4); NVENC emits one at the start of each unit.
pub fn strip_temporal_delimiters(tu: &[u8]) -> &[u8] {
    let mut rest = tu;
    while let Some(Ok(obu)) = obus(rest).next()
        && obu.kind == OBU_TEMPORAL_DELIMITER
    {
        rest = rest.get(obu.raw.len()..).unwrap_or_default();
    }
    rest
}

/// Whether the temporal unit is a sync sample: it holds a sequence header and its first frame
/// is a key frame with `show_frame` set (the binding, 2.4).
pub fn is_sync_sample(tu: &[u8]) -> Result<bool> {
    let mut sequence: Option<SequenceInfo> = None;
    for obu in obus(tu) {
        let obu = obu?;
        match obu.kind {
            OBU_SEQUENCE_HEADER => sequence = Some(Sequence::read(obu.payload)?.info),
            OBU_FRAME | OBU_FRAME_HEADER | OBU_REDUNDANT_FRAME_HEADER => {
                let Some(seq) = sequence else { return Ok(false) };
                if seq.reduced_still_picture_header {
                    return Ok(true);
                }
                let mut bits = Bits::new(obu.payload);
                let show_existing_frame = bits.flag()?;
                let frame_type = bits.bits(2)?;
                let show_frame = bits.flag()?;
                return Ok(!show_existing_frame && frame_type == KEY_FRAME && show_frame);
            }
            _ => {}
        }
    }
    Ok(false)
}

/// The `av1C` record (`AV1CodecConfigurationRecord`) with its parsed sequence header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Av1Config {
    record: Vec<u8>,
    info: SequenceInfo,
}

impl Av1Config {
    /// Builds the record from the encoder's sequence header: `obus` holds the sequence header
    /// OBU, possibly behind a temporal delimiter, with or without a size field.
    pub fn from_sequence_header(obus_bytes: &[u8]) -> Result<Self> {
        let obu = first_sequence_header(obus_bytes)?;
        let info = Sequence::read(obu.payload)?.info;
        let mut record = Vec::with_capacity(8 + obu.raw.len());
        let ss_x = u8::from(matches!(info.chroma, Chroma::Mono | Chroma::Yuv420 | Chroma::Yuv422));
        let ss_y = u8::from(matches!(info.chroma, Chroma::Mono | Chroma::Yuv420));
        record.push(0x81); // marker 1, version 1
        record.push((info.profile << 5) | (info.level & 0x1F));
        record.push(
            (info.tier << 7)
                | (u8::from(info.bit_depth > 8) << 6)
                | (u8::from(info.bit_depth == 12) << 5)
                | (u8::from(info.chroma == Chroma::Mono) << 4)
                | (ss_x << 3)
                | (ss_y << 2)
                | (info.chroma_sample_position & 0x03),
        );
        record.push(0); // no initial_presentation_delay
        // configOBUs: the sequence header with obu_has_size_field set (the binding, 2.3.4).
        let (first, extension) = obu.header.split_first().ok_or(MediaError::Truncated("OBU"))?;
        record.push(first | 0x02);
        record.extend_from_slice(extension);
        write_leb128(&mut record, obu.payload.len());
        record.extend_from_slice(obu.payload);
        Ok(Self { record, info })
    }

    /// Parses an `av1C` box body as read from a file.
    pub fn from_record(record: &[u8]) -> Result<Self> {
        let marker = *record.first().ok_or(MediaError::Truncated("av1C"))?;
        if marker != 0x81 {
            return Err(MediaError::Unsupported("av1C version"));
        }
        let config_obus = record.get(4..).ok_or(MediaError::Truncated("av1C"))?;
        let rebuilt = Self::from_sequence_header(config_obus)?;
        Ok(Self { record: record.to_vec(), info: rebuilt.info })
    }

    /// The `av1C` box body.
    pub fn record(&self) -> &[u8] {
        &self.record
    }

    /// The config OBUs (the sequence header) to feed a decoder before the first sample.
    pub fn config_obus(&self) -> &[u8] {
        self.record.get(4..).unwrap_or_default()
    }

    pub fn info(&self) -> &SequenceInfo {
        &self.info
    }
}

fn first_sequence_header(data: &[u8]) -> Result<Obu<'_>> {
    for obu in obus(data) {
        let obu = obu?;
        if obu.kind == OBU_SEQUENCE_HEADER {
            return Ok(obu);
        }
    }
    Err(MediaError::InvalidInput("no AV1 sequence header OBU"))
}
