//! A small walker over AV1 OBUs in the low-overhead bitstream format (AV1 spec 5.2 and 5.3), the
//! format NVENC writes and MP4 stores: each OBU is a header byte, an optional extension byte, a
//! LEB128 size and the payload. It reads only what the encoder's tests and the engine's health
//! check need: the OBU types, whether a temporal unit carries a sequence header, whether its
//! frame is a key frame (the first bits of the uncompressed frame header, 5.9.2), and the level
//! and tier a sequence header names (5.5.1), which the encoder keeps for its session.
//!
//! The input is NVENC output, so it is data from outside the process (RS-DONT-04): every read is
//! checked and a malformed unit is an `ObuError`, never a panic.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

/// `obu_type` (AV1 spec 6.2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObuType {
    SequenceHeader,
    TemporalDelimiter,
    FrameHeader,
    TileGroup,
    Metadata,
    Frame,
    RedundantFrameHeader,
    TileList,
    Padding,
    Reserved(u8),
}

impl ObuType {
    fn from_bits(bits: u8) -> Self {
        match bits {
            1 => Self::SequenceHeader,
            2 => Self::TemporalDelimiter,
            3 => Self::FrameHeader,
            4 => Self::TileGroup,
            5 => Self::Metadata,
            6 => Self::Frame,
            7 => Self::RedundantFrameHeader,
            8 => Self::TileList,
            15 => Self::Padding,
            other => Self::Reserved(other),
        }
    }
}

/// One OBU of a buffer.
#[derive(Clone, Copy, Debug)]
pub struct Obu<'a> {
    pub kind: ObuType,
    /// The whole OBU: header, extension, size and payload (what MP4's `av1C` stores for the
    /// sequence header).
    pub bytes: &'a [u8],
    pub payload: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ObuError {
    #[error("the OBU at byte {at} runs past the end of the data")]
    Truncated { at: usize },
    #[error("the OBU at byte {at} has its forbidden bit set")]
    ForbiddenBit { at: usize },
    #[error("the OBU at byte {at} has a size above 2^32 - 1 or longer than 8 bytes")]
    SizeTooLarge { at: usize },
    #[error("the data holds no sequence header OBU")]
    NoSequenceHeader,
}

/// What a temporal unit holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TemporalUnit {
    pub sequence_header: bool,
    pub key_frame: bool,
    /// Frame header and frame OBUs (redundant frame headers not counted).
    pub frames: u32,
}

impl TemporalUnit {
    /// A decoder can start here: the unit carries the sequence header and a key frame.
    pub fn is_random_access_point(self) -> bool {
        self.sequence_header && self.key_frame
    }
}

/// The OBUs of `data` in order. After the first error the iterator ends.
pub fn obus(data: &[u8]) -> Obus<'_> {
    Obus { data, offset: 0, failed: false }
}

#[derive(Clone, Debug)]
pub struct Obus<'a> {
    data: &'a [u8],
    offset: usize,
    failed: bool,
}

impl<'a> Iterator for Obus<'a> {
    type Item = Result<Obu<'a>, ObuError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.offset >= self.data.len() {
            return None;
        }
        match parse_obu(self.data, self.offset) {
            Ok((obu, next)) => {
                self.offset = next;
                Some(Ok(obu))
            }
            Err(error) => {
                self.failed = true;
                Some(Err(error))
            }
        }
    }
}

/// Inspects one temporal unit (one encoded packet).
pub fn inspect(data: &[u8]) -> Result<TemporalUnit, ObuError> {
    let mut unit = TemporalUnit::default();
    let mut reduced_still_picture = false;
    for obu in obus(data) {
        let obu = obu?;
        match obu.kind {
            ObuType::SequenceHeader => {
                unit.sequence_header = true;
                // seq_profile f(3), still_picture f(1), reduced_still_picture_header f(1).
                reduced_still_picture = obu.payload.first().is_some_and(|b| b & 0x08 != 0);
            }
            ObuType::FrameHeader | ObuType::Frame => {
                unit.frames = unit.frames.saturating_add(1);
                unit.key_frame |= is_key_frame(obu.payload, reduced_still_picture);
            }
            _ => {}
        }
    }
    Ok(unit)
}

/// The first sequence header OBU of `data`, whole.
pub fn sequence_header(data: &[u8]) -> Result<Option<&[u8]>, ObuError> {
    for obu in obus(data) {
        let obu = obu?;
        if obu.kind == ObuType::SequenceHeader {
            return Ok(Some(obu.bytes));
        }
    }
    Ok(None)
}

