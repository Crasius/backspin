//! The conversion thread's per-frame logic without the GPU: capture arrivals through the
//! `FramePacer` into encode items (PL-05). It is generic over the frame types, so the
//! allocation-free test (RS-ENG-02) runs it with plain tokens and the thread with texture leases.
//!
//! - **Arrivals.** Each arrival gets a sequence number, the pacer's token, and its capture lease
//!   is parked until the pacer decides. The pacer holds one pending arrival and the arrival being
//!   pushed may close it, so at most two leases are parked; [`PARKED`] slots leave room, and a
//!   full set drops the oldest parked lease (counted).
//! - **Fresh slot.** An output target from the pool, the conversion into it, then
//!   [`EncodeItem::Fresh`]. With every target taken, the oldest queued item is dropped (counted)
//!   and the pool asked again; still none, or a failed conversion, and the slot repeats the last
//!   frame instead (counted as dropped), so the output rate stays constant.
//! - **Repeated slot.** [`EncodeItem::Repeat`]: the encoder submits its current target again.
//! - **Counters.** Every loss adds to `frames_dropped`; [`Pacing::publish`] adds the pacer's
//!   duplicates and paced-out arrivals since the last call.
//! - **Output size.** The first frame sets it: [`target_size`] of its content size, the
//!   resolution setting and, once an encoder opened, NVENC's largest AV1 frame (even, aspect
//!   kept, never larger than the content), its width floored to what the session's encoder
//!   codes (`bsp_encode::width_step`). A later content whose target is larger and smaller
//!   on neither axis, and stays so for [`GROW_HOLD`] ([`SizeFollow`]), is proposed to the encoder
//!   thread, which takes it while no recording's feed is installed ([`OutputSize`]): one file
//!   keeps one size, so a recording keeps its own and the output grows after it. A content whose
//!   target is smaller on any axis keeps the current output and is scaled into it, as is a
//!   larger one while a recording runs. The size outlives the session's video stages, so a
//!   device rebuild keeps it.

use std::sync::atomic::{AtomicU64, Ordering};

use bsp_capture::{FramePacer, Paced, PacerStats};
use bsp_gpu::{GpuError, output_size};
use bsp_model::settings::OutputResolution;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{FrameRate, FrameSize};

use crate::frame::handoff::HandOff;
#[cfg(test)]
use crate::frame::trace;
use crate::stats::StageCounters;

/// Frames the encode hand-off holds (module doc of `crate`, Queues).
pub(crate) const ENCODE_DEPTH: usize = 2;
/// Capture leases waiting for the pacer's decision.
pub(crate) const PARKED: usize = 4;

/// How long a larger content size must hold before the output grows to it, our own: a window
/// dragged larger or a game switching modes passes through sizes for a moment, and a second is
/// past such a step and short against a session (module doc, Output size).
pub(crate) const GROW_HOLD: TimeSpan = TimeSpan::from_secs(1);

/// The NV12 size for content of `content` (module doc, Output size): `bsp_gpu::output_size`, then
/// fitted within `max`, NVENC's largest frame, when it is known, then the width floored to a
/// multiple of `width_step`.
pub(crate) fn target_size(
    content: FrameSize,
    resolution: OutputResolution,
    max: Option<FrameSize>,
    width_step: u32,
) -> Result<FrameSize, GpuError> {
    let size = output_size(content, resolution)?;
    let size = max.map_or(size, |max| fit_within(size, max));
    let width = size.width - size.width % width_step;
    Ok(FrameSize::new(width.max(width_step), size.height))
}

/// `size` scaled down to fit `max` with its aspect kept, both sides floored to even; `size`
/// itself when it fits.
fn fit_within(size: FrameSize, max: FrameSize) -> FrameSize {
    if size.width <= max.width && size.height <= max.height {
        return size;
    }
    let (w, h) = (u64::from(size.width), u64::from(size.height));
    let (max_w, max_h) = (u64::from(max.width), u64::from(max.height));
    // The tighter axis decides: w / max_w against h / max_h, compared without division.
    let (w, h) =
        if w * max_h >= h * max_w { (max_w, h * max_w / w) } else { (w * max_h / h, max_h) };
    let even = |side: u64| u32::try_from(side).unwrap_or(u32::MAX).max(2) & !1;
    FrameSize::new(even(w), even(h))
}

/// The conversion thread's half of the output size (module doc, Output size).
#[derive(Debug, Default)]
pub(crate) struct SizeFollow {
    /// A larger target and since when it holds.
    pending: Option<(FrameSize, Timestamp)>,
}

