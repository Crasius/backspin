//! The black-capture check (PL-09) on the video thread: a few frames a second are reduced on the
//! GPU, and the reductions' run of one colour goes to the health tick, which raises
//! `BlackCapture` (`crate::health`, Black capture). Thresholds are our own.
//!
//! - **Rate.** A frame is checked once [`CHECK_EVERY`] of frame time has passed since the last
//!   checked one: at most twice a second, never per frame (PL-06).
//! - **Reduction.** bsp-gpu's `Thumbnails`: the frame reduced to at most 160 pixels a side, each
//!   texel the mean of a block of the frame, read back through a ring of staging textures
//!   without waiting (the region pass's ring). Results arrive a frame or two later and
//!   are read at the next arrivals. The reduction is a dispatch on the capture texture itself,
//!   so the check runs on the thread that binds compute state, before the detector's pass, and
//!   holds no frame-sized texture of its own.
//! - **Decision** ([`Spread::one_colour`], pure). A thumbnail is one colour when each channel's
//!   lowest and highest block mean lie within [`ONE_COLOUR`] levels. A frame of one colour gives
//!   exactly one value; dithering may move a block mean by a level. A night map (values 2 to 40)
//!   or a dark loading screen with text spreads far wider, and the must-tests hold both.
//! - **Run.** [`UniformRun`] spans the one-colour checks by the frames' own times; a check with
//!   content ends it. [`ContentWatch`] hands the span to the health tick in one atomic, so the
//!   video thread never waits on the control thread. A capture that stops delivering keeps its span
//!   and is the stuck rule's (`crate::health`), so a single black frame before a stop never
//!   counts as black.
//! - **Off.** A thumbnail pass that does not set up or fails switches the check off for the
//!   session: one warning, no issue. An FP16 (HDR) frame is tone-mapped to SDR by the pass, as
//!   the conversion maps it, so the check reads what the clip shows.
//! - **Latch.** Each thumbnail also goes to the run's tone latch (`frame::tone`), whose signal
//!   rides in its alpha bytes; a check that is off leaves the run in the SDR state.
//! - **Cost.** Nothing per frame allocates once the thumbnail exists for the frame size; the
//!   pass's GPU time and its lost results go to the log when the capture stops.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use bsp_gpu::{CaptureTexture, GpuDevice, GpuError, Thumbnails, ToneState};
use bsp_model::detect::{FrameView, PixelLayout};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::CaptureFormat;

use crate::frame::tone::{Highlights, ToneLatch};

/// Frame time between two checks (module doc, Rate): our own, 2 Hz.
pub(crate) const CHECK_EVERY: TimeSpan = TimeSpan::from_millis(500);

/// The most a channel's block means may differ in a thumbnail of one colour (module doc,
/// Decision): our own, two 8-bit levels.
pub(crate) const ONE_COLOUR: u8 = 2;

/// The lowest and highest value of each colour channel (B, G, R) of a thumbnail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spread {
    low: [u8; 3],
    high: [u8; 3],
}

impl Spread {
    /// The spread of a BGRA8 thumbnail; `None` for an empty view or another layout.
    pub(crate) fn of(view: FrameView<'_>) -> Option<Self> {
        if view.layout != PixelLayout::Bgra8 {
            return None;
        }
        let row = usize::try_from(view.width).ok()?.checked_mul(4)?;
        let rows = usize::try_from(view.height).ok()?;
        let mut spread: Option<Self> = None;
        for line in view.data.chunks(view.stride.max(1)).take(rows) {
            for &[b, g, r, _] in line.get(..row)?.as_chunks::<4>().0 {
                let bgr = [b, g, r];
                let next = spread.get_or_insert(Self { low: bgr, high: bgr });
                for ((low, high), value) in next.low.iter_mut().zip(&mut next.high).zip(bgr) {
                    *low = (*low).min(value);
                    *high = (*high).max(value);
                }
            }
        }
        spread
    }

    /// The decision of the module doc: every channel within [`ONE_COLOUR`].
    pub(crate) fn one_colour(self) -> bool {
        self.low.iter().zip(self.high).all(|(low, high)| low.abs_diff(high) <= ONE_COLOUR)
    }
}

/// The run of one-colour checks, by the checked frames' times (module doc, Run).
#[derive(Debug, Default)]
pub(crate) struct UniformRun {
    since: Option<Timestamp>,
}

