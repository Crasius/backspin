//! A rest on a tile against a fly-over (US-01): only a pointer that stays on one tile for
//! [`REST_SECONDS`] loads its clip ahead, and only one that stays [`OVERLAY_SECONDS`] opens the
//! hover overlay that plays its cut; a pointer crossing the wall starts nothing. While a rest is
//! still counting, one delayed frame is asked for the moment its next step comes; a pointer that
//! left asks for nothing.
//!
//! A rest is the user's: a pointer the window came to lie under (at a start, or when a window over
//! it went) rests on no tile until the user moves it (`View::has_pointer_come`, which the app reads
//! from the pointer's input). Each rest opens a decoder, and the preview a second one, far more
//! memory than the rest of the app holds.
//!
//! A pointer that leaves a tile whose clip it loaded ahead lets that clip go
//! ([`Action::LetGo`], UM-02): only a click on the tile under the pointer opens a clip, so a
//! clip loaded for a tile the pointer left is never needed, and it held a decoder and its video
//! memory until the next rest.

use std::time::Duration;

use bsp_model::ids::ClipId;
use egui::Context;

use crate::ui::{Action, View};

/// How long the pointer stays on one tile before its clip loads ahead (our own number: a sweep
/// across a row stays on each tile for less).
pub const REST_SECONDS: f64 = 0.15;
/// How long it stays before the overlay opens (0.5 s).
pub const OVERLAY_SECONDS: f64 = 0.5;

/// The tile the pointer is on, since when, and how far its rest came.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rest {
    on: Option<ClipId>,
    since: f64,
    has_rested: bool,
    is_long: bool,
}

impl Rest {
    /// The pointer rested on `clip` long enough for the overlay.
    pub fn is_long_on(&self, clip: ClipId) -> bool {
        self.is_long && self.on == Some(clip)
    }
}

/// Follows the tile under the pointer this frame (or the overlay's tile); asks to load a rested
/// clip ahead, and lets the preview go when the pointer left the tile it played.
pub(in crate::ui) fn update(
    ctx: &Context,
    rest: &mut Rest,
    hovered: Option<ClipId>,
    view: &mut View<'_>,
) {
    let now = ctx.input(|input| input.time);
    if rest.on != hovered {
        if rest.is_long
            && let Some(preview) = view.preview.as_deref_mut()
        {
            preview.release();
        }
        if rest.has_rested
            && let Some(left) = rest.on
        {
            view.actions.push(Action::LetGo(left));
        }
        *rest = Rest { on: hovered, since: now, has_rested: false, is_long: false };
    }
    let Some(clip) = rest.on else {
        return;
    };
    let waited = now - rest.since;
    if !rest.has_rested {
        if waited < REST_SECONDS {
            ctx.request_repaint_after(Duration::from_secs_f64(REST_SECONDS - waited));
            return;
        }
        rest.has_rested = true;
        view.actions.push(Action::Prefetch(clip));
    }
    if rest.is_long {
        return;
    }
    if waited >= OVERLAY_SECONDS {
        rest.is_long = true;
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after(Duration::from_secs_f64(OVERLAY_SECONDS - waited));
    }
}