impl SizeFollow {
    /// The size the output should grow to: `target` once it is larger than `current` on both
    /// axes and was the target of every arrival for [`GROW_HOLD`] up to `at`. Any other target
    /// ends the wait; a new larger one starts it again.
    pub(crate) fn grow(
        &mut self,
        target: FrameSize,
        current: FrameSize,
        at: Timestamp,
    ) -> Option<FrameSize> {
        let larger =
            target != current && target.width >= current.width && target.height >= current.height;
        if !larger {
            self.pending = None;
            return None;
        }
        match self.pending {
            Some((size, since)) if size == target => {
                (at.since(since) >= GROW_HOLD).then_some(target)
            }
            _ => {
                self.pending = Some((target, at));
                None
            }
        }
    }
}

/// The session's output size between the conversion and the encoder threads (module doc,
/// Output size): each value is a size packed into a `u64`, 0 for none.
#[derive(Debug, Default)]
pub(crate) struct OutputSize {
    /// The size the conversion writes and the encoder encodes.
    current: AtomicU64,
    /// A larger size the conversion thread asks for.
    proposed: AtomicU64,
    /// NVENC's largest AV1 frame, once an encoder opened.
    max: AtomicU64,
}

impl OutputSize {
    #[cfg(test)]
    pub(crate) fn current(&self) -> Option<FrameSize> {
        unpack(self.current.load(Ordering::Acquire))
    }

    /// The size of the first frame, unless one is set already (by an earlier frame, or before a
    /// device rebuild); returns the size that holds.
    pub(crate) fn start(&self, first: FrameSize) -> FrameSize {
        let set =
            self.current.compare_exchange(0, pack(first), Ordering::AcqRel, Ordering::Acquire);
        set.map_or_else(|current| unpack(current).unwrap_or(first), |_| first)
    }

    /// The conversion thread asks for `size` (`Some`) or takes its question back (`None`).
    pub(crate) fn propose(&self, size: Option<FrameSize>) {
        self.proposed.store(size.map_or(0, pack), Ordering::Release);
    }

    pub(crate) fn proposal(&self) -> Option<FrameSize> {
        unpack(self.proposed.load(Ordering::Acquire))
    }

    /// The encoder thread takes the proposal: it becomes the current size.
    pub(crate) fn accept(&self) -> Option<FrameSize> {
        let proposed = self.proposed.swap(0, Ordering::AcqRel);
        let size = unpack(proposed)?;
        self.current.store(proposed, Ordering::Release);
        Some(size)
    }

    pub(crate) fn max(&self) -> Option<FrameSize> {
        unpack(self.max.load(Ordering::Acquire))
    }

    pub(crate) fn set_max(&self, max: FrameSize) {
        self.max.store(pack(max), Ordering::Release);
    }
}

fn pack(size: FrameSize) -> u64 {
    (u64::from(size.width) << 32) | u64::from(size.height)
}

fn unpack(value: u64) -> Option<FrameSize> {
    let [w0, w1, w2, w3, h0, h1, h2, h3] = value.to_be_bytes();
    let size =
        FrameSize::new(u32::from_be_bytes([w0, w1, w2, w3]), u32::from_be_bytes([h0, h1, h2, h3]));
    (value != 0).then_some(size)
}

/// What the conversion thread hands to the encoder thread.
pub(crate) enum EncodeItem<T> {
    /// A newly converted frame for the slot at `pts`.
    Fresh { target: T, pts: Timestamp },
    /// The slot at `pts` shows the last frame again.
    Repeat { pts: Timestamp },
}

pub(crate) type EncodeHandOff<T> = HandOff<EncodeItem<T>, ENCODE_DEPTH>;

/// The GPU side of a fresh slot.
pub(crate) trait Convert {
    type Source;
    type Target;

    /// A free output target, `None` when every one is taken.
    fn acquire(&mut self) -> Option<Self::Target>;

    /// Converts `source` into `target`; `false` when the GPU refused (logged by the
    /// implementation).
    fn convert(&mut self, source: &Self::Source, target: &Self::Target) -> bool;
}

/// The pacer and the decisions it feeds (module doc).
pub(crate) struct Pacing<C: Convert> {
    pacer: FramePacer<u64>,
    stage: Stage<C>,
    published: PacerStats,
}

struct Stage<C: Convert> {
    convert: C,
    parked: [Option<(u64, C::Source)>; PARKED],
    next_seq: u64,
    dropped: u64,
}

impl<C: Convert> Pacing<C> {
    /// `None` when the rate has a zero part.
    pub(crate) fn new(rate: FrameRate, convert: C) -> Option<Self> {
        let stage = Stage { convert, parked: [const { None }; PARKED], next_seq: 0, dropped: 0 };
        Some(Self { pacer: FramePacer::new(rate)?, stage, published: PacerStats::default() })
    }

    pub(crate) fn convert_mut(&mut self) -> &mut C {
        &mut self.stage.convert
    }

