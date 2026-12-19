//! One track from device packets to 48 kHz blocks: decode the device format, place the packet on
//! the [`Timeline`], resample, stamp, hand to the sink.
//!
//! The timeline runs at the source rate, so gaps are filled and drift is corrected before the
//! resampler, which then sees one continuous stream and keeps its exact time mapping
//! (`resample`). Output frame `m` of the track is stamped `start + m / 48000`.
//!
//! A device restart (loss, a new default microphone) starts a new segment: the timeline
//! restarts at the time of the next output frame, at the new device's rate, with a fresh
//! resampler. The old resampler's last few frames (its half kernel, under 1 ms) are dropped;
//! the gap until the new device's first packet becomes silence like any other gap.
//!
//! Work is done in pieces of at most `MAX_INPUT_FRAMES`, so the buffers sized at construction
//! hold every packet and every silence fill, and the steady state allocates nothing (RS-ENG-02).

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::TimeBase;

use crate::convert::SourceFormat;
use crate::error::AudioError;
use crate::resample::{MAX_INPUT_FRAMES, Resampler};
use crate::timeline::{Drift, Placement, Timeline, TimelineStats};
use crate::{AudioBlock, AudioSink, CHANNELS, SAMPLE_RATE};

/// One packet from a capture stream.
#[derive(Clone, Copy, Debug)]
pub struct Packet<'a> {
    /// The capture time of the packet's first frame.
    pub time: Timestamp,
    pub data: PacketData<'a>,
    /// The device flagged a glitch before this packet.
    pub discontinuity: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum PacketData<'a> {
    /// Frames in the stream's [`SourceFormat`].
    Samples(&'a [u8]),
    /// Frames the device marked silent (`AUDCLNT_BUFFERFLAGS_SILENT`); their bytes are not read.
    Silent { frames: u32 },
}

/// Format conversion, timeline and resampler of one track.
#[derive(Debug)]
pub struct TrackAssembler {
    format: SourceFormat,
    timeline: Timeline,
    output: Output,
    scratch: Vec<f32>,
    zeros: Vec<f32>,
}

/// The 48 kHz side: the resampler, the output position and its stamps.
#[derive(Debug)]
struct Output {
    track: AudioTrackKind,
    start: Timestamp,
    base: TimeBase,
    emitted: u64,
    resampler: Option<Resampler>,
    /// The last source frame, for a drift repeat.
    last_frame: [f32; CHANNELS],
}

impl TrackAssembler {
    /// A track whose first output frame sits at `start`.
    pub fn new(
        track: AudioTrackKind,
        format: SourceFormat,
        start: Timestamp,
    ) -> Result<Self, AudioError> {
        Ok(Self {
            format,
            timeline: Timeline::new(format.rate, start),
            output: Output {
                track,
                start,
                base: TimeBase::new(1, SAMPLE_RATE),
                emitted: 0,
                resampler: resampler_for(format)?,
                last_frame: [0.0; CHANNELS],
            },
            scratch: Vec::with_capacity(MAX_INPUT_FRAMES * CHANNELS),
            zeros: vec![0.0; MAX_INPUT_FRAMES * CHANNELS],
        })
    }

    /// Continues the track from a new stream in `format` (after a device restart).
    pub fn restart(&mut self, format: SourceFormat) -> Result<(), AudioError> {
        let resampler = resampler_for(format)?;
        self.timeline.restart(format.rate, self.output.next_time());
        self.output.resampler = resampler;
        self.format = format;
        Ok(())
    }

    pub fn format(&self) -> SourceFormat {
        self.format
    }

    /// 48 kHz frames handed to the sink so far.
    pub fn emitted(&self) -> u64 {
        self.output.emitted
    }

    pub fn stats(&self) -> TimelineStats {
        self.timeline.stats()
    }

    /// Places one packet and hands every finished frame to `sink`.
    pub fn packet<S: AudioSink + ?Sized>(&mut self, packet: Packet<'_>, sink: &mut S) {
        let frames = match packet.data {
            PacketData::Samples(bytes) => {
                u32::try_from(bytes.len() / self.format.bytes_per_frame().max(1))
                    .unwrap_or(u32::MAX)
            }
            PacketData::Silent { frames } => frames,
        };
        let placement = self.timeline.place(packet.time, frames, packet.discontinuity);
        self.silence(placement.silence, sink);
        match packet.data {
            PacketData::Samples(bytes) => self.samples(bytes, frames, placement, sink),
            PacketData::Silent { .. } => {
                let kept = u64::from(frames - placement.skip);
                let kept = match placement.drift {
                    Drift::None => kept,
                    Drift::Repeat => kept + 1,
                    Drift::Drop => kept.saturating_sub(1),
                };
                self.silence(kept, sink);
            }
        }
    }

    /// Emits silence when the source delivered nothing up to `now` (see `Timeline::idle`).
    pub fn idle<S: AudioSink + ?Sized>(&mut self, now: Timestamp, sink: &mut S) {
        let frames = self.timeline.idle(now);
        self.silence(frames, sink);
    }

    fn samples<S: AudioSink + ?Sized>(
        &mut self,
        bytes: &[u8],
        frames: u32,
        placement: Placement,
        sink: &mut S,
    ) {
        let width = self.format.bytes_per_frame();
        let skip = usize::try_from(placement.skip).unwrap_or(usize::MAX);
        let mut end = usize::try_from(frames).unwrap_or(0);
        if placement.drift == Drift::Drop {
            end = end.saturating_sub(1);
        }
        let Some(kept) = bytes.get(skip.saturating_mul(width)..end.saturating_mul(width)) else {
            return;
        };
        for piece in kept.chunks(MAX_INPUT_FRAMES * width) {
            self.scratch.clear();
            self.format.to_stereo(piece, &mut self.scratch);
            self.output.emit(&self.scratch, sink);
        }
        if placement.drift == Drift::Repeat {
            let frame = self.output.last_frame;
            self.output.emit(&frame, sink);
        }
    }

    fn silence<S: AudioSink + ?Sized>(&mut self, mut frames: u64, sink: &mut S) {
        while frames > 0 {
            let now = frames.min(MAX_INPUT_FRAMES as u64);
            let len = usize::try_from(now).unwrap_or(MAX_INPUT_FRAMES) * CHANNELS;
            self.output.emit(&self.zeros[..len], sink);
            frames -= now;
        }
    }
}

impl Output {
    fn emit<S: AudioSink + ?Sized>(&mut self, frames: &[f32], sink: &mut S) {
        if let [.., left, right] = frames {
            self.last_frame = [*left, *right];
        }
        let time = self.next_time();
        let out = match &mut self.resampler {
            Some(resampler) => resampler.process(frames),
            None => frames,
        };
        if out.is_empty() {
            return;
        }
        let count = out.len() / CHANNELS;
        sink.push(AudioBlock { track: self.track, time, frames: out });
        self.emitted += count as u64;
    }

    /// The stamp of the next output frame.
    fn next_time(&self) -> Timestamp {
        let frames = i64::try_from(self.emitted).unwrap_or(i64::MAX);
        self.start + self.base.span_of(frames).unwrap_or(TimeSpan::ZERO)
    }
}

fn resampler_for(format: SourceFormat) -> Result<Option<Resampler>, AudioError> {
    if format.rate == SAMPLE_RATE { Ok(None) } else { Resampler::new(format.rate).map(Some) }
}

#[cfg(test)]
#[path = "assembler_tests.rs"]
mod tests;
