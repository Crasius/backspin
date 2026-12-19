//! Live changes: what a running pipeline takes from new settings of its game without a restart
//! (`crate::config`, Changes). The ring keeps its packets and a running recording goes on in its
//! file.
//!
//! - **Rate control.** A command to the encoder thread (`frame::encode`, A new rate control),
//!   sent without waiting; the thread takes it between two frames (PL-01: it never waits for the
//!   control thread). While a device rebuild runs there is no encoder thread, and the rebuild
//!   starts the next one from the settings in force. NVENC refuses a bitrate above what the
//!   AV1 level of the running stream allows; the encoder thread says so, and the control
//!   thread's next wake restarts the pipeline ([`rate_refused`]). A lower bitrate, one within
//!   the level and constant quality stay in the stream.
//! - **Sharper regions**. A command to the encoder thread like the rate control's; the
//!   thread writes the encoder's QP delta map between two frames (`frame::encode`, Sharper
//!   regions). Nothing in the stream but the quantizers of the next frames changes, so no
//!   encoder refuses it.
//! - **Ring.** The span changes at once: a shorter one evicts the oldest GOPs, a longer one fills.
//!   The byte budget follows the bitrate and the span (`crate::config`, Ring budget). A larger
//!   one is taken at once, in SSD mode after the ring file was made longer
//!   (`crate::ring::spill`, The file). A smaller one is taken at once when only the span changed.
//!   After a lower bitrate the ring still holds the packets of the higher one, which need the
//!   budget they were written under to stay for the whole span: the ring keeps that budget and
//!   takes the smaller one a buffer length later, when the span has let them go
//!   ([`follow_budget`], on every wake of the control thread). Memory mode keeps the block
//!   size the session started with (`bsp_ring`, New limits while it runs).
//! - **The hold** ([`apply_holding`]; `crate::config`, The hold). A run whose game's
//!   match report runs keeps a whole match in its ring while that ring is in SSD mode, so the
//!   ring step of every change goes by the run's plan: the plan that holds a match when there
//!   is one, else the user's. A new bitrate re-budgets the held span and never shrinks the ring
//!   to the user's length; a hold that comes (the report was switched on) grows the ring, after
//!   its file; one that goes takes the user's plan at once. A file that cannot grow for a
//!   match keeps the user's plan and is logged: that is no reason to restart, the buffer runs
//!   as the user set it. A ring in memory never holds a match.
//! - **Cursor.** WGC's switch on the running capture session (`bsp_capture::session`, Cursor and
//!   border), also on a parked buffer's kept session (`super::capture`). While a capture rebuild
//!   did not start, the next start takes it from the settings.
//! - **A step that fails** (a full command channel, a ring file that cannot grow, a refused
//!   switch) returns its reason; the control thread then restarts the pipeline on the new
//!   settings, which is what every change did before it was live.
//! - **Sidecars.** A clip that starts before the last rate change names its measured bitrate, not
//!   the settings' ([`Live::rate_changed`]; `control::clips`).

use bsp_model::settings::{RateControl, SharpRegions};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::ByteSize;

use super::Live;
use crate::config::{LiveChange, RingPlan};
use crate::frame::encode::EncoderCommand;

/// A smaller byte budget the ring takes at `due` (module doc, Ring).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shrink {
    due: Timestamp,
    budget: ByteSize,
    span: TimeSpan,
}

/// Carries out `change` on the running pipeline; `Err` names the step that failed, after
/// which the caller restarts the pipeline (module doc).
pub(crate) fn apply(live: &mut Live, change: &LiveChange, now: Timestamp) -> Result<(), String> {
    if let Some((budget, span)) = change.ring {
        set_ring(live, budget, span, change.rate.is_some(), now)?;
    }
    if let Some(rate) = change.rate {
        set_rate(live, rate, now)?;
    }
    if let Some(on) = change.cursor {
        set_cursor(live, on)?;
    }
    if let Some(regions) = change.regions {
        set_regions(live, regions)?;
    }
    Ok(())
}

