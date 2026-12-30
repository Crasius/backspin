//! The recording feeds: lock-free byte rings (rtrb, single producer, single consumer) from the
//! video thread and the audio encoder thread to the recording writer (crate doc, Queues).
//!
//! - **Records.** A [`HEADER`]-byte header (stream, flags, payload length, pts in 100 ns) and the
//!   packet. A record is committed in one piece, so the writer never sees half of one.
//! - **Bound and overflow.** The ring's size is fixed at creation and nothing grows. A packet that
//!   does not fit means the disk fell behind by the whole feed: the producer marks the feed as
//!   overflowed and the caller drops it, which ends the recording with a finished file instead of
//!   one with a hole (PL-02 for a recording: no silent gap).
//! - **End.** The writer ends when the producer is gone and every record is read. A producer
//!   that ends the video before the recording stops says why ([`FeedProducer::cut`]): the device
//!   did not come back (`control::live`, Device loss), the capture of a parked buffer the
//!   recording waited for did not come back (`control::live`, A recording waits), the video's
//!   format changed under the recording (`crate::ring`, Generations) or its last frames failed in
//!   the encoder. The writer then ends the file at the video's end. A sound track says so too when
//!   its last chunks are missing, which the recording's result names.
//! - **Wake.** The producer owns the writer's thread ([`FeedProducer::wakes`]) and unparks it when
//!   there is work worth a wake: after a video keyframe, which closes the fragment before it, once
//!   a quarter of the feed came since the last wake, after an overflow and when it goes, cut or
//!   not. A record alone wakes nobody: the writer would only copy it into the open fragment,
//!   which reaches the file with the next keyframe, so a wake a packet (300 a second at 144 fps
//!   with three tracks) made nothing safer. The writer parks without a timeout while it has
//!   nothing to read. An unpark takes no lock and allocates nothing, and one that comes before the
//!   park makes that park return at once, so no wake is lost.
//! - **Copies.** Pushing copies the packet into the ring and allocates nothing. The writer reads
//!   each record in place ([`FeedConsumer::next`]) and its fragment writer copies the bytes once,
//!   into the open fragment; only a record split by the ring's wrap, once per turn of the ring,
//!   goes through a scratch buffer first.

#![warn(clippy::indexing_slicing)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::thread::Thread;

use bsp_i18n::t;
use bsp_media::codec::FrameSample;
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::Timestamp;

/// Bytes before each payload.
pub(crate) const HEADER: usize = 16;

/// Which stream a record belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stream {
    Video,
    Audio(AudioTrackKind),
}

/// One packet as the writer reads it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Record<'a> {
    pub(crate) stream: Stream,
    pub(crate) pts: Timestamp,
    pub(crate) keyframe: bool,
    pub(crate) data: &'a [u8],
}

/// Why a producer ended its feed before the recording stopped (module doc, End).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cut {
    /// The GPU device was lost and the rebuild's tries are spent.
    DeviceLost,
    /// The encoder reopened with another sequence header, which one file cannot take.
    FormatChanged,
    /// The recording waited for its parked buffer's resume, and the resume's tries are spent
    /// (`control::live`, A recording waits).
    CaptureLost,
    /// The encoder failed with the last of the stream, which the recording ends without.
    Failed,
    /// The track brought no sound any more, and its encoder kept the last of it.
    Silent,
}

impl Cut {
    /// The reason the user reads.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::DeviceLost => t!("recording.device_lost"),
            Self::FormatChanged => t!("recording.format_changed"),
            Self::CaptureLost => t!("recording.capture_lost"),
            Self::Failed => t!("lost.failed"),
            Self::Silent => t!("lost.silent"),
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::DeviceLost => 1,
            Self::FormatChanged => 2,
            Self::CaptureLost => 3,
            Self::Failed => 4,
            Self::Silent => 5,
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::DeviceLost),
            2 => Some(Self::FormatChanged),
            3 => Some(Self::CaptureLost),
            4 => Some(Self::Failed),
            5 => Some(Self::Silent),
            _ => None,
        }
    }
}

/// What both ends of a feed see besides the records.
#[derive(Debug, Default)]
struct Flags {
    overflowed: AtomicBool,
    /// A [`Cut`]'s code, 0 for none.
    cut: AtomicU8,
}

/// The writer's thread, unparked when dropped (module doc, Wake); `None` for a feed whose
/// reader never parks.
struct Writer(Option<Thread>);

