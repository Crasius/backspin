//! The stream shaper: the last step of the backends whose header and AUD behaviour no
//! documentation states (Media Foundation's hardware encoders, oneVPL). It reads every packet
//! the session hands out and makes it the recorder's stream shape:
//!
//! - **Key frame** from the bitstream, not from the runtime's flags: an IDR picture (H.264,
//!   HEVC) or a key frame header (AV1).
//! - **Leading AUD and trailing filler** (H.264, HEVC) and **trailing padding OBUs** (AV1) are
//!   dropped by moving the packet's ends; nothing is copied for it.
//! - **Header on every key frame.** A key frame without its parameter sets (H.264, HEVC) or its
//!   sequence header (AV1) is joined with the kept header in a buffer reserved at open: the
//!   header first (for AV1 after the temporal delimiter), then the frame. A key frame that
//!   carries its own header makes that header the kept one, so the session's
//!   `sequence_header` names what the next key frame carries (as a live bitrate change may
//!   rewrite the HRD bytes of an SPS).
//! - **The black-frame rule**: where the session cannot read its stream header at open,
//!   it encodes one frame of its own and takes the header from that packet ([`header_of`]),
//!   which also checks a header the runtime names at open.
//!
//! The input is a runtime's output, data from outside the process (RS-DONT-04): every read is
//! checked, and a malformed AV1 packet is a [`ShapeError`], never a panic. Steady state allocates
//! nothing (PL-03): the joined buffer and the kept header have their room from the open, and a
//! packet that does not fit is an error, not a reallocation.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use bsp_model::clip::VideoCodec;

use crate::nal::{self, Nal};
use crate::obu::{self, ObuError, ObuType};

/// H.264's access unit delimiter and filler data `nal_unit_type` (Rec. ITU-T H.264, table 7-1).
pub(crate) const H264_AUD: u8 = 9;
pub(crate) const H264_FILLER: u8 = 12;
/// HEVC's access unit delimiter and filler data `nal_unit_type` (Rec. ITU-T H.265, table 7-1).
pub(crate) const HEVC_AUD: u8 = 35;
pub(crate) const HEVC_FILLER: u8 = 38;
/// Room the kept header has from the open, so a header rewritten in band is copied without a
/// reallocation (our own bound; parameter sets and sequence headers are well below it).
const HEADER_ROOM: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ShapeError {
    #[error(
        "a key frame of {frame} bytes and its header of {header} do not fit the {room} bytes \
         reserved at open"
    )]
    TooLarge { frame: usize, header: usize, room: usize },
    #[error("an AV1 packet does not read: {0}")]
    Obu(#[from] ObuError),
}

/// A packet as the stream carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shaped<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) keyframe: bool,
}

/// The shaper of one session (module doc).
#[derive(Debug)]
pub(crate) struct Shaper {
    codec: VideoCodec,
    /// The header key frames carry: parameter sets with four-byte start codes, or the sequence
    /// header OBU.
    header: Vec<u8>,
    /// A key frame joined with the header; its capacity is the room reserved at open.
    joined: Vec<u8>,
}

impl Shaper {
    /// A shaper for `codec` that starts with `header` and joins key frames of up to `room`
    /// bytes with their header (the size of one raw frame, our own bound).
    pub(crate) fn new(codec: VideoCodec, header: &[u8], room: usize) -> Self {
        let mut kept = Vec::with_capacity(HEADER_ROOM.max(header.len()));
        kept.extend_from_slice(header);
        Self { codec, header: kept, joined: Vec::with_capacity(room) }
    }

    /// The header the next key frame carries.
    pub(crate) fn header(&self) -> &[u8] {
        &self.header
    }

    /// `packet` in the stream's shape (module doc).
    pub(crate) fn shape<'a>(&'a mut self, packet: &'a [u8]) -> Result<Shaped<'a>, ShapeError> {
        match self.codec {
            VideoCodec::Av1 => self.shape_av1(packet),
            VideoCodec::Hevc | VideoCodec::H264 => Ok(self.shape_annex_b(packet)),
        }
        .and_then(|(body, keyframe, joined_at)| match joined_at {
            None => Ok(Shaped { data: body, keyframe }),
            Some(at) => self.join(body, at).map(|data| Shaped { data, keyframe: true }),
        })
    }

