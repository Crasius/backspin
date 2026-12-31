//! What the host goes by that is not its own ([`World`]): the clock, which a test steps, and in a
//! test the services of add-ons, which stand on this PC then.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use backspin_contract::clip::Time;
use bsp_cloud::limit::Limits;
use bsp_cloud::wait::Stepped as _;
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use bsp_storage::pacing::{Due, Pacing};
use ureq::http::Uri;

use crate::core::Storages;

/// The clock and the services (module doc).
#[derive(Clone)]
pub(crate) struct World {
    clock: Arc<dyn Clock>,
    pacing: Pacing,
    /// The user's limits on the line: every connection of the host keeps them.
    pub(crate) limits: Limits,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) doors: crate::testing::Doors,
}

impl Default for World {
    fn default() -> Self {
        Self {
            clock: Arc::new(QpcClock),
            pacing: Pacing::real(),
            limits: Limits::default(),
            #[cfg(any(test, feature = "test-support"))]
            doors: crate::testing::Doors::default(),
        }
    }
}

impl World {
    /// The one the storages go by.
    pub(crate) fn of(storages: Option<&Storages>) -> Self {
        let mut world = Self::default();
        if let Some(own) = storages {
            world.clock = Arc::clone(&own.clock);
            world.pacing = own.pacing.clone();
            world.limits = Limits::on(&own.clock, &own.pacing.timing());
        }
        world
    }

    /// One whose clock a test steps.
    #[cfg(test)]
    pub(crate) fn stepped(steps: &Arc<bsp_storage::pacing::Steps>) -> Self {
        let pacing = Pacing::Stepped(Arc::clone(steps));
        Self { clock: Arc::<bsp_storage::pacing::Steps>::clone(steps), pacing, ..Self::default() }
    }

    pub(crate) fn now(&self) -> Timestamp {
        self.clock.now()
    }

    /// The time an add-on is told.
    pub(crate) fn wall(&self) -> Time {
        Time(self.clock.wall_now().as_unix_millis())
    }

    /// What comes first: a word on `heard`, or that `left` went by. While a test steps the clock
    /// only words come, and each step is one ([`World::on_step`]).
    pub(crate) fn wait<T>(
        &self,
        heard: &Receiver<T>,
        left: Duration,
    ) -> Result<T, RecvTimeoutError> {
        let left = TimeSpan::from_hns(i64::try_from(left.as_nanos() / 100).unwrap_or(i64::MAX));
        match self.pacing.real_wait(left) {
            Some(real) => heard.recv_timeout(real),
            None => heard.recv().map_err(|_over| RecvTimeoutError::Disconnected),
        }
    }

    /// Says what somebody sleeps for, while a test steps the clock (`bsp_storage::pacing`, A test that
    /// stands for ever).
    pub(crate) fn sleeps_for(&self, all: impl FnOnce() -> Vec<Due>) {
        if let Pacing::Stepped(steps) = &self.pacing {
            steps.due("the host", all());
        }
    }

    /// Runs `wake` after each step of a clock that a test steps, until it says that nobody hears it.
    pub(crate) fn on_step(&self, wake: impl Fn() -> bool + Send + Sync + 'static) {
        if let Pacing::Stepped(steps) = &self.pacing {
            steps.on_step(Box::new(wake));
        }
    }

    /// Where a request to `address` is sent.
    #[cfg_attr(
        not(any(test, feature = "test-support")),
        expect(clippy::unused_self, reason = "a test's world has doors")
    )]
    pub(crate) fn dialled(&self, address: &Uri) -> Uri {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(door) = self.doors.of(address) {
            return door;
        }
        address.clone()
    }
}
