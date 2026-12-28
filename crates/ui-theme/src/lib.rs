//! What every piece of the app's egui code stands on, without a window: the theme and the rules
//! that hold across widgets. `ui-widgets` builds the atoms on it; an add-on's view draws with both
//! in a process that has no window of egui's, so this crate depends on `egui`, `resvg`,
//! `bsp-model` and `bsp-i18n` only: no `eframe`, no Windows call, no thread, no file. `ui-base` adds the app's
//! window, its background work and its caches on top.
//!
//! # What lives where
//!
//! - [`theme`]: the semantic colour tokens of the dark and the light palette ([`theme::Palette`]),
//!   spacing, radii, icon sizes and type roles ([`theme::tokens`]), the egui style built from
//!   them ([`theme::activate`]), the embedded fonts (Inter with its tabular figures, egui's
//!   monochrome emoji), the app's own icons ([`theme::icons`]: drawings rasterised once per size
//!   into cached textures, and the action map), and motion ([`theme::motion`]: `Presence`,
//!   reduced motion, eased values, bounded loops).
//! - [`text`]: the galley cache for texts drawn every frame and the font-atlas probe.
//! - [`zoom`] and [`surfaces`]: Ctrl+wheel and Ctrl+Plus/Minus/0 with contextual regions (the
//!   timeline zooms itself), the persisted level.
//! - [`keys`]: `consume_plain`, the typing gate, the [`shortcut!`] labels, [`keys::said`] for
//!   the names on the user's keyboard, and the virtual-key codes of egui's keys.
//! - [`pointer`](mod@pointer): the pointing hand on everything clickable and what closes a popup
//!   from outside.
//! - [`toasts`]: the toasts' model ([`toasts::Toasts`] with [`toasts::WaysOut`]); `ui-widgets`
//!   draws them.
//! - [`caption`]: the caption facts, the one record through which a widget learns of the window
//!   it stands in. Whoever has the window writes it every pass.
//! - `test_support` (feature `test-support`): the per-frame accessibility check (UT-03), the clip
//!   audit (UT-02) and the offscreen shots for the walkthroughs of the crates above.
#![forbid(unsafe_code)]

pub mod caption;
pub mod keys;
pub mod pointer;
pub mod surfaces;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod text;
pub mod theme;
pub mod toasts;
pub mod zoom;

bsp_i18n::catalog!("en", "de", "es");

/// An `f64` the UI computed (input time, a delay, a ratio, a coordinate) as the `f32` egui takes.
/// These values stay far inside `f32`'s range, and the precision lost lies below what a frame
/// shows.
#[expect(clippy::cast_possible_truncation, reason = "UI values far inside f32's range")]
pub fn narrow(value: f64) -> f32 {
    value as f32
}