    /// The trimmed packet, whether it is a key frame, and where the header goes when it lacks
    /// one (`None`: it goes out as it is).
    fn shape_annex_b<'a>(&mut self, packet: &'a [u8]) -> (&'a [u8], bool, Option<usize>) {
        let codec = self.codec;
        let body = trim_annex_b(codec, packet);
        let unit = nal::inspect(codec, body);
        if !unit.idr {
            return (body, false, None);
        }
        if !unit.parameter_sets {
            return (body, true, Some(0));
        }
        if !sets(codec, body).map(|n| n.bytes).eq(sets(codec, &self.header).map(|n| n.bytes)) {
            self.header.clear();
            for set in sets(codec, body) {
                self.header.extend_from_slice(&[0, 0, 0, 1]);
                self.header.extend_from_slice(set.bytes);
            }
        }
        (body, true, None)
    }

    /// As [`Self::shape_annex_b`] for AV1's OBUs: the header goes after a leading temporal
    /// delimiter.
    fn shape_av1<'a>(
        &mut self,
        packet: &'a [u8],
    ) -> Result<(&'a [u8], bool, Option<usize>), ShapeError> {
        let mut padding_from = None;
        let mut after_delimiter = 0;
        for (index, unit) in obu::obus(packet).enumerate() {
            let unit = unit?;
            let at = offset(packet, unit.bytes);
            if unit.kind == ObuType::Padding {
                padding_from.get_or_insert(at);
            } else {
                padding_from = None;
            }
            if index == 0 && unit.kind == ObuType::TemporalDelimiter {
                after_delimiter = at + unit.bytes.len();
            }
        }
        let body = packet.get(..padding_from.unwrap_or(packet.len())).unwrap_or_default();
        let unit = obu::inspect(body)?;
        if !unit.key_frame {
            return Ok((body, false, None));
        }
        let Some(header) = obu::sequence_header(body)? else {
            return Ok((body, true, Some(after_delimiter)));
        };
        if header != self.header.as_slice() {
            self.header.clear();
            self.header.extend_from_slice(header);
        }
        Ok((body, true, None))
    }

    /// `body` with the kept header inserted at `at`, in the reserved buffer.
    fn join(&mut self, body: &[u8], at: usize) -> Result<&[u8], ShapeError> {
        let room = self.joined.capacity();
        if body.len() + self.header.len() > room {
            return Err(ShapeError::TooLarge {
                frame: body.len(),
                header: self.header.len(),
                room,
            });
        }
        let (front, back) = body.split_at(at.min(body.len()));
        self.joined.clear();
        self.joined.extend_from_slice(front);
        self.joined.extend_from_slice(&self.header);
        self.joined.extend_from_slice(back);
        Ok(&self.joined)
    }
}

/// The header `packet` carries, as a stream starts with it: the parameter sets of H.264 or HEVC
/// (all of them, four-byte start codes, stream order) or AV1's sequence header OBU. `None` when
/// it carries no whole header. Reads a runtime's header named at open as well as the packet of
/// the black-frame rule (module doc).
pub(crate) fn header_of(codec: VideoCodec, packet: &[u8]) -> Option<Vec<u8>> {
    match codec {
        VideoCodec::Av1 => obu::sequence_header(packet).ok().flatten().map(<[u8]>::to_vec),
        VideoCodec::Hevc | VideoCodec::H264 => {
            nal::inspect(codec, packet).parameter_sets.then(|| stream_order(codec, packet))
        }
    }
}

/// The parameter sets of `data` in the stream's order, VPS, SPS, PPS (H.264: SPS, PPS), each
/// with a four-byte start code. \[measured, `AMDh265Encoder` on a Radeon iGPU\] the
/// output type's header holds SPS, PPS, VPS, as AMF's extradata does, while every key frame
/// carries VPS, SPS, PPS.
fn stream_order(codec: VideoCodec, data: &[u8]) -> Vec<u8> {
    let order: &[u8] = match codec {
        VideoCodec::Hevc => &[nal::HEVC_VPS, nal::HEVC_SPS, nal::HEVC_PPS],
        VideoCodec::H264 | VideoCodec::Av1 => &[nal::H264_SPS, nal::H264_PPS],
    };
    let mut out = Vec::with_capacity(data.len() + 4 * order.len());
    for &kind in order {
        for unit in sets(codec, data).filter(|unit| unit.kind == kind) {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(unit.bytes);
        }
    }
    out
}

