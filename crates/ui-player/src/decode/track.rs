//! One mixed track on the decode thread: its AAC decoder, its ring and where its next packet
//! goes (module doc of `sound`: segments, refill, gaps, channels).

use std::ops::Range;

use bsp_media::{AudioDecoder, MediaTime, Mp4File, Track};
use rtrb::Producer;

use crate::audio::shared::Shared;
use crate::seek::AudioSeek;
use crate::state::FailReason;

/// The most frames one AAC packet decodes to: HE-AAC doubles AAC-LC's 1024.
pub(super) const MAX_PACKET: usize = 2048;

/// The frames of a packet's `frames` that play: first what `skip` still asks to drop goes, then
/// at most `left` stay; both count down.
pub(super) fn keep(frames: usize, skip: &mut u64, left: &mut u64) -> Range<usize> {
    let skipped = usize::try_from(*skip).unwrap_or(usize::MAX).min(frames);
    let kept = usize::try_from(*left).unwrap_or(usize::MAX).min(frames - skipped);
    *skip -= u64::try_from(skipped).unwrap_or(0);
    *left -= u64::try_from(kept).unwrap_or(0);
    skipped..skipped + kept
}

/// One mixed track.
pub(super) struct TrackDecode {
    track: usize,
    slot: usize,
    /// `None` when the track's configuration did not open a decoder: it stays silent.
    decoder: Option<AudioDecoder>,
    rate: u32,
    timescale: u32,
    ring: Producer<f32>,
    /// Frames written to the ring since it was made.
    written: u64,
    /// The next packet to decode, and the first one that plays (before it: the pre-roll).
    next: usize,
    first: usize,
    /// Where the next packet should start, in media ticks; `None` before the first one.
    expected: Option<i64>,
    skip: u64,
    pad: u64,
    left: u64,
    done: bool,
    /// The last refill reached the target.
    full: bool,
    packet: Vec<u8>,
    pcm: Vec<f32>,
    /// Why the clip fails: a packet's bytes did not read (`video`, Errors).
    lost: Option<FailReason>,
}

impl TrackDecode {
    pub(super) fn new(
        (track, slot): (usize, usize),
        decoder: Option<AudioDecoder>,
        (rate, timescale): (u32, u32),
        ring: Producer<f32>,
    ) -> Self {
        Self {
            track,
            slot,
            decoder,
            rate,
            timescale: timescale.max(1),
            ring,
            written: 0,
            next: 0,
            first: 0,
            expected: None,
            skip: 0,
            pad: 0,
            left: 0,
            done: true,
            full: false,
            packet: Vec::new(),
            pcm: Vec::with_capacity(MAX_PACKET * 2),
            lost: None,
        }
    }

    /// The track's index in the file.
    pub(super) fn track(&self) -> usize {
        self.track
    }

    pub(super) fn slot(&self) -> usize {
        self.slot
    }

    /// Frames written to the ring since it was made.
    pub(super) fn written(&self) -> u64 {
        self.written
    }

    /// The packet decoded next, while the segment has one.
    pub(super) fn next_packet(&self) -> Option<usize> {
        (!self.done).then_some(self.next)
    }

    /// Why the clip fails, once a packet did not read.
    pub(super) fn lost(&self) -> Option<FailReason> {
        self.lost
    }

    /// Nothing more to decode in this segment.
    pub(super) fn done(&self) -> bool {
        self.done
    }

    /// The ring was full after the last refill and is below `low` frames now: the thread woke
    /// late (`audio::headroom`).
    pub(super) fn ran_low(&self, low: usize) -> bool {
        self.full && !self.done && self.filled() < low
    }

    fn frames(&self, ticks: i64) -> u64 {
        let frames = MediaTime::new(ticks.max(0), self.timescale).rescale(self.rate);
        u64::try_from(frames).unwrap_or(0)
    }

    fn filled(&self) -> usize {
        (self.ring.buffer().capacity() - self.ring.slots()) / 2
    }

    /// Starts the segment `plan` (none: nothing left to play).
    pub(super) fn start(&mut self, track: &Track, plan: Option<AudioSeek>) {
        self.full = false;
        self.expected = None;
        let Some(plan) = plan.filter(|_| self.decoder.is_some()) else {
            self.done = true;
            return;
        };
        if let Some(decoder) = &mut self.decoder {
            decoder.reset();
        }
        let first_pts = track.samples.get(plan.first).map_or(0, |sample| sample.pts);
        self.next = plan.preroll.unwrap_or(plan.first);
        self.first = plan.first;
        self.skip = self.frames(i64::try_from(plan.skip).unwrap_or(0));
        self.pad = self.frames(i64::try_from(plan.pad).unwrap_or(0));
        let from = first_pts.saturating_add(i64::try_from(plan.skip).unwrap_or(0));
        self.left = self.frames(plan.end.saturating_sub(from));
        self.done = self.left == 0;
    }