/// `seq_level_idx[0]` and `seq_tier[0]` of the first sequence header OBU of `data` (AV1 spec
/// 5.5.1): the level and tier of the stream's first operating point, the only one NVENC writes.
/// A level up to 3.3 (index 7) has no tier bit and reads as tier 0.
pub fn level_and_tier(data: &[u8]) -> Result<(u8, u8), ObuError> {
    let bytes = sequence_header(data)?.ok_or(ObuError::NoSequenceHeader)?;
    let (header, _) = parse_obu(bytes, 0)?;
    let mut bits = Bits { data: header.payload, at: 0 };
    let cut = ObuError::Truncated { at: 0 };
    bits.take(4).ok_or(cut)?; // seq_profile f(3), still_picture f(1)
    let reduced_still_picture_header = bits.take(1).ok_or(cut)? == 1;
    if !reduced_still_picture_header {
        operating_point_prefix(&mut bits).ok_or(cut)?;
    }
    let level = bits.take(5).ok_or(cut)?;
    let tier =
        if level > 7 && !reduced_still_picture_header { bits.take(1).ok_or(cut)? } else { 0 };
    Ok((u8::try_from(level).unwrap_or(u8::MAX), u8::try_from(tier).unwrap_or(u8::MAX)))
}

/// Skips what stands between `reduced_still_picture_header` and `seq_level_idx[0]`: the timing
/// and decoder model info, `initial_display_delay_present_flag`, `operating_points_cnt_minus_1`
/// and `operating_point_idc[0]`. `None` when the payload ends first.
fn operating_point_prefix(bits: &mut Bits<'_>) -> Option<()> {
    let timing_info_present = bits.take(1)? == 1;
    if timing_info_present {
        bits.take(32)?; // num_units_in_display_tick
        bits.take(32)?; // time_scale
        let equal_picture_interval = bits.take(1)? == 1;
        if equal_picture_interval {
            bits.uvlc()?; // num_ticks_per_picture_minus_1
        }
        let decoder_model_info_present = bits.take(1)? == 1;
        if decoder_model_info_present {
            bits.take(5)?; // buffer_delay_length_minus_1
            bits.take(32)?; // num_units_in_decoding_tick
            // buffer_removal_time_length_minus_1, frame_presentation_time_length_minus_1
            bits.take(10)?;
        }
    }
    bits.take(1)?; // initial_display_delay_present_flag
    bits.take(5)?; // operating_points_cnt_minus_1
    bits.take(12)?; // operating_point_idc[0]
    Some(())
}

/// A reader of `f(n)` fields, most significant bit first (AV1 spec 4.10.2).
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `count` bits (at most 32); `None` past the end of the data.
    fn take(&mut self, count: u32) -> Option<u32> {
        let mut value = 0_u32;
        for _ in 0..count {
            let byte = *self.data.get(self.at / 8)?;
            let bit = (byte >> (7 - self.at % 8)) & 1;
            value = (value << 1) | u32::from(bit);
            self.at += 1;
        }
        Some(value)
    }

    /// `uvlc()` (AV1 spec 4.10.3), skipped: leading zeros, a one, as many value bits.
    fn uvlc(&mut self) -> Option<()> {
        let mut leading_zeros = 0_u32;
        while self.take(1)? == 0 {
            leading_zeros += 1;
            if leading_zeros > 32 {
                return None;
            }
        }
        for _ in 0..leading_zeros {
            self.take(1)?;
        }
        Some(())
    }
}

/// `show_existing_frame` f(1) then `frame_type` f(2), unless the sequence uses the reduced still
/// picture header, whose only frame is a key frame. A shown existing frame counts as not key: its
/// type lives in the decoder's state, and the encoder writes none (no B-frames).
fn is_key_frame(header: &[u8], reduced_still_picture: bool) -> bool {
    const KEY_FRAME: u8 = 0;
    if reduced_still_picture {
        return true;
    }
    let Some(&first) = header.first() else {
        return false;
    };
    let show_existing_frame = first & 0x80 != 0;
    let frame_type = (first >> 5) & 0b11;
    !show_existing_frame && frame_type == KEY_FRAME
}

