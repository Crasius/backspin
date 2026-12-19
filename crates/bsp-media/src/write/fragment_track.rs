//! One track of a [`super::FragmentWriter`]: the samples of the open fragment, the timing that
//! places them (media origin, edit) and the access points for `mfra`.

use crate::edit::{Edit, EditInput, plan};
use crate::error::Result;
use crate::track::{MediaTime, Rounding, Sample, TrackSpec, rescale};
use crate::write::moof::AccessPoint;
use crate::write::sample_duration;

/// Fragments the access-point index holds without growing: two hours of 1 s GOPs.
const ACCESS_POINTS_RESERVED: usize = 7200;

pub(super) struct FragmentTrack {
    pub spec: TrackSpec,
    pub id: u32,
    /// The open fragment: per-sample durations, sizes and sync flags, and the bytes.
    pub durations: Vec<u32>,
    pub sizes: Vec<u32>,
    pub keyframes: Vec<bool>,
    pub data: Vec<u8>,
    /// The pts of the open fragment's first sample.
    pub first_pts: i64,
    pub last_pts: Option<i64>,
    /// The pts at media time 0, fixed when the init segment is written.
    pub media_origin: Option<i64>,
    pub edit: Edit,
    /// The end of the last written sample.
    end_pts: i64,
    /// Samples written in closed fragments.
    pub samples: u64,
    pub access: Vec<AccessPoint>,
}

/// A finished track's durations for the init segment's patches.
pub(super) struct TrackDurations {
    /// Movie ticks, the empty edit included (`tkhd`).
    pub total: u64,
    /// Movie ticks presented (`elst`).
    pub presented: u64,
    /// Track ticks of all samples (`mdhd`).
    pub media: u64,
}

impl FragmentTrack {
    pub(super) fn new(spec: &TrackSpec, id: u32) -> Self {
        // Two GOPs of samples at the stream's rate; audio: about five seconds of AAC frames.
        let fps = spec.as_video().map(|v| usize::try_from(v.frame_rate.rounded().max(1)));
        let pending = match fps {
            Some(Ok(fps)) => 2 * fps,
            Some(Err(_)) | None => 256,
        };
        Self {
            spec: spec.clone(),
            id,
            durations: Vec::with_capacity(pending),
            sizes: Vec::with_capacity(pending),
            keyframes: Vec::with_capacity(pending),
            data: Vec::new(),
            first_pts: 0,
            last_pts: None,
            media_origin: None,
            edit: Edit::IDENTITY,
            end_pts: 0,
            samples: 0,
            access: Vec::with_capacity(ACCESS_POINTS_RESERVED),
        }
    }

    /// Whether the open fragment holds samples of this track.
    pub(super) fn is_pending(&self) -> bool {
        !self.sizes.is_empty()
    }

    /// Adds a checked sample (`data` without temporal delimiters) to the open fragment and fixes
    /// the previous sample's duration from the pts gap.
    pub(super) fn append(&mut self, sample: &Sample<'_>, data: &[u8], size: u32) -> Result<()> {
        if let (Some(last), Some(previous)) = (self.durations.last_mut(), self.last_pts) {
            *last = sample_duration(previous, Some(sample.pts), *last)?;
        }
        if self.sizes.is_empty() {
            self.first_pts = sample.pts;
        }
        let fallback = match &self.spec {
            TrackSpec::Video(v) => v.frame_duration(),
            TrackSpec::Audio(a) => a.config.frame_length,
        };
        self.durations.push(if sample.duration > 0 { sample.duration } else { fallback });
        self.sizes.push(size);
        self.keyframes.push(sample.keyframe);
        self.data.extend_from_slice(data);
        self.last_pts = Some(sample.pts);
        Ok(())
    }

    /// The open fragment's first decode time in track ticks since the media origin.
    pub(super) fn decode_time(&self) -> u64 {
        u64::try_from(self.first_pts - self.media_origin.unwrap_or(self.first_pts)).unwrap_or(0)
    }

    /// Fixes the media origin and the open edit for a presentation that starts at `start`
    /// (module doc of `fragment`, Init timing).
    pub(super) fn fix_edit(&mut self, start: MediaTime, movie_timescale: u32) {
        let ts = self.spec.timescale();
        let base = start.rescale(ts);
        let (origin, content_start) = if self.is_pending() {
            let priming = self.spec.as_audio().map_or(0, |a| i64::from(a.priming));
            (self.first_pts.min(base), self.first_pts + priming)
        } else {
            (base, base)
        };
        let timing =
            EditInput { timescale: ts, media_origin: origin, end_pts: i64::MAX, content_start };
        self.media_origin = Some(origin);
        self.edit = plan(&timing, start, None, movie_timescale).unwrap_or(Edit::IDENTITY);
    }

    /// Records the written fragment (traf `traf_number` of the moof at `moof_offset`) and empties
    /// the open fragment, keeping the buffers' capacity.
    pub(super) fn close_fragment(&mut self, moof_offset: u64, traf_number: u8, is_video: bool) {
        if !is_video || self.keyframes.first() == Some(&true) {
            let time = self.decode_time();
            self.access.push(AccessPoint { time, moof_offset, traf_number });
        }
        self.end_pts =
            self.last_pts.unwrap_or(0) + i64::from(self.durations.last().copied().unwrap_or(0));
        self.samples += u64::try_from(self.sizes.len()).unwrap_or(0);
        self.durations.clear();
        self.sizes.clear();
        self.keyframes.clear();
        self.data.clear();
    }

    /// The written samples' durations, in movie ticks at `movie_timescale` where `elst` and
    /// `tkhd` count them.
    pub(super) fn durations(&self, movie_timescale: u32) -> TrackDurations {
        let media = (self.end_pts - self.media_origin.unwrap_or(0)).max(0);
        let presented = if self.samples == 0 { 0 } else { (media - self.edit.media_time).max(0) };
        let presented =
            rescale(presented, self.spec.timescale(), movie_timescale, Rounding::Nearest);
        let presented = u64::try_from(presented).unwrap_or(0);
        TrackDurations {
            total: self.edit.empty + presented,
            presented,
            media: u64::try_from(media).unwrap_or(0),
        }
    }
}
