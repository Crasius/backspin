//! When the window has drawn nothing for so long that it has time for its device ([`Calm`]): what the
//! driver keeps of a video that is gone is given back then (`bsp_gpu::GpuDevice::tidy`), so a click behind
//! the clip that closed does not wait for it, and the next clip finds it still there.

use bsp_model::time::{TimeSpan, Timestamp};

/// Longer than a look over the wall between two clips: the first clip behind it needs a new decoder, which
/// costs one frame of the window. Our own number.
pub(crate) const LONG: TimeSpan = TimeSpan::from_secs(10);

#[derive(Debug, Default)]
pub(crate) enum Calm {
    /// A frame came since.
    #[default]
    No,
    Until(Timestamp),
    /// It was used, and the next one begins with a frame.
    Over,
}

impl Calm {
    /// The window drew.
    pub(crate) fn drew(&mut self) {
        *self = Self::No;
    }

    /// Nothing is due at `now`: whether that has been so for long enough, which it answers once.
    pub(crate) fn rests(&mut self, now: Timestamp) -> bool {
        if matches!(self, Self::No) {
            *self = Self::Until(now + LONG);
        }
        let is_over = self.ends_at().is_some_and(|at| at <= now);
        if is_over {
            *self = Self::Over;
        }
        is_over
    }

    /// When the window has to look again.
    pub(crate) fn ends_at(&self) -> Option<Timestamp> {
        match self {
            Self::Until(at) => Some(*at),
            Self::No | Self::Over => None,
        }
    }
}
