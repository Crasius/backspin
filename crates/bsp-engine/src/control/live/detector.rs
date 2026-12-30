//! The run's detector on the control thread (`crate::detect`): made with the video stages, and made
//! anew when the package of its game brought other rules while they run ([`follow`]). The replay
//! buffer, the capture and a recording go on: only what reads the screen is another one, once the
//! old one rests (`crate::detect::renew`). A parked buffer and a lost device need nothing of it, for
//! the stages that begin next take the rules of then.
//!
//! New rules whose region pass does not open leave the old ones at work, with a line in the log;
//! whose profile does not load, never come here (`bsp_games`, `crate::reads_its_screen`).

use std::sync::Arc;

use bsp_gpu::GpuDevice;
use bsp_i18n::t;
use bsp_integration::Game;

use super::{Live, LiveStart};
use crate::detect::renew::{Detecting, Renewer, renewed};
use crate::detect::{self, DetectorWatch, GpuRegions, LiveDetector, Wiring};

/// What the control thread holds of the detector at work.
#[derive(Default)]
pub(super) struct Reading {
    /// The game whose rules the last detector made has, in the version its package said then.
    by: Option<&'static Game>,
    renewer: Option<Renewer<GpuRegions>>,
}

/// The detector the video stages of `start` begin with, its flag set from the settings and its watch
/// kept; none for a game without one.
pub(super) fn begin(
    live: &mut Live,
    device: &Arc<GpuDevice>,
    start: LiveStart<'_>,
) -> Detecting<GpuRegions> {
    let hud = start.hud.map(|hud| hud.game);
    let runs = start.game.is_some_and(|game| detect::runs_for(game, hud, start.settings));
    live.set_detector(runs);
    let made = made(live, device, start);
    live.detector_watch = match &made {
        Ok(Some(detector)) => Some(DetectorWatch::running(Arc::clone(detector.report()))),
        Ok(None) => None,
        Err(error) => Some(DetectorWatch::failed(t!("detector.region_pass", error))),
    };
    let first = made.ok().flatten();
    let by = hud.filter(|_| first.is_some());
    let (renewer, detecting) = renewed(first);
    live.reading = Reading { by, renewer: Some(renewer) };
    detecting
}

/// Follows the rules the game of `start` has now (module doc).
pub(crate) fn follow(live: &mut Live, start: LiveStart<'_>) {
    let Some(now) = start.hud.map(|hud| hud.game).filter(|game| game.hud.is_some()) else { return };
    if live.reading.by.is_some_and(|by| std::ptr::eq(by, now)) || live.video.is_none() {
        return;
    }
    let Some(device) = live.capture.as_ref().map(|own| Arc::clone(own.device())) else { return };
    let Ok(Some(detector)) = made(live, &device, start) else {
        // The setup's own line says why.
        tracing::warn!("{} goes on with the rules before", now.name);
        return;
    };
    let report = Arc::clone(detector.report());
    match live.detector_watch.as_mut() {
        Some(watch) => watch.renewed(report),
        None => live.detector_watch = Some(DetectorWatch::running(report)),
    }
    if let Some(renewer) = &live.reading.renewer {
        renewer.send(detector);
    }
    live.reading.by = Some(now);
}

/// On every wake: the detectors whose place was taken go.
pub(super) fn tidy(live: &Live) {
    if let Some(renewer) = &live.reading.renewer {
        renewer.tidy();
    }
}

/// A detector with the rules of `start`; `Err` says why its region pass did not open.
fn made(
    live: &Live,
    device: &Arc<GpuDevice>,
    start: LiveStart<'_>,
) -> Result<Option<LiveDetector<GpuRegions>>, String> {
    let Some(game) = start.game else { return Ok(None) };
    let wiring = Wiring {
        game: start.sighting.game.clone(),
        switch: Arc::clone(&live.detector),
        events: start.events.clone(),
        clock: start.clock.clone(),
        counters: Arc::clone(start.counters),
    };
    let mut not_opened = None;
    let open = |profile: &_| {
        GpuRegions::open(device, profile).inspect_err(|error| not_opened = Some(error.to_string()))
    };
    let detector = detect::setup(game, start.hud, open, wiring);
    not_opened.map_or(Ok(detector), Err)
}