/// The parameter set units of `data`.
fn sets(codec: VideoCodec, data: &[u8]) -> impl Iterator<Item = Nal<'_>> {
    nal::nals(codec, data).filter(move |unit| match codec {
        VideoCodec::H264 => matches!(unit.kind, nal::H264_SPS | nal::H264_PPS),
        VideoCodec::Hevc => matches!(unit.kind, nal::HEVC_VPS | nal::HEVC_SPS | nal::HEVC_PPS),
        VideoCodec::Av1 => false,
    })
}

/// `data` without a leading access unit delimiter and without the filler units at its end.
fn trim_annex_b(codec: VideoCodec, data: &[u8]) -> &[u8] {
    let (aud, filler) = match codec {
        VideoCodec::H264 => (H264_AUD, H264_FILLER),
        VideoCodec::Hevc | VideoCodec::Av1 => (HEVC_AUD, HEVC_FILLER),
    };
    let mut units = nal::nals(codec, data);
    let start = match units.next() {
        Some(first) if first.kind == aud => {
            units.next().map_or(data.len(), |next| code_start(data, next))
        }
        _ => 0,
    };
    let mut filler_from = None;
    for unit in nal::nals(codec, data) {
        if unit.kind == filler {
            filler_from.get_or_insert(code_start(data, unit));
        } else {
            filler_from = None;
        }
    }
    let end = filler_from.unwrap_or(data.len()).max(start);
    data.get(start..end).unwrap_or_default()
}

/// Where the start code of `unit`, a unit of `data`, begins: three bytes before it, four when
/// the byte before those is a zero.
fn code_start(data: &[u8], unit: Nal<'_>) -> usize {
    let mut start = offset(data, unit.bytes).saturating_sub(3);
    if start > 0 && data.get(start - 1) == Some(&0) {
        start -= 1;
    }
    start
}