    /// Decodes until the ring holds `target` frames, the ring is full or the track ended.
    pub(super) fn fill(&mut self, file: &Mp4File, target: usize, shared: &Shared) {
        #[cfg(feature = "test-support")]
        let before = self.written;
        self.top_up(file, target, shared);
        #[cfg(feature = "test-support")]
        if self.written != before {
            shared.null_filled();
        }
    }

    fn top_up(&mut self, file: &Mp4File, target: usize, shared: &Shared) {
        while !self.done {
            if self.filled() >= target {
                self.full = true;
                return;
            }
            if self.pad > 0 {
                self.write_silence();
            } else if self.ring.slots() < MAX_PACKET * 2 {
                break;
            } else {
                self.decode_next(file);
            }
        }
        self.full = false;
        if self.done {
            shared.set_finished(self.slot, true);
        }
    }

    fn write_silence(&mut self) {
        let room = u64::try_from(self.ring.slots() / 2).unwrap_or(0);
        let frames = usize::try_from(self.pad.min(room)).unwrap_or(0);
        if let Ok(chunk) = self.ring.write_chunk_uninit(frames * 2) {
            chunk.fill_from_iter(std::iter::repeat(0.0));
            self.pad -= u64::try_from(frames).unwrap_or(0);
            self.written += u64::try_from(frames).unwrap_or(0);
        }
    }

    fn decode_next(&mut self, file: &Mp4File) {
        let Some(sample) = file.samples(self.track).get(self.next).copied() else {
            self.done = true;
            return;
        };
        if let Some(expected) = self.expected
            && sample.pts != expected
            && self.next >= self.first
        {
            self.expected = Some(sample.pts);
            if sample.pts < expected {
                self.skip += self.frames(expected - sample.pts);
            } else if self.mark_gap(self.frames(sample.pts - expected)) {
                return;
            }
        }
        let preroll = self.next < self.first;
        self.next += 1;
        self.expected = Some(if preroll {
            file.samples(self.track).get(self.first).map_or(sample.pts, |first| first.pts)
        } else {
            sample.pts.saturating_add(i64::from(sample.duration))
        });
        let Some(decoder) = &mut self.decoder else { return };
        let channels = usize::from(decoder.channels().max(1));
        if let Err(error) = file.read_sample(self.track, self.next - 1, &mut self.packet) {
            tracing::warn!(%error, packet = self.next - 1, "player: clip lost");
            self.lost = Some(FailReason::of(&error));
            self.done = true;
            return;
        }
        match decoder.decode(&self.packet, &mut self.pcm) {
            // The pre-roll only primes the decoder's overlap.
            Ok(_) if preroll => {}
            Ok(_) => self.write_pcm(channels),
            // The next packet's start finds the gap and fills it with silence.
            Err(error) => {
                tracing::warn!(%error, packet = self.next - 1, "player: audio packet skipped");
            }
        }
        if self.left == 0 {
            self.done = true;
        }
    }

    /// A gap of `frames` between two packets: what still lies before the segment's start is
    /// skipped, the rest becomes silence. Whether silence is due first.
    fn mark_gap(&mut self, frames: u64) -> bool {
        let skipped = frames.min(self.skip);
        self.skip -= skipped;
        let silent = (frames - skipped).min(self.left);
        self.left -= silent;
        self.pad += silent;
        self.pad > 0
    }

    fn write_pcm(&mut self, channels: usize) {
        let frames = self.pcm.len() / channels;
        let range = keep(frames, &mut self.skip, &mut self.left);
        let count = range.len().min(self.ring.slots() / 2);
        let Some(samples) = self.pcm.get(range.start * channels..(range.start + count) * channels)
        else {
            return;
        };
        let stereo = samples.chunks_exact(channels).flat_map(|frame| {
            let left = frame.first().copied().unwrap_or(0.0);
            [left, frame.get(1).copied().unwrap_or(left)]
        });
        if let Ok(chunk) = self.ring.write_chunk_uninit(count * 2) {
            chunk.fill_from_iter(stereo);
            self.written += u64::try_from(count).unwrap_or(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::keep;

    #[test]
    fn a_packet_drops_what_lies_before_the_start_and_stops_at_the_presented_end() {
        // Skip 1500 frames over two packets of 1024, then play 1000 frames.
        let (mut skip, mut left) = (1500, 1000);
        assert_eq!(keep(1024, &mut skip, &mut left), 1024..1024);
        assert_eq!(keep(1024, &mut skip, &mut left), 476..1024);
        assert_eq!((skip, left), (0, 452));
        assert_eq!(keep(1024, &mut skip, &mut left), 0..452);
        assert_eq!(keep(1024, &mut skip, &mut left), 0..0, "past the end");
        assert_eq!(left, 0);
    }
}
