//! The engine's one clock (PL-04, RS-ENG-01), shared by every thread it starts.

use std::sync::Arc;

use bsp_model::time::{Clock, QpcClock, Timestamp, WallTime};

/// A cheap handle on the injected clock: QPC in production, a manual clock in tests. bsp-audio
/// takes its clock by value, so the handle is `Clone`.
#[derive(Clone)]
pub(crate) struct SharedClock(Arc<dyn Clock>);

impl SharedClock {
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self(clock)
    }
}

/// The recorder's clock, QPC. The end-to-end checks run their engines on it: Windows stamps the
/// captured frames and the audio with QPC, so no manual clock can stand beside them.
impl Default for SharedClock {
    fn default() -> Self {
        Self::new(Arc::new(QpcClock))
    }
}

impl Clock for SharedClock {
    fn now(&self) -> Timestamp {
        self.0.now()
    }

    fn wall_now(&self) -> WallTime {
        self.0.wall_now()
    }
}