/// Carries out `change` with the ring on the run's plan (module doc, The hold): `owner` is the
/// plan of the settings in force, `held` the one that holds a match while the run's report asks
/// for it. The ring changes when `change` has a ring step or the hold came or went.
pub(crate) fn apply_holding(
    live: &mut Live,
    change: &LiveChange,
    (owner, held): (RingPlan, Option<RingPlan>),
    now: Timestamp,
) -> Result<(), String> {
    let rate_changed = change.rate.is_some();
    let held = held.filter(|held| live.spill.is_some() && held.span > owner.span);
    let mut on_owner = change.ring.is_some() || live.held.is_some();
    if let Some(held) = held {
        let changed = change.ring.is_some() || live.held != Some(held.span);
        let grown = changed.then(|| set_ring(live, held.budget, held.span, rate_changed, now));
        on_owner = match grown {
            None => false,
            Some(Ok(())) => {
                live.held = Some(held.span);
                false
            }
            Some(Err(why)) => {
                tracing::warn!("the replay buffer does not hold a whole match: {why}");
                on_owner
            }
        };
    }
    if on_owner {
        set_ring(live, owner.budget, owner.span, rate_changed, now)?;
        live.held = None;
    }
    apply(live, &LiveChange { ring: None, ..*change }, now)
}

/// Whether NVENC refused a rate control since the last call (module doc, Rate control).
pub(crate) fn rate_refused(live: &Live) -> bool {
    live.encoder_health.take_rate_refused()
}

/// Gives the ring a smaller budget that waited for its time (module doc, Ring).
pub(crate) fn follow_budget(live: &mut Live, now: Timestamp) {
    let Some(shrink) = live.shrink.filter(|shrink| now >= shrink.due) else { return };
    live.shrink = None;
    take_limits(live, shrink.budget, shrink.span);
}

fn set_ring(
    live: &mut Live,
    budget: ByteSize,
    span: TimeSpan,
    rate_changed: bool,
    now: Timestamp,
) -> Result<(), String> {
    let held = live.ring.budget();
    // Packets of a higher bitrate are still in the ring, or a budget already waits for them.
    let later = (rate_changed || live.shrink.is_some()) && budget < held;
    live.shrink = later.then_some(Shrink { due: now + span, budget, span });
    let budget = if later { held } else { budget };
    if let Some(spill) = &live.spill {
        spill.reserve(budget).map_err(|e| format!("the replay buffer's file did not grow: {e}"))?;
    }
    take_limits(live, budget, span);
    Ok(())
}

fn take_limits(live: &Live, budget: ByteSize, span: TimeSpan) {
    let freed = live.ring.set_limits(budget, span);
    tracing::info!("the replay buffer holds {span} within {budget} now ({freed} freed)");
}

fn set_rate(live: &mut Live, rate: RateControl, now: Timestamp) -> Result<(), String> {
    if let Some((_, commands)) = &live.encode {
        commands
            .try_send(EncoderCommand::Rate(rate))
            .map_err(|_| "the encoder thread did not take the new rate control".to_owned())?;
    }
    live.rate_changed = Some(now);
    Ok(())
}

fn set_regions(live: &Live, regions: SharpRegions) -> Result<(), String> {
    let Some((_, commands)) = &live.encode else { return Ok(()) };
    commands
        .try_send(EncoderCommand::Regions(regions))
        .map_err(|_| "the encoder thread did not take the new sharper regions".to_owned())
}

fn set_cursor(live: &mut Live, on: bool) -> Result<(), String> {
    let Some(capture) = live.capture.as_mut() else { return Ok(()) };
    capture.set_cursor(on).map_err(|e| format!("the capture's cursor switch: {e}"))
}

#[cfg(test)]
#[path = "changes_tests.rs"]
mod tests;
