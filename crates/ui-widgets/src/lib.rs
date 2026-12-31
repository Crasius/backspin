//! The atoms of the app UI on the `ui-theme` theme: buttons, dropdowns, text and search fields,
//! switches, segmented choices, steppers, key caps, chips and tags, sliders and meters, the context
//! menu, the splitter, the filmstrip and its preview, the event markers, text that elides, times,
//! the page head, cards and settings rows, rows, scroll areas, states, the status line, skeletons
//! and toasts, and what stands on the full-screen player's picture. No services, no I/O: data in,
//! response out; the caller owns every value a widget changes and persists it.
//!
//! [`install`] adds what works across widgets (the keyboard-only focus rings) and goes into the
//! app's context setup next to `ui_theme::theme::install`; tests pass it to the kittest builder.
#![forbid(unsafe_code)]

pub mod controls;
pub mod elide;
pub mod feedback;
pub mod focus;
pub mod glyph;
pub mod keeps;
pub mod layout;
pub mod mark;
pub mod markers;
pub mod picture;
pub mod time_text;

bsp_i18n::catalog!("en", "de", "es");

#[cfg(test)]
mod gallery;
#[cfg(test)]
mod gallery_export;

use egui::{Context, Rect, Ui, UiBuilder};

/// Adds the focus rings to `ctx`.
pub fn install(ctx: &Context) {
    focus::install(ctx);
}

/// Runs `add` in a child of `ui` that fills `rect`: a part of a row the caller laid out. `ui`'s
/// own cursor stays where it is.
pub fn within<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    add(&mut ui.new_child(UiBuilder::new().max_rect(rect)))
}