/// Parses the OBU at `start`; returns it and the offset of the next one.
fn parse_obu(data: &[u8], start: usize) -> Result<(Obu<'_>, usize), ObuError> {
    let truncated = ObuError::Truncated { at: start };
    let rest = data.get(start..).ok_or(truncated)?;
    let &header = rest.first().ok_or(truncated)?;
    if header & 0x80 != 0 {
        return Err(ObuError::ForbiddenBit { at: start });
    }
    let kind = ObuType::from_bits((header >> 3) & 0x0f);
    let has_extension = header & 0x04 != 0;
    let has_size_field = header & 0x02 != 0;
    let mut payload_start = 1 + usize::from(has_extension);
    if payload_start > rest.len() {
        return Err(truncated);
    }
    let payload_len = if has_size_field {
        let size_bytes = rest.get(payload_start..).ok_or(truncated)?;
        let (size, used) = leb128(size_bytes, start)?;
        payload_start += used;
        size
    } else {
        rest.len() - payload_start
    };
    let end = payload_start.checked_add(payload_len).ok_or(truncated)?;
    let bytes = rest.get(..end).ok_or(truncated)?;
    let payload = rest.get(payload_start..end).ok_or(truncated)?;
    Ok((Obu { kind, bytes, payload }, start + end))
}