impl Writer {
    fn wake(&self) {
        if let Some(thread) = &self.0 {
            thread.unpark();
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.wake();
    }
}

pub(crate) struct FeedProducer {
    ring: rtrb::Producer<u8>,
    flags: Arc<Flags>,
    /// The bytes pushed since the writer was woken (module doc, Wake).
    unannounced: usize,
    /// Last, so it drops after `ring`: the writer it wakes sees the producer gone.
    writer: Writer,
}

pub(crate) struct FeedConsumer {
    ring: rtrb::Consumer<u8>,
    flags: Arc<Flags>,
}

/// A feed of `bytes` bytes.
pub(crate) fn feed(bytes: usize) -> (FeedProducer, FeedConsumer) {
    let (producer, consumer) = rtrb::RingBuffer::new(bytes);
    let flags = Arc::new(Flags::default());
    let producer = FeedProducer {
        ring: producer,
        flags: Arc::clone(&flags),
        unannounced: 0,
        writer: Writer(None),
    };
    (producer, FeedConsumer { ring: consumer, flags })
}

impl FeedProducer {
    /// Wakes `writer` from now on (module doc, Wake); called before the first record.
    pub(crate) fn wakes(&mut self, writer: Thread) {
        self.writer = Writer(Some(writer));
    }

    /// Appends one record of `stream` ([`Self::append`]).
    pub(crate) fn push(
        &mut self,
        stream: Stream,
        pts: Timestamp,
        keyframe: bool,
        data: &[u8],
    ) -> bool {
        self.append(stream, pts, keyframe, FrameSample::Whole(data))
    }

    /// Appends a frame of the video ([`Self::append`]).
    pub(crate) fn push_video(
        &mut self,
        pts: Timestamp,
        keyframe: bool,
        sample: FrameSample<'_>,
    ) -> bool {
        self.append(Stream::Video, pts, keyframe, sample)
    }

    /// Appends one record; `false` when it does not fit: the feed is marked overflowed and the
    /// caller drops it.
    fn append(
        &mut self,
        stream: Stream,
        pts: Timestamp,
        keyframe: bool,
        data: FrameSample<'_>,
    ) -> bool {
        let header = encode_header(stream, pts, keyframe, data.len());
        let total = HEADER + data.len();
        let Ok(mut chunk) = self.ring.write_chunk(total) else {
            self.flags.overflowed.store(true, Ordering::Release);
            self.writer.wake();
            return false;
        };
        let (first, second) = chunk.as_mut_slices();
        let mut halves = Halves { out: first, next: second };
        halves.put(&header);
        data.each(|part| halves.put(part));
        chunk.commit_all();
        self.unannounced += total;
        if keyframe || self.unannounced >= self.ring.buffer().capacity() / 4 {
            self.unannounced = 0;
            self.writer.wake();
        }
        true
    }

    /// Ends the feed before the recording stops, for `why` (module doc, End).
    pub(crate) fn cut(self, why: Cut) {
        self.flags.cut.store(why.code(), Ordering::Release);
    }

    /// The bytes written and not yet read (`clips::save_measure_tests`).
    #[cfg(test)]
    pub(crate) fn used(&self) -> usize {
        self.ring.buffer().capacity() - self.ring.slots()
    }
}

impl FeedConsumer {
    /// The pts of the next record, which stays in the ring; `None` when none waits.
    pub(crate) fn next_pts(&mut self) -> Option<Timestamp> {
        self.header().map(|(_, pts, _, _)| pts)
    }

    /// The next record's header. Nothing is committed: it stays until its payload is read.
    fn header(&mut self) -> Option<(Stream, Timestamp, bool, usize)> {
        let mut header = [0_u8; HEADER];
        let chunk = self.ring.read_chunk(HEADER).ok()?;
        let (first, second) = chunk.as_slices();
        for (slot, byte) in header.iter_mut().zip(first.iter().chain(second)) {
            *slot = *byte;
        }
        decode_header(&header)
    }