/// The offset of `part`, a subslice of `data`, in `data`.
fn offset(data: &[u8], part: &[u8]) -> usize {
    part.as_ptr().addr().saturating_sub(data.as_ptr().addr())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SC: [u8; 4] = [0, 0, 0, 1];
    // H.264: SPS (profile 100, level 4.1), PPS, IDR slice, P slice, AUD, filler.
    const H264_SPS: [u8; 5] = [0x67, 0x64, 0x00, 0x29, 0xac];
    const H264_PPS: [u8; 3] = [0x68, 0xee, 0x3c];
    const H264_IDR: [u8; 4] = [0x65, 0x88, 0x84, 0x21];
    const H264_P: [u8; 3] = [0x41, 0x9a, 0x02];
    const H264_AUD_UNIT: [u8; 2] = [0x09, 0xf0];
    const H264_FILL: [u8; 4] = [0x0c, 0xff, 0xff, 0x80];
    // HEVC: VPS, SPS, PPS, IDR_W_RADL slice, TRAIL_R slice, AUD, filler.
    const HEVC_VPS: [u8; 3] = [0x40, 0x01, 0x0c];
    const HEVC_SPS: [u8; 3] = [0x42, 0x01, 0x01];
    const HEVC_PPS: [u8; 3] = [0x44, 0x01, 0xc1];
    const HEVC_IDR: [u8; 3] = [0x26, 0x01, 0xaf];
    const HEVC_TRAIL: [u8; 3] = [0x02, 0x01, 0xd0];
    const HEVC_AUD_UNIT: [u8; 3] = [0x46, 0x01, 0x50];
    const HEVC_FILL: [u8; 4] = [0x4c, 0x01, 0xff, 0x80];
    // AV1: temporal delimiter, sequence header, key frame, inter frame, padding.
    const TD: [u8; 2] = [0x12, 0x00];
    const SEQ: [u8; 5] = [0x0a, 0x03, 0x00, 0x00, 0x00];
    const KEY: [u8; 4] = [0x32, 0x02, 0x10, 0x00];
    const INTER: [u8; 4] = [0x32, 0x02, 0x30, 0x00];
    const PADDING: [u8; 4] = [0x7a, 0x02, 0x00, 0x00];

    /// An Annex B stream of `units`, each behind a four-byte start code.
    fn annex_b(units: &[&[u8]]) -> Vec<u8> {
        units.iter().flat_map(|unit| SC.iter().chain(unit.iter()).copied()).collect()
    }

    fn h264_header() -> Vec<u8> {
        annex_b(&[&H264_SPS, &H264_PPS])
    }

    #[test]
    fn an_h264_key_frame_without_its_sets_gets_the_kept_ones_in_front() {
        let mut shaper = Shaper::new(VideoCodec::H264, &h264_header(), 1024);
        let packet = annex_b(&[&H264_AUD_UNIT, &H264_IDR, &H264_FILL, &H264_FILL]);
        let out = shaper.shape(&packet).unwrap();
        assert!(out.keyframe);
        assert_eq!(out.data, annex_b(&[&H264_SPS, &H264_PPS, &H264_IDR]));
        assert!(nal::inspect(VideoCodec::H264, out.data).is_random_access_point());
    }

    #[test]
    fn a_delta_frame_loses_its_aud_and_filler_and_is_not_copied() {
        let mut shaper = Shaper::new(VideoCodec::H264, &h264_header(), 1024);
        let packet = annex_b(&[&H264_AUD_UNIT, &H264_P, &H264_FILL]);
        let out = shaper.shape(&packet).unwrap();
        assert!(!out.keyframe);
        assert_eq!(out.data, annex_b(&[&H264_P]));
        assert!(std::ptr::eq(out.data.as_ptr(), packet[6..].as_ptr()), "a view, not a copy");
        // A three-byte start code before the slice and filler in the middle, which stays.
        let mut mixed = annex_b(&[&H264_AUD_UNIT]);
        mixed.extend_from_slice(&[0, 0, 1]);
        mixed.extend_from_slice(&H264_P);
        mixed.extend_from_slice(&annex_b(&[&H264_FILL, &H264_P]));
        let out = shaper.shape(&mixed).unwrap();
        assert_eq!(out.data, &mixed[6..], "from the three-byte code, inner filler kept");
    }

    #[test]
    fn a_key_frame_with_its_own_sets_passes_and_they_become_the_kept_header() {
        let mut shaper = Shaper::new(VideoCodec::H264, &h264_header(), 1024);
        let newer_sps = [0x67, 0x64, 0x00, 0x2a, 0xac];
        let packet = annex_b(&[&newer_sps, &H264_PPS, &H264_IDR]);
        let out = shaper.shape(&packet).unwrap();
        assert_eq!((out.data, out.keyframe), (&packet[..], true));
        assert_eq!(shaper.header(), annex_b(&[&newer_sps, &H264_PPS]));
        // The next key frame without sets gets the newer ones.
        let idr = annex_b(&[&H264_IDR]);
        let out = shaper.shape(&idr).unwrap();
        assert_eq!(out.data, annex_b(&[&newer_sps, &H264_PPS, &H264_IDR]));
    }

    #[test]
    fn hevc_frames_are_shaped_by_their_own_unit_types() {
        let header = annex_b(&[&HEVC_VPS, &HEVC_SPS, &HEVC_PPS]);
        let mut shaper = Shaper::new(VideoCodec::Hevc, &header, 1024);
        let key = annex_b(&[&HEVC_AUD_UNIT, &HEVC_IDR, &HEVC_FILL]);
        let out = shaper.shape(&key).unwrap();
        assert!(out.keyframe);
        assert_eq!(out.data, annex_b(&[&HEVC_VPS, &HEVC_SPS, &HEVC_PPS, &HEVC_IDR]));
        let delta = annex_b(&[&HEVC_AUD_UNIT, &HEVC_TRAIL]);
        let out = shaper.shape(&delta).unwrap();
        assert_eq!((out.data, out.keyframe), (&annex_b(&[&HEVC_TRAIL])[..], false));
        // An HEVC key frame lacking only its VPS has no whole header: it gets the kept one, and
        // the stream then carries the SPS and PPS twice, which a decoder takes.
        let partial = annex_b(&[&HEVC_SPS, &HEVC_PPS, &HEVC_IDR]);
        let out = shaper.shape(&partial).unwrap();
        assert!(nal::inspect(VideoCodec::Hevc, out.data).is_random_access_point());
        assert_eq!(&out.data[..header.len()], header);
    }

    #[test]
    fn an_av1_key_frame_gets_the_sequence_header_after_its_delimiter() {
        let mut shaper = Shaper::new(VideoCodec::Av1, &SEQ, 1024);
        let key = [&TD[..], &KEY, &PADDING].concat();
        let out = shaper.shape(&key).unwrap();
        assert!(out.keyframe);
        assert_eq!(out.data, [&TD[..], &SEQ, &KEY].concat());
        assert!(obu::inspect(out.data).unwrap().is_random_access_point());
        // Without a delimiter the header goes first.
        let out = shaper.shape(&KEY).unwrap();
        assert_eq!(out.data, [&SEQ[..], &KEY].concat());
        let inter = [&TD[..], &INTER, &PADDING, &PADDING].concat();
        let out = shaper.shape(&inter).unwrap();
        assert_eq!((out.data, out.keyframe), (&[&TD[..], &INTER].concat()[..], false));
        // A key frame with its own, other header passes and keeps that header.
        let other = [0x0a, 0x03, 0x00, 0x00, 0x08];
        let own = [&TD[..], &other, &KEY].concat();
        assert_eq!(shaper.shape(&own).unwrap().data, own);
        assert_eq!(shaper.header(), other);
    }

    #[test]
    fn a_packet_that_does_not_read_is_an_error_or_passes_untouched() {
        let mut shaper = Shaper::new(VideoCodec::Av1, &SEQ, 1024);
        assert_eq!(
            shaper.shape(&[0x32, 0x05, 0x10]),
            Err(ShapeError::Obu(ObuError::Truncated { at: 0 }))
        );
        // Bytes without a start code are no Annex B unit: no key frame, nothing trimmed.
        let mut shaper = Shaper::new(VideoCodec::H264, &h264_header(), 1024);
        let out = shaper.shape(&[1, 2, 3]).unwrap();
        assert_eq!((out.data, out.keyframe), (&[1_u8, 2, 3][..], false));
        // Only an AUD: nothing left.
        assert_eq!(shaper.shape(&annex_b(&[&H264_AUD_UNIT])).unwrap().data, &[] as &[u8]);
        assert_eq!(shaper.shape(&[]).unwrap().data, &[] as &[u8]);
    }

    #[test]
    fn a_key_frame_beyond_the_room_reserved_at_open_is_an_error_not_a_reallocation() {
        let header = h264_header();
        let mut shaper = Shaper::new(VideoCodec::H264, &header, header.len() + 4);
        let idr = annex_b(&[&H264_IDR]);
        assert_eq!(idr.len(), 8);
        assert_eq!(
            shaper.shape(&idr),
            Err(ShapeError::TooLarge { frame: 8, header: header.len(), room: header.len() + 4 })
        );
        let mut roomy = Shaper::new(VideoCodec::H264, &header, header.len() + 8);
        assert!(roomy.shape(&idr).is_ok(), "exactly the room fits");
    }

    /// The black-frame rule's reading: the header of a packet, or of what a runtime names at
    /// open, only when it is whole.
    #[test]
    fn the_header_of_a_packet_is_read_only_when_it_is_whole() {
        let key = annex_b(&[&H264_AUD_UNIT, &H264_SPS, &H264_PPS, &H264_IDR]);
        assert_eq!(header_of(VideoCodec::H264, &key), Some(h264_header()));
        assert_eq!(header_of(VideoCodec::H264, &annex_b(&[&H264_SPS, &H264_IDR])), None);
        // Three-byte start codes come back as four.
        let short = [0, 0, 1, 0x67, 0x64, 0, 0, 1, 0x68, 0xee];
        assert_eq!(
            header_of(VideoCodec::H264, &short),
            Some(annex_b(&[&[0x67, 0x64], &[0x68, 0xee]]))
        );
        let hevc = annex_b(&[&HEVC_VPS, &HEVC_SPS, &HEVC_PPS, &HEVC_IDR]);
        assert_eq!(
            header_of(VideoCodec::Hevc, &hevc),
            Some(annex_b(&[&HEVC_VPS, &HEVC_SPS, &HEVC_PPS]))
        );
        assert_eq!(header_of(VideoCodec::Hevc, &annex_b(&[&HEVC_SPS, &HEVC_PPS])), None);
        // A header in another order comes back in the stream's.
        let unordered = annex_b(&[&HEVC_SPS, &HEVC_PPS, &HEVC_VPS]);
        assert_eq!(
            header_of(VideoCodec::Hevc, &unordered),
            Some(annex_b(&[&HEVC_VPS, &HEVC_SPS, &HEVC_PPS]))
        );
        assert_eq!(header_of(VideoCodec::Av1, &[&TD[..], &SEQ, &KEY].concat()), Some(SEQ.to_vec()));
        assert_eq!(header_of(VideoCodec::Av1, &[&TD[..], &KEY].concat()), None);
        // An `av1C` record (marker bit set) is no OBU stream.
        assert_eq!(header_of(VideoCodec::Av1, &[0x81, 0x08, 0x0c, 0x00, 0x0a, 0x03]), None);
    }
}
