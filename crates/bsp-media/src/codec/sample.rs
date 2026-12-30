//! One encoded frame as the MP4 sample it becomes, without a copy of it: the sample is parts of the
//! frame, for HEVC and H.264 each behind its length, so whoever stores it copies once.

use std::ops::Range;

use bsp_model::clip::VideoCodec;

use super::{av1, nal};

/// Where a frame's NAL units lie in it; kept by the caller for the next frame, so it grows only for
/// one with more units than any before, and a frame has few.
pub type Units = Vec<Range<usize>>;

/// The MP4 sample of one encoded frame (module doc).
#[derive(Clone, Copy, Debug)]
pub enum FrameSample<'a> {
    /// These bytes as they are.
    Whole(&'a [u8]),
    /// The `units` of `frame`, each behind its length in four bytes; `len` bytes in all.
    Units { frame: &'a [u8], units: &'a [Range<usize>], len: usize },
}

/// The MP4 sample of one encoded frame of `codec` as the encoder wrote it: AV1 without its temporal
/// delimiters (the AV1 binding, 2.4), HEVC and H.264 with a length before each NAL unit and without
/// parameter sets ([`nal`], Two shapes of one stream). `units` is overwritten.
pub fn sample_of<'a>(codec: VideoCodec, frame: &'a [u8], units: &'a mut Units) -> FrameSample<'a> {
    match codec {
        VideoCodec::Av1 => FrameSample::Whole(av1::strip_temporal_delimiters(frame)),
        VideoCodec::Hevc | VideoCodec::H264 => {
            units.clear();
            units.extend(nal::sample_units_of(codec, frame));
            let len = units.iter().map(|unit| nal::LENGTH_BYTES + unit.len()).sum();
            FrameSample::Units { frame, units, len }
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
            Self::Units { frame, units, .. } => {
                for unit in units {
                    // A NAL unit of 4 GiB does not exist; one would be written with a wrong length.
                    put(&u32::try_from(unit.len()).unwrap_or(u32::MAX).to_be_bytes());
                    put(frame.get(unit.clone()).unwrap_or_default());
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