    /// Hands the next whole record to `take` and returns what it returns; `None` when none is
    /// complete yet. The payload is borrowed from the ring; only one split by the ring's wrap is
    /// copied, into `scratch` (module doc).
    pub(crate) fn next<R>(
        &mut self,
        scratch: &mut Vec<u8>,
        take: impl FnOnce(Record<'_>) -> R,
    ) -> Option<R> {
        let (stream, pts, keyframe, len) = self.header()?;
        let chunk = self.ring.read_chunk(HEADER + len).ok()?;
        let (first, second) = chunk.as_slices();
        let data = if second.is_empty() {
            first.get(HEADER..).unwrap_or_default()
        } else if let Some(at) = HEADER.checked_sub(first.len()) {
            second.get(at..).unwrap_or_default()
        } else {
            scratch.clear();
            scratch.extend_from_slice(first.get(HEADER..).unwrap_or_default());
            scratch.extend_from_slice(second);
            scratch.as_slice()
        };
        let taken = take(Record { stream, pts, keyframe, data });
        chunk.commit_all();
        Some(taken)
    }

    /// The producer is gone.
    pub(crate) fn is_abandoned(&self) -> bool {
        self.ring.is_abandoned()
    }

    /// The producer is gone and every record was read.
    pub(crate) fn is_finished(&self) -> bool {
        self.ring.is_abandoned() && self.ring.is_empty()
    }

    /// A packet did not fit: the recording ends at the last whole record.
    pub(crate) fn overflowed(&self) -> bool {
        self.flags.overflowed.load(Ordering::Acquire)
    }

    /// Why the producer ended the feed early, if it did (module doc, End).
    pub(crate) fn cut(&self) -> Option<Cut> {
        Cut::from_code(self.flags.cut.load(Ordering::Acquire))
    }
}

/// What is left of a ring chunk's two halves, together exactly as long as the record.
struct Halves<'a> {
    out: &'a mut [u8],
    next: &'a mut [u8],
}

impl Halves<'_> {
    /// Copies `part` behind what is there.
    fn put(&mut self, part: &[u8]) {
        let (now, rest) = part.split_at(part.len().min(self.out.len()));
        for (half, part) in [(&mut self.out, now), (&mut self.next, rest)] {
            if let Some(place) = half.split_off_mut(..part.len()) {
                place.copy_from_slice(part);
            }
        }
        if self.out.is_empty() {
            self.out = std::mem::take(&mut self.next);
        }
    }
}

fn encode_header(stream: Stream, pts: Timestamp, keyframe: bool, len: usize) -> [u8; HEADER] {
    let mut header = [0_u8; HEADER];
    let kind = match stream {
        Stream::Video => 0,
        Stream::Audio(AudioTrackKind::Game) => 1,
        Stream::Audio(AudioTrackKind::System) => 2,
        Stream::Audio(AudioTrackKind::Microphone) => 3,
    };
    let len = u32::try_from(len).unwrap_or(u32::MAX).to_le_bytes();
    let fields = [kind, u8::from(keyframe), 0, 0];
    for (slot, byte) in
        header.iter_mut().zip(fields.iter().chain(&len).chain(&pts.as_hns().to_le_bytes()))
    {
        *slot = *byte;
    }
    header
}

fn decode_header(header: &[u8; HEADER]) -> Option<(Stream, Timestamp, bool, usize)> {
    let [kind, flags, _, _, l0, l1, l2, l3, rest @ ..] = *header;
    let stream = match kind {
        0 => Stream::Video,
        1 => Stream::Audio(AudioTrackKind::Game),
        2 => Stream::Audio(AudioTrackKind::System),
        3 => Stream::Audio(AudioTrackKind::Microphone),
        _ => return None,
    };
    let len = usize::try_from(u32::from_le_bytes([l0, l1, l2, l3])).ok()?;
    Some((stream, Timestamp::from_hns(i64::from_le_bytes(rest)), flags & 1 == 1, len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_come_out_whole_in_order_across_the_ring_wrap() {
        let (mut producer, mut consumer) = feed(100);
        let mut scratch = Vec::new();
        let mut copied = 0;
        for round in 0..20_i64 {
            let data = vec![u8::try_from(round).unwrap(); 30];
            let stream =
                if round % 2 == 0 { Stream::Video } else { Stream::Audio(AudioTrackKind::Game) };
            assert!(producer.push(stream, Timestamp::from_hns(round), round % 4 == 0, &data));
            scratch.clear();
            let read = consumer.next(&mut scratch, |record| {
                assert_eq!(record.stream, stream);
                assert_eq!(record.pts, Timestamp::from_hns(round));
                assert_eq!(record.keyframe, round % 4 == 0);
                assert_eq!(record.data, data.as_slice());
            });
            assert!(read.is_some());
            copied += usize::from(!scratch.is_empty());
            assert!(consumer.next(&mut scratch, |_| ()).is_none());
        }
        // 46-byte records in a 100-byte ring: the payload of one in four or five straddles the
        // wrap; every other one is read in place.
        assert!((1..20).contains(&copied), "{copied} of 20 payloads went through the scratch");
        drop(producer);
        assert!(consumer.is_finished() && !consumer.overflowed() && consumer.cut().is_none());
    }

    #[test]
    fn a_cut_feed_ends_with_its_reason_after_its_records() {
        let (mut producer, mut consumer) = feed(256);
        assert!(producer.push(Stream::Video, Timestamp::from_hns(1), true, &[7; 40]));
        producer.cut(Cut::DeviceLost);
        assert_eq!(consumer.cut(), Some(Cut::DeviceLost));
        assert!(!consumer.is_finished(), "one record is left");
        assert_eq!(consumer.next(&mut Vec::new(), |record| record.keyframe), Some(true));
        assert!(consumer.is_finished());
    }
}
