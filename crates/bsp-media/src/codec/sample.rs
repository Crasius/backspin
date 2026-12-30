//! One encoded frame as the MP4 sample it becomes, without a copy of it: the sample is parts of the
//! frame, for HEVC and H.264 each behind its length, so whoever stores it copies once.

use std::ops::Range;

use bsp_model::clip::VideoCodec;

use super::{av1, nal};

/// The units a frame lists. One picture is one slice in what the app's encoders write, with a
/// message or two beside it. Our own number.
const LISTED: usize = 16;

/// Where a frame's first [`LISTED`] NAL units lie in it, a place the caller keeps for the next
/// frame. The units of one with more are looked for again wherever its sample goes.
pub type Units = [Range<usize>; LISTED];

/// The MP4 sample of one encoded frame (module doc).
#[derive(Clone, Copy, Debug)]
pub enum FrameSample<'a> {
    /// These bytes as they are.
    Whole(&'a [u8]),
    /// The `units` of `frame` and those in `rest`, a part of it, each behind its length in four
    /// bytes; `len` bytes in all.
    Units { frame: &'a [u8], units: &'a [Range<usize>], rest: (VideoCodec, &'a [u8]), len: usize },
}

/// The MP4 sample of one encoded frame of `codec` as the encoder wrote it: AV1 without its temporal
/// delimiters (the AV1 binding, 2.4), HEVC and H.264 with a length before each NAL unit and without
/// parameter sets ([`nal`], Two shapes of one stream). `units` is overwritten.
pub fn sample_of<'a>(codec: VideoCodec, frame: &'a [u8], units: &'a mut Units) -> FrameSample<'a> {
    match codec {
        VideoCodec::Av1 => FrameSample::Whole(av1::strip_temporal_delimiters(frame)),
        VideoCodec::Hevc | VideoCodec::H264 => {
            let mut found = nal::sample_units_of(codec, frame);
            let (mut listed, mut len, mut end) = (0, 0, 0);
            for (place, unit) in units.iter_mut().zip(&mut found) {
                (listed, len, end) = (listed + 1, len + nal::LENGTH_BYTES + unit.len(), unit.end);
                *place = unit;
            }
            let more: usize = found.map(|unit| nal::LENGTH_BYTES + unit.len()).sum();
            let rest = if more > 0 { frame.get(end..) } else { None };
            let rest = (codec, rest.unwrap_or_default());
            let units = units.get(..listed).unwrap_or_default();
            FrameSample::Units { frame, units, rest, len: len + more }
        }
    }
}

impl FrameSample<'_> {
    /// The sample's bytes.
    pub const fn len(self) -> usize {
        match self {
            Self::Whole(data) => data.len(),
            Self::Units { len, .. } => len,
        }
    }

    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Hands the sample to `put`, part by part and in order.
    pub fn each(self, mut put: impl FnMut(&[u8])) {
        match self {
            Self::Whole(data) => put(data),
            Self::Units { frame, units, rest: (codec, rest), .. } => {
                let mut put_unit = |unit: Option<&[u8]>| {
                    let unit = unit.unwrap_or_default();
                    // A NAL unit of 4 GiB does not exist; one would be written with a wrong length.
                    put(&u32::try_from(unit.len()).unwrap_or(u32::MAX).to_be_bytes());
                    put(unit);
                };
                for unit in units {
                    put_unit(frame.get(unit.clone()));
                }
                for unit in nal::sample_units_of(codec, rest) {
                    put_unit(rest.get(unit));
                }
            }
        }
    }

    pub fn to_vec(self) -> Vec<u8> {
        let mut sample = Vec::with_capacity(self.len());
        self.each(|part| sample.extend_from_slice(part));
        sample
    }
}
