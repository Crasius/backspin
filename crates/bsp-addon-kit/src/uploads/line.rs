//! The quiet-line gate's facts (`docs/architecture.md`, Cloud, The gates, Quiet line): the
//! route to the place and the samples of its interface.
//!
//! The route is asked for the place's address ([`Address`]), and finding that address is the
//! uploader's first step past this PC: a name goes to the system's resolver. So it happens only
//! once every gate that needs no network is open (`super::gates`), and on a thread of its own,
//! because the resolver may take seconds and the control thread must answer a pause within
//! one. The answer comes back as mail ([`Told`]); until then the line is being measured. A name
//! that does not resolve is asked again after [`RESOLVE_AGAIN`]. An address that is known needs
//! no resolver.
//!
//! Reading the counters afterwards sends nothing (`bsp_cloud::LineCounters`).

use std::net::IpAddr;
use std::sync::Arc;

use bsp_cloud::gate::{Line, QuietLine};
use bsp_cloud::{LineCounters, TargetError};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::Bitrate;

/// Asks the system's resolver for one address of the place; it may take seconds.
pub type Resolve = Arc<dyn Fn() -> Result<IpAddr, TargetError> + Send + Sync>;

/// Takes the resolver's answer to a request, by its number, to the control thread's mailbox, whose
/// thread hands it to [`LineWatch::resolved`].
pub type Told = Arc<dyn Fn(u64, Option<IpAddr>) + Send + Sync>;

/// Where the place is.
#[derive(Clone)]
pub enum Address {
    Known(IpAddr),
    Named(Resolve),
}

impl Address {
    /// The address itself, asked of the resolver for a name: for a thread that may wait.
    pub fn resolve(&self) -> Result<IpAddr, TargetError> {
        match self {
            Self::Known(address) => Ok(*address),
            Self::Named(resolve) => resolve(),
        }
    }
}

/// A name that did not resolve is asked again after this (our own).
const RESOLVE_AGAIN: TimeSpan = TimeSpan::from_secs(30);

enum Route {
    Unknown,
    /// The resolver thread of the current request runs.
    Asking,
    Known(LineCounters),
    Failed {
        at: Timestamp,
    },
}

/// The quiet-line rule with the samples it is fed (module doc).
pub struct LineWatch {
    rule: QuietLine,
    route: Route,
    /// Counts the requests, so an answer for a target that was replaced meanwhile is dropped.
    round: u64,
    /// The uploader's sent bytes at the last sample.
    own_seen: u64,
    /// The interface the last sample was read on.
    interface: Option<u64>,
    told: Told,
}

impl LineWatch {
    pub(super) fn new(threshold: Bitrate, told: Told) -> Self {
        Self {
            rule: QuietLine::new(threshold),
            route: Route::Unknown,
            round: 0,
            own_seen: 0,
            interface: None,
            told,
        }
    }

    /// The interface that routes to the target, as the last sample found it; `None` before
    /// the first one. A measurement of another interface is of another line
    /// (`super::measure`).
    pub const fn interface(&self) -> Option<u64> {
        self.interface
    }

    /// This PC's other traffic over the last interval (`bsp_cloud::gate::QuietLine::other`).
    pub fn other(&self) -> Option<Bitrate> {
        self.rule.other()
    }

    pub fn set_threshold(&mut self, threshold: Bitrate) {
        self.rule.set_threshold(threshold);
    }

    /// The target changed: its route is asked anew.
    pub fn forget_route(&mut self) {
        self.route = Route::Unknown;
        self.interface = None;
        self.round += 1;
    }

    /// Takes the next sample and says what the rule says. `own_sent` is the count of all bytes
    /// the uploader handed to the target so far.
    pub fn observe(
        &mut self,
        address: &Address,
        now: Timestamp,
        own_sent: u64,
        uploading: bool,
    ) -> Line {
        let again = match self.route {
            Route::Unknown => true,
            Route::Failed { at } => now.since(at) >= RESOLVE_AGAIN,
            Route::Asking | Route::Known(_) => false,
        };
        if again {
            self.ask(address, now);
        }
        let Route::Known(counters) = &mut self.route else {
            return Line::Measuring;
        };
        let sample = counters.sample(now).ok();
        if let Some(sample) = &sample {
            self.interface = Some(sample.interface);
        }
        let own = own_sent.saturating_sub(self.own_seen);
        self.own_seen = own_sent;
        self.rule.observe(sample, own, uploading)
    }

    fn ask(&mut self, address: &Address, now: Timestamp) {
        let resolve = match address {
            Address::Known(address) => {
                self.route = Route::Known(LineCounters::to(*address));
                return;
            }
            Address::Named(resolve) => Arc::clone(resolve),
        };
        self.round += 1;
        let (round, told) = (self.round, Arc::clone(&self.told));
        let asking = std::thread::Builder::new().name("bsp-resolve".to_owned()).spawn(move || {
            told(round, resolve().ok());
        });
        self.route = Route::Asking;
        if let Err(error) = asking {
            tracing::warn!("The place's address was not asked: {error}");
            self.route = Route::Failed { at: now };
        }
    }

    /// The resolver's answer to request `round`.
    pub fn resolved(&mut self, round: u64, address: Option<IpAddr>, now: Timestamp) {
        if round != self.round || !matches!(self.route, Route::Asking) {
            return;
        }
        self.route = if let Some(address) = address {
            Route::Known(LineCounters::to(address))
        } else {
            tracing::info!("The place's name did not resolve; asking again later.");
            Route::Failed { at: now }
        };
    }
}