impl UniformRun {
    /// Takes the check of the frame stamped `at`: the run's span so far (zero at its first
    /// check), or `None` when the frame had content.
    pub(crate) fn observe(&mut self, at: Timestamp, one_colour: bool) -> Option<TimeSpan> {
        if !one_colour {
            self.since = None;
            return None;
        }
        let since = *self.since.get_or_insert(at);
        Some(at.since(since).max(TimeSpan::ZERO))
    }
}

/// The run's span as the health tick reads it, written by the video thread.
#[derive(Debug)]
pub(crate) struct ContentWatch {
    /// The span in 100 ns, or [`ContentWatch::NO_RUN`].
    uniform_for: AtomicI64,
}

impl Default for ContentWatch {
    fn default() -> Self {
        Self { uniform_for: AtomicI64::new(Self::NO_RUN) }
    }
}

impl ContentWatch {
    const NO_RUN: i64 = -1;

    /// How long the checked frames have been one colour; `None` while they show content or
    /// before the first check.
    pub(crate) fn uniform_for(&self) -> Option<TimeSpan> {
        let hns = self.uniform_for.load(Ordering::Relaxed);
        (hns >= 0).then(|| TimeSpan::from_hns(hns))
    }

    fn publish(&self, run: Option<TimeSpan>) {
        let hns = run.map_or(Self::NO_RUN, |span| span.as_hns().max(0));
        self.uniform_for.store(hns, Ordering::Relaxed);
    }
}

/// The check as the video thread runs it (module doc).
pub(crate) struct ContentCheck {
    /// `None` once the check is off (module doc, Off).
    pass: Option<Thumbnails>,
    /// The frame time of the next check.
    next: Option<Timestamp>,
    run: UniformRun,
    watch: Arc<ContentWatch>,
    /// The run's tone latch (module doc, Latch).
    tone: Arc<ToneLatch>,
    checks: u64,
}

impl ContentCheck {
    pub(crate) fn new(device: &GpuDevice, watch: Arc<ContentWatch>, tone: Arc<ToneLatch>) -> Self {
        let pass = Thumbnails::new(device)
            .inspect_err(|error| tracing::warn!("the black-capture check is off: {error}"))
            .ok();
        Self { pass, next: None, run: UniformRun::default(), watch, tone, checks: 0 }
    }

    /// Sets the tone map's state for the next thumbnails (`frame::tone`).
    pub(crate) fn set_tone(&mut self, state: ToneState) {
        if let Some(pass) = self.pass.as_mut() {
            pass.set_tone(state);
        }
    }

    /// Reads the thumbnails that are done, then submits `texture` (the copy of the frame stamped
    /// `at`) when a check is due. Never waits.
    /// `true` when a pass over `texture` was queued.
    pub(crate) fn on_frame(
        &mut self,
        device: &GpuDevice,
        texture: &CaptureTexture,
        at: Timestamp,
    ) -> bool {
        self.step(device, texture, at).unwrap_or_else(|error| {
            tracing::warn!("the black-capture check is off for this session: {error}");
            self.pass = None;
            self.watch.publish(None);
            false
        })
    }

    fn step(
        &mut self,
        device: &GpuDevice,
        texture: &CaptureTexture,
        at: Timestamp,
    ) -> Result<bool, GpuError> {
        let Self { pass, next, run, watch, tone, checks } = self;
        let Some(pass) = pass.as_mut() else { return Ok(false) };
        // A result is a frame or two old; only a colour-follow rebuild changes the format between.
        let hdr = matches!(texture.format(), CaptureFormat::Rgba16Float(_));
        let read = |view: FrameView<'_>| (Spread::of(view), Highlights::of(view));
        while let Some((time, (spread, highlights))) = pass.poll(device, read)? {
            watch.publish(run.observe(time, spread.is_some_and(Spread::one_colour)));
            tone.observe(time, hdr, highlights);
        }
        let is_due = next.is_none_or(|due| at >= due);
        if is_due {
            *next = Some(at + CHECK_EVERY);
            pass.submit(device, texture, at)?;
            *checks += 1;
        }
        Ok(is_due)
    }
}

impl Drop for ContentCheck {
    fn drop(&mut self) {
        if let Some(pass) = self.pass.as_mut() {
            let gpu_us = pass.take_mean_gpu_us();
            tracing::info!(
                "black-capture check: {} checks, {gpu_us:?} us mean GPU time, {} results lost",
                self.checks,
                pass.dropped()
            );
        }
    }
}

#[cfg(test)]
#[path = "content_tests.rs"]
mod tests;
