//! The HDR tone map's one-way latch: whether a run's HDR capture has shown HDR content,
//! and so where `bsp-gpu`'s tone map takes its source peak from (`bsp_gpu::ToneState`).
//!
//! - **Why.** BT.2390's source peak is the content's peak. SDR content on an HDR desktop (an SDR
//!   game, the desktop, a game before its HDR output starts) reaches the SDR white at most, so the
//!   SDR state maps it as Windows' own BGRA8 capture would (white at luma 235), where the display's
//!   peak as the source peak would put its white at 212. HDR content gets BT.2390's roll-off.
//!   Following the peak frame by frame would pump a HUD of fixed brightness each time a highlight
//!   comes and goes, so the switch is one way.
//! - **Signal.** The black-capture check's thumbnails (`frame::content`, at most twice a second)
//!   carry each block's brightest channel in hundredths of the SDR white in their alpha byte
//!   (`bsp_gpu::ALPHA_PER_WHITE`). A block is over when that exceeds [`OVER_WHITE`] (1.10 times the
//!   white), and a thumbnail with at least [`OVER_BLOCKS`] blocks over latches. Both thresholds are
//!   our own: 1.10 leaves room for SDR content that the compositor and FP16 put a little above
//!   the white \[untested\]; 8 of 14,400 blocks at 1440p keep a single bright speck from latching.
//!   A BGRA8 capture's alpha is 0, so it never latches.
//! - **Ease.** From the frame time of the thumbnail that latched, the state moves to HDR over
//!   [`EASE`] by `smoothstep`, the source peak's PQ code from the white's to the display peak's
//!   (`bsp_gpu::ToneState::between`). The conversion thread hands the same state to all three
//!   passes (conversion, region pass, thumbnails) at each arrival, so their constant buffers
//!   change only during the ease.
//! - **Scope.** One latch per run (`control::live`): it outlives the capture's rebuilds, the
//!   colour-follow rebuild, a device rebuild, parks and resumes, and a change of the display's
//!   levels, whose new white and peak the passes take from the next texture's format. It never
//!   switches back; a new run starts in the SDR state.
//! - **Log.** The latch logs itself once, and the run's end logs the brightest block an HDR
//!   capture showed, so a live run shows how far SDR content reaches in an FP16 capture.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, Ordering};

use bsp_gpu::{ALPHA_PER_WHITE, ToneState};
use bsp_model::detect::{FrameView, PixelLayout};
use bsp_model::time::{TimeSpan, Timestamp};

/// The alpha byte above which a block is over the white (module doc, Signal): our own, 1.10
/// times the white.
pub(crate) const OVER_WHITE: u8 = ALPHA_PER_WHITE + ALPHA_PER_WHITE / 10;

/// The blocks over the white of one thumbnail that latch (module doc, Signal): our own.
pub(crate) const OVER_BLOCKS: u32 = 8;

/// The ease from the SDR to the HDR state (module doc, Ease): our own.
pub(crate) const EASE: TimeSpan = TimeSpan::from_millis(500);

/// What one thumbnail tells the latch (module doc, Signal).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Highlights {
    /// Blocks over [`OVER_WHITE`].
    over: u32,
    /// The brightest block's alpha byte.
    brightest: u8,
}

impl Highlights {
    /// The highlights of a BGRA8 thumbnail; none for another layout or an empty view.
    pub(crate) fn of(view: FrameView<'_>) -> Self {
        let mut highlights = Self::default();
        if view.layout != PixelLayout::Bgra8 {
            return highlights;
        }
        let Ok(rows) = usize::try_from(view.height) else { return highlights };
        let row = usize::try_from(view.width).map_or(0, |width| width.saturating_mul(4));
        for line in view.data.chunks(view.stride.max(1)).take(rows) {
            for &[_, _, _, alpha] in line.get(..row).unwrap_or_default().as_chunks::<4>().0 {
                highlights.over += u32::from(alpha > OVER_WHITE);
                highlights.brightest = highlights.brightest.max(alpha);
            }
        }
        highlights
    }
}

/// A run's latch (module doc), written by its conversion threads and kept by the run.
#[derive(Debug)]
pub(crate) struct ToneLatch {
    /// The frame time of the thumbnail that latched in 100 ns, or [`ToneLatch::OPEN`].
    latched_at: AtomicI64,
    /// The brightest block of the run's HDR thumbnails (module doc, Log).
    brightest: AtomicU8,
    /// A thumbnail of an HDR capture was read in this run.
    hdr: AtomicBool,
}

impl Default for ToneLatch {
    fn default() -> Self {
        Self {
            latched_at: AtomicI64::new(Self::OPEN),
            brightest: AtomicU8::new(0),
            hdr: AtomicBool::new(false),
        }
    }
}

impl ToneLatch {
    const OPEN: i64 = i64::MIN;

    /// Takes the thumbnail of the frame stamped `at`, of an HDR capture when `hdr`: latches when
    /// enough of its blocks are over the white (module doc, Signal). A latch stays.
    pub(crate) fn observe(&self, at: Timestamp, hdr: bool, highlights: Highlights) {
        if !hdr {
            return;
        }
        self.hdr.store(true, Ordering::Relaxed);
        self.brightest.fetch_max(highlights.brightest, Ordering::Relaxed);
        if highlights.over < OVER_BLOCKS || self.latched_at.load(Ordering::Relaxed) != Self::OPEN {
            return;
        }
        self.latched_at.store(at.as_hns(), Ordering::Relaxed);
        tracing::info!(
            "HDR content: {} blocks of a thumbnail over 1.10 times the SDR white; the tone map \
             eases to the display's peak for the rest of the run",
            highlights.over
        );
    }

    /// The tone map's state for the frame stamped `now` (module doc, Ease).
    pub(crate) fn state(&self, now: Timestamp) -> ToneState {
        let latched = self.latched_at.load(Ordering::Relaxed);
        if latched == Self::OPEN {
            return ToneState::SDR;
        }
        #[expect(clippy::cast_precision_loss, reason = "a share of 500 ms in 100 ns units")]
        let share = now.since(Timestamp::from_hns(latched)).as_hns() as f64 / EASE.as_hns() as f64;
        let x = share.clamp(0.0, 1.0);
        #[expect(clippy::cast_possible_truncation, reason = "a share within 0 to 1")]
        let eased = (x * x * (3.0 - 2.0 * x)) as f32;
        ToneState::between(eased)
    }

    /// Logs what the run's HDR capture showed (module doc, Log); nothing for a run without one.
    pub(crate) fn log_run(&self) {
        if !self.hdr.load(Ordering::Relaxed) {
            return;
        }
        let brightest = f64::from(self.brightest.load(Ordering::Relaxed));
        let latched = self.latched_at.load(Ordering::Relaxed) != Self::OPEN;
        tracing::info!(
            "HDR capture: the brightest thumbnail block reached {:.2} times the SDR white (at most \
             2.55 shown); latched: {latched}",
            brightest / f64::from(ALPHA_PER_WHITE)
        );
    }
}

#[cfg(test)]
#[path = "tone_tests.rs"]
mod tests;