    /// A capture arrival stamped `at`.
    pub(crate) fn arrive(
        &mut self,
        at: Timestamp,
        source: C::Source,
        out: &EncodeHandOff<C::Target>,
    ) {
        let seq = self.stage.park(source);
        #[cfg(test)]
        trace::record(|now| trace::Event::Arrived { seq, stamp: at, at: now });
        let stage = &mut self.stage;
        self.pacer.push(at, seq, &mut |paced| stage.decide(paced, out));
    }

    /// When [`Self::tick`] closes the next slot, unless an arrival closes it before
    /// (`FramePacer::next_close`).
    pub(crate) fn next_close(&self) -> Option<Timestamp> {
        self.pacer.next_close()
    }

    /// Closes the slots whose time ran out by `now` (a stall's duplicates).
    pub(crate) fn tick(&mut self, now: Timestamp, out: &EncodeHandOff<C::Target>) {
        let stage = &mut self.stage;
        #[cfg(test)]
        let before = self.pacer.stats();
        self.pacer.advance(now, &mut |paced| stage.decide(paced, out));
        #[cfg(test)]
        if self.pacer.stats() != before {
            trace::record(|_| trace::Event::Ticked { at: now });
        }
    }

    /// Closes the pending slot: the end of the session.
    pub(crate) fn finish(&mut self, out: &EncodeHandOff<C::Target>) {
        let stage = &mut self.stage;
        self.pacer.finish(&mut |paced| stage.decide(paced, out));
        for slot in &mut stage.parked {
            *slot = None;
        }
    }

    /// Adds what changed since the last call to `counters`.
    pub(crate) fn publish(&mut self, counters: &StageCounters) {
        let now = self.pacer.stats();
        let before = self.published;
        StageCounters::add(&counters.duplicated, now.duplicated - before.duplicated);
        let paced_out = (now.dropped + now.late) - (before.dropped + before.late);
        StageCounters::add(&counters.paced_out, paced_out);
        StageCounters::add(&counters.dropped, std::mem::take(&mut self.stage.dropped));
        self.published = now;
    }
}

impl<C: Convert> Stage<C> {
    /// Parks `source` under a new sequence number; a full set drops its oldest lease.
    fn park(&mut self, source: C::Source) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        let free = self.parked.iter().position(Option::is_none);
        let oldest = || {
            let seqs = self.parked.iter().enumerate();
            seqs.filter_map(|(i, p)| p.as_ref().map(|(s, _)| (i, *s))).min_by_key(|(_, s)| *s)
        };
        let Some(at) = free.or_else(|| oldest().map(|(i, _)| i)) else { return seq };
        if let Some(slot) = self.parked.get_mut(at)
            && slot.replace((seq, source)).is_some()
        {
            self.dropped += 1;
        }
        seq
    }

    fn take(&mut self, seq: u64) -> Option<C::Source> {
        let slot = self.parked.iter_mut().find(|p| p.as_ref().is_some_and(|(s, _)| *s == seq))?;
        slot.take().map(|(_, source)| source)
    }

    fn decide(&mut self, paced: Paced<u64>, out: &EncodeHandOff<C::Target>) {
        #[cfg(test)]
        trace::record(|_| match paced {
            Paced::Frame { slot, at, frame, repeat } => {
                trace::Event::Shown { slot, pts: at, seq: frame, repeat }
            }
            Paced::Dropped(seq) => trace::Event::Dropped { seq },
        });
        match paced {
            Paced::Dropped(seq) => drop(self.take(seq)),
            Paced::Frame { at, repeat: true, .. } => self.send(EncodeItem::Repeat { pts: at }, out),
            Paced::Frame { at, frame, repeat: false, .. } => {
                let item = match self.take(frame) {
                    Some(source) => self.fresh(&source, at, out),
                    None => self.lost(at),
                };
                self.send(item, out);
            }
        }
    }

    /// The item for a fresh slot showing `source` (module doc, Fresh slot).
    fn fresh(
        &mut self,
        source: &C::Source,
        pts: Timestamp,
        out: &EncodeHandOff<C::Target>,
    ) -> EncodeItem<C::Target> {
        let target = self.convert.acquire().or_else(|| {
            let oldest = out.pop()?;
            self.dropped += 1;
            drop(oldest);
            self.convert.acquire()
        });
        match target {
            Some(target) if self.convert.convert(source, &target) => {
                EncodeItem::Fresh { target, pts }
            }
            _ => self.lost(pts),
        }
    }

    fn lost(&mut self, pts: Timestamp) -> EncodeItem<C::Target> {
        self.dropped += 1;
        EncodeItem::Repeat { pts }
    }

    fn send(&mut self, item: EncodeItem<C::Target>, out: &EncodeHandOff<C::Target>) {
        if let Some(evicted) = out.push(item) {
            self.dropped += 1;
            drop(evicted);
        }
    }
}

#[cfg(test)]
#[path = "pacing_tests.rs"]
mod tests;
