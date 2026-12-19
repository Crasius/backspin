//! The quiet-line gate's facts (`docs/architecture.md`, Cloud, The gates, Quiet line): the
//! route to the target and the samples of its interface.
//!
//! The route is asked for the target's address, and finding that address is the uploader's
//! first step past this PC: a name goes to the system's resolver. So it happens only once
//! every gate that needs no network is open (`crate::upload::gates`), and on a thread of its own,
//! because the resolver may take seconds and the control thread must answer a pause within
//! one. The answer comes back as mail; until then the line is being measured. A name that
//! does not resolve is asked again after [`RESOLVE_AGAIN`].
//!
//! Reading the counters afterwards sends nothing (`bsp_cloud::LineCounters`).

use std::net::IpAddr;
use std::sync::Arc;

use bsp_cloud::LineCounters;
use bsp_cloud::gate::{Line, QuietLine};
use bsp_cloud::target::s3::S3Target;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::Bitrate;

use crate::mailbox::{Mail, Post};

/// A name that did not resolve is asked again after this (our own).
pub(crate) const RESOLVE_AGAIN: TimeSpan = TimeSpan::from_secs(30);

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
pub(crate) struct LineWatch {
    rule: QuietLine,
    route: Route,
    /// Counts the requests, so an answer for a target that was replaced meanwhile is dropped.
    round: u64,
    /// The uploader's sent bytes at the last sample.
    own_seen: u64,
    /// The interface the last sample was read on.
    interface: Option<u64>,
}

impl LineWatch {
    pub(crate) fn new(threshold: Bitrate) -> Self {
        Self {
            rule: QuietLine::new(threshold),
            route: Route::Unknown,
            round: 0,
            own_seen: 0,
            interface: None,
        }
    }

    /// The interface that routes to the target, as the last sample found it; `None` before
    /// the first one. A measurement of another interface is of another line
    /// (`crate::upload::measure`).
    pub(crate) const fn interface(&self) -> Option<u64> {
        self.interface
    }

    /// This PC's other traffic over the last interval (`bsp_cloud::gate::QuietLine::other`).
    pub(crate) fn other(&self) -> Option<Bitrate> {
        self.rule.other()
    }

    pub(crate) fn set_threshold(&mut self, threshold: Bitrate) {
        self.rule.set_threshold(threshold);
    }

    /// The target changed: its route is asked anew.
    pub(crate) fn forget_route(&mut self) {
        self.route = Route::Unknown;
        self.interface = None;
        self.round += 1;
    }

    /// Takes the next sample and says what the rule says. `own_sent` is the count of all bytes
    /// the uploader handed to the target so far.
    pub(crate) fn observe(
        &mut self,
        target: &Arc<S3Target>,
        post: &Post,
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
            self.resolve(target, post, now);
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

    fn resolve(&mut self, target: &Arc<S3Target>, post: &Post, now: Timestamp) {
        self.round += 1;
        let (round, target, post) = (self.round, Arc::clone(target), post.clone());
        let asking = std::thread::Builder::new().name("bsp-resolve".to_owned()).spawn(move || {
            let address = target.address().ok();
            post.send(Mail::Resolved { round, address });
        });
        self.route = Route::Asking;
        if let Err(error) = asking {
            tracing::warn!("The target's address was not asked: {error}");
            self.route = Route::Failed { at: now };
        }
    }

    /// The resolver's answer to request `round`.
    pub(crate) fn resolved(&mut self, round: u64, address: Option<IpAddr>, now: Timestamp) {
        if round != self.round || !matches!(self.route, Route::Asking) {
            return;
        }
        self.route = if let Some(address) = address {
            Route::Known(LineCounters::to(address))
        } else {
            tracing::info!("The target's name did not resolve; asking again later.");
            Route::Failed { at: now }
        };
    }
}