/// `leb128()` (AV1 spec 4.10.5): at most 8 bytes, a value below 2^32. Returns the value and the
/// bytes it used.
fn leb128(bytes: &[u8], at: usize) -> Result<(usize, usize), ObuError> {
    let mut value: u64 = 0;
    for i in 0..8 {
        let &byte = bytes.get(i).ok_or(ObuError::Truncated { at })?;
        value |= u64::from(byte & 0x7f) << (i * 7);
        if byte & 0x80 == 0 {
            let fits = u32::try_from(value).map_err(|_| ObuError::SizeTooLarge { at })?;
            let size = usize::try_from(fits).map_err(|_| ObuError::SizeTooLarge { at })?;
            return Ok((size, i + 1));
        }
    }
    Err(ObuError::SizeTooLarge { at })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TD: [u8; 2] = [0x12, 0x00];
    /// A sequence header OBU: profile 0, not a still picture.
    const SEQ: [u8; 5] = [0x0a, 0x03, 0x00, 0x00, 0x00];
    const KEY_FRAME: [u8; 4] = [0x32, 0x02, 0x10, 0x00];
    const INTER_FRAME: [u8; 4] = [0x32, 0x02, 0x30, 0x00];

    fn unit(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    #[test]
    fn keyframe_unit_with_sequence_header_is_a_random_access_point() {
        let tu = inspect(&unit(&[&TD, &SEQ, &KEY_FRAME])).unwrap();
        assert_eq!(tu, TemporalUnit { sequence_header: true, key_frame: true, frames: 1 });
        assert!(tu.is_random_access_point());
        let tu = inspect(&unit(&[&TD, &INTER_FRAME])).unwrap();
        assert_eq!(tu, TemporalUnit { sequence_header: false, key_frame: false, frames: 1 });
        // A key frame without its sequence header is no place to start decoding.
        assert!(!inspect(&unit(&[&TD, &KEY_FRAME])).unwrap().is_random_access_point());
    }

    #[test]
    fn frame_type_comes_from_the_header_bits() {
        // show_existing_frame = 1 with type bits 00: not a new key frame.
        let shown_existing = [0x1a, 0x01, 0x80];
        assert!(!inspect(&shown_existing).unwrap().key_frame);
        // A separate frame header OBU (type 3) counts like a frame OBU.
        let key_header = [0x1a, 0x01, 0x10];
        assert!(inspect(&key_header).unwrap().key_frame);
        // Reduced still picture header: the frame is a key frame whatever its first bits are.
        let still_seq = [0x0a, 0x01, 0x18];
        assert!(inspect(&unit(&[&still_seq, &INTER_FRAME])).unwrap().key_frame);
    }

    #[test]
    fn extension_bytes_missing_size_fields_and_long_sizes_parse() {
        // Frame OBU with an extension byte (temporal and spatial id 0).
        let with_extension = [0x36, 0x00, 0x02, 0x10, 0x00];
        assert!(inspect(&with_extension).unwrap().key_frame);
        // The last OBU may omit its size field and run to the end.
        let unsized_last = unit(&[&TD, &[0x30, 0x10, 0xaa, 0xbb]]);
        let all: Vec<_> = obus(&unsized_last).map(Result::unwrap).collect();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].payload, [0x10, 0xaa, 0xbb]);
        // A 200-byte padding OBU needs a two-byte LEB128 size.
        let mut padding = vec![0x7a, 0xc8, 0x01];
        padding.resize(3 + 200, 0);
        let data = unit(&[&padding, &KEY_FRAME]);
        let all: Vec<_> = obus(&data).map(Result::unwrap).collect();
        assert_eq!(all[0].kind, ObuType::Padding);
        assert_eq!(all[0].payload.len(), 200);
        assert_eq!(all[1].kind, ObuType::Frame);
    }

    #[test]
    fn malformed_units_are_errors_not_panics() {
        assert_eq!(inspect(&[0x32, 0x05, 0x10]), Err(ObuError::Truncated { at: 0 }));
        assert_eq!(inspect(&unit(&[&TD, &[0x92, 0x00]])), Err(ObuError::ForbiddenBit { at: 2 }));
        assert_eq!(inspect(&[0x32, 0x80]), Err(ObuError::Truncated { at: 0 }));
        assert_eq!(inspect(&[0x36]), Err(ObuError::Truncated { at: 0 }));
        let nine_byte_size = [0x32, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01];
        assert_eq!(inspect(&nine_byte_size), Err(ObuError::SizeTooLarge { at: 0 }));
        let above_u32 = [0x32, 0x80, 0x80, 0x80, 0x80, 0x10];
        assert_eq!(inspect(&above_u32), Err(ObuError::SizeTooLarge { at: 0 }));
        // The iterator stops after the first error.
        assert_eq!(obus(&[0x80, 0x12, 0x00]).count(), 1);
    }

    /// NVENC's own headers \[measured on an RTX 5090\]: 1920 x 1080 at 60 fps and
    /// 20 Mbit/s, 1280 x 720 at 60 fps and 5 Mbit/s, 2560 x 1440 at 144 fps and 100 Mbit/s.
    #[test]
    fn the_level_and_tier_of_a_sequence_header_are_read() {
        // Level 4.1 (index 9), high tier.
        let full_hd = [
            0x0a, 0x0e, 0x00, 0x00, 0x00, 0x4e, 0xab, 0xbf, 0xc3, 0x70, 0x08, 0x66, 0x40, 0x40,
            0x40, 0x41,
        ];
        assert_eq!(level_and_tier(&full_hd), Ok((9, 1)));
        // Level 4.0, main tier.
        let hd = [
            0x0a, 0x0e, 0x00, 0x00, 0x00, 0x42, 0xa6, 0x7f, 0xd9, 0xe0, 0x10, 0xcc, 0x80, 0x80,
            0x80, 0x82,
        ];
        assert_eq!(level_and_tier(&hd), Ok((8, 0)));
        // Level 5.2, high tier; behind a temporal delimiter, as a keyframe carries it.
        let qhd = [
            0x0a, 0x0f, 0x00, 0x00, 0x00, 0x76, 0xea, 0x7f, 0xec, 0xf8, 0x04, 0x33, 0x20, 0x20,
            0x20, 0x20, 0x80,
        ];
        assert_eq!(level_and_tier(&unit(&[&TD, &qhd, &KEY_FRAME])), Ok((14, 1)));
        // Level 3.0 (index 4) has no tier bit: seq_level_idx 00100 fills byte 3's first bits.
        assert_eq!(level_and_tier(&[0x0a, 0x04, 0x00, 0x00, 0x00, 0x27]), Ok((4, 0)));
        // With timing info (no decoder model): 32 + 32 bits and a flag before the points.
        let timed = [0x0a, 0x0c, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0x00, 0x00, 0x13];
        assert_eq!(level_and_tier(&timed), Ok((9, 1)));
    }

    #[test]
    fn a_missing_or_short_sequence_header_names_no_level() {
        assert_eq!(level_and_tier(&unit(&[&TD, &KEY_FRAME])), Err(ObuError::NoSequenceHeader));
        assert_eq!(level_and_tier(&SEQ), Err(ObuError::Truncated { at: 0 }));
        assert_eq!(level_and_tier(&[0x0a, 0x05, 0x00]), Err(ObuError::Truncated { at: 0 }));
    }

    #[test]
    fn sequence_header_is_returned_whole() {
        let data = unit(&[&TD, &SEQ, &KEY_FRAME]);
        assert_eq!(sequence_header(&data).unwrap(), Some(&SEQ[..]));
        assert_eq!(sequence_header(&unit(&[&TD, &INTER_FRAME])).unwrap(), None);
    }
}
