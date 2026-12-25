//! The inspector's Mouse sections:
//!
//! - **Place**: Size, the part's place, which leaves the look alone.
//! - **Movement**: Mode, Sensitivity (automatic, or the user's on a logarithmic track; the user's
//!   starts at the clip's automatic one, so switching does not jump), and Padding, the margin the
//!   trail keeps from the pad's edge.
//! - **Trail**: Length, Line, Speed (what the line shows of it), Clicks, Colour and Opacity.
//! - **Backdrop**: Kind, and the plate's Colour, Strength and Corners while it has one.
//!
//! A changed value makes the look the user's own ("Custom" in the section).

use bsp_i18n::t;
#[cfg(test)]
use bsp_i18n::{Text, text};
use bsp_input::look::{Backdrop, Look as MouseLook, Rgb, Sensitivity, SpeedShows, TrailMode};
use bsp_model::clip::overlay::{MousePart, MouseStyle, SIZE_PERCENT};
use egui::Ui;
use ui_theme::theme;
use ui_widgets::controls::{swatches, toggles};

use super::{
    Memo, Tools, VALUE, float, ink, percent, range, row, section, segments, slide, tenths, whole,
};
use crate::rules::{LINE_COLOURS, PLATE_COLOURS};
use crate::{Ctx, Target};

/// Every row's name, for the column test.
#[cfg(test)]
pub(super) const LABELS: &[Text] = &[
    text!("mouse.size"),
    text!("mouse.mode"),
    text!("mouse.sensitivity"),
    text!("mouse.padding"),
    text!("mouse.length"),
    text!("mouse.line"),
    text!("mouse.speed"),
    text!("mouse.clicks"),
    text!("mouse.colour"),
    text!("mouse.opacity"),
    text!("mouse.kind"),
    text!("mouse.strength"),
    text!("mouse.corners"),
];
/// Counts the sensitivity's value shows, for the column test: the bounds and the turn to
/// thousands.
#[cfg(test)]
pub(super) const COUNTS_SHOWN: [u32; 4] =
    [MouseLook::COUNTS_PER_PAD.0, 9_999, 99_999, MouseLook::COUNTS_PER_PAD.1];

/// The tab's value texts.
#[derive(Default)]
pub(super) struct Texts {
    trail: Memo<u32>,
    counts: Memo<u32>,
    inset: Memo<u32>,
    line: Memo<u32>,
    size: Memo<u32>,
    strength: Memo<u32>,
    corners: Memo<u32>,
    opacity: Memo<u32>,
}

/// The counts across the pad as the value field shows them: whole up to 9 999, then in
/// thousands ("12k"), so the field's narrow column holds every value whole.
pub(super) fn counts_text(counts: u32) -> String {
    if counts < 10_000 { counts.to_string() } else { format!("{}k", (counts + 500) / 1000) }
}

/// The sections (module doc); what the user changed goes into the overlay edited.
pub(super) fn sections<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>) {
    let part: MousePart = ctx.target.overlay().mouse;
    let before = part.style.look();
    let mut look = before;
    let percent_before = u32::from(part.size_percent());
    let mut size = float(percent_before);
    let least = MouseLook::COUNTS_PER_PAD.0;
    let auto = ctx.source.map_or(least, |source| source.overview.auto_counts);
    let mut tools = Tools { sliders: &mut *ctx.sliders, texts: &mut ctx.edit.texts };
    section(
        ui,
        t!("mouse.place"),
        true,
        |_| {},
        |ui| {
            row(ui, t!("mouse.size"), |ui| {
                let shown = tools.texts.mouse.size.of(percent_before, percent);
                let sizes = range((u32::from(SIZE_PERCENT.0), u32::from(SIZE_PERCENT.1)));
                slide(ui, tools.sliders, (t!("mouse.size"), shown), &mut size, (sizes, 5.0));
            });
        },
    );
    section(
        ui,
        t!("mouse.movement"),
        false,
        |_| {},
        |ui| motion_rows(ui, &mut tools, &mut look, auto),
    );
    section(
        ui,
        t!("mouse.trail"),
        false,
        |_| {},
        |ui| {
            line_rows(ui, &mut tools, &mut look);
            colour_rows(ui, &mut tools, &mut look);
        },
    );
    section(ui, t!("mouse.backdrop"), false, |_| {}, |ui| plate_rows(ui, &mut tools, &mut look));
    let percent_now = whole(size);
    if look == before && percent_now == percent_before {
        return;
    }
    ctx.target.change(|overlay| {
        if look != before {
            overlay.mouse.style = MouseStyle::Custom(look.normalized());
        }
        if percent_now != percent_before {
            overlay.mouse.set_size_percent(u16::try_from(percent_now).unwrap_or(SIZE_PERCENT.1));
        }
    });
}

/// Mode, Sensitivity and Padding.
fn motion_rows(ui: &mut Ui, tools: &mut Tools<'_>, look: &mut MouseLook, auto: u32) {
    row(ui, t!("mouse.mode"), |ui| {
        let labels = TrailMode::ALL.map(TrailMode::label);
        let mut chosen = TrailMode::ALL.iter().position(|mode| *mode == look.mode).unwrap_or(0);
        if segments(ui, tools.sliders, ("mode", &labels), &mut chosen) {
            look.mode = TrailMode::ALL[chosen.min(labels.len() - 1)];
        }
    });
    row(ui, t!("mouse.sensitivity"), |ui| {
        let mut is_auto = look.sensitivity == Sensitivity::Auto;
        if toggles::switch_compact(ui, &mut is_auto, t!("mouse.sensitivity_name")).changed() {
            look.sensitivity =
                if is_auto { Sensitivity::Auto } else { Sensitivity::CountsPerPad(auto) };
        }
        let Sensitivity::CountsPerPad(counts) = look.sensitivity else {
            let palette = theme::palette(ui.ctx());
            let font = super::value_font();
            super::words(ui, t!("mouse.auto"), (font, palette.text_secondary), VALUE);
            return;
        };
        // A logarithmic track: a hundredth of a decade a step.
        let (least, most) = MouseLook::COUNTS_PER_PAD;
        let mut value = float(counts).log10();
        let shown = tools.texts.mouse.counts.of(counts, counts_text);
        let decades = float(least).log10()..=float(most).log10();
        if slide(ui, tools.sliders, (t!("mouse.counts"), shown), &mut value, (decades, 0.01)) {
            let counts = whole(10.0_f32.powf(value)).clamp(least, most);
            look.sensitivity = Sensitivity::CountsPerPad(counts);
        }
    });
    row(ui, t!("mouse.padding"), |ui| {
        let (least, most) = MouseLook::INSET;
        let mut value = float(u32::from(look.inset));
        let shown = tools.texts.mouse.inset.of(u32::from(look.inset), percent);
        let insets = range((u32::from(least), u32::from(most)));
        if slide(ui, tools.sliders, (t!("mouse.padding"), shown), &mut value, (insets, 1.0)) {
            look.inset = u8::try_from(whole(value)).unwrap_or(most);
        }
    });
}

/// Length, Line, Speed and Clicks.
fn line_rows(ui: &mut Ui, tools: &mut Tools<'_>, look: &mut MouseLook) {
    row(ui, t!("mouse.length"), |ui| {
        let (least, most) = MouseLook::TRAIL_MS;
        let mut value = float(u32::from(look.trail_ms));
        let shown = tools.texts.mouse.trail.of(u32::from(look.trail_ms) / 100, |v| tenths(v, "s"));
        let lengths = range((u32::from(least), u32::from(most)));
        if slide(ui, tools.sliders, (t!("mouse.length_name"), shown), &mut value, (lengths, 100.0))
        {
            look.trail_ms = u16::try_from((whole(value) + 50) / 100 * 100).unwrap_or(most);
        }
    });
    row(ui, t!("mouse.line"), |ui| {
        let (least, most) = MouseLook::WIDTH;
        let mut value = float(u32::from(look.width));
        let shown = tools.texts.mouse.line.of(u32::from(look.width), |v| tenths(v, "px"));
        let widths = range((u32::from(least), u32::from(most)));
        if slide(ui, tools.sliders, (t!("mouse.line_name"), shown), &mut value, (widths, 5.0)) {
            look.width = u8::try_from((whole(value) + 2) / 5 * 5).unwrap_or(most);
        }
    });
    row(ui, t!("mouse.speed"), |ui| {
        let labels = SpeedShows::ALL.map(SpeedShows::label);
        let mut chosen = SpeedShows::ALL.iter().position(|shows| *shows == look.speed).unwrap_or(0);
        if segments(ui, tools.sliders, ("speed", &labels), &mut chosen) {
            look.speed = SpeedShows::ALL[chosen.min(labels.len() - 1)];
        }
    });
    row(ui, t!("mouse.clicks"), |ui| {
        toggles::switch_compact(ui, &mut look.clicks, t!("mouse.clicks_name"));
    });
}

/// Kind, and the plate's Colour, Strength and Corners while it has one.
fn plate_rows(ui: &mut Ui, tools: &mut Tools<'_>, look: &mut MouseLook) {
    row(ui, t!("mouse.kind"), |ui| {
        let labels = Backdrop::ALL.map(Backdrop::label);
        let mut chosen = Backdrop::ALL.iter().position(|kind| *kind == look.backdrop).unwrap_or(0);
        if segments(ui, tools.sliders, ("kind", &labels), &mut chosen) {
            look.backdrop = Backdrop::ALL[chosen.min(labels.len() - 1)];
        }
    });
    if look.backdrop == Backdrop::None {
        return;
    }
    row(ui, t!("mouse.colour"), |ui| {
        let plate = look.plate;
        let colours = PLATE_COLOURS.map(|(colour, name)| (ink(colour), name.get()));
        let chosen =
            PLATE_COLOURS.iter().position(|(colour, _)| colour.with_alpha(plate.3) == plate);
        if let Some(index) = swatches::swatches(ui, &colours, chosen, t!("mouse.plate_colour_name"))
        {
            look.plate = PLATE_COLOURS[index].0.with_alpha(plate.3);
        }
    });
    row(ui, t!("mouse.strength"), |ui| {
        let before = (u32::from(look.plate.3) * 100 + 127) / 255;
        let mut value = float(before);
        let shown = tools.texts.mouse.strength.of(before, percent);
        if slide(
            ui,
            tools.sliders,
            (t!("mouse.strength_name"), shown),
            &mut value,
            (0.0..=100.0, 5.0),
        ) {
            let alpha = (whole(value).min(100) * 255 + 50) / 100;
            look.plate.3 = u8::try_from(alpha).unwrap_or(u8::MAX);
        }
    });
    row(ui, t!("mouse.corners"), |ui| {
        let before = u32::from(look.plate_corners) / 10;
        let mut value = float(before);
        let shown = tools.texts.mouse.corners.of(before, |px| format!("{px}\u{a0}px"));
        let most = float(u32::from(MouseLook::MAX_PLATE_CORNERS) / 10);
        if slide(
            ui,
            tools.sliders,
            (t!("mouse.corners_name"), shown),
            &mut value,
            (0.0..=most, 1.0),
        ) {
            look.plate_corners = u16::try_from(whole(value) * 10).unwrap_or(0);
        }
    });
}

/// Colour and Opacity of the line.
fn colour_rows(ui: &mut Ui, tools: &mut Tools<'_>, look: &mut MouseLook) {
    row(ui, t!("mouse.colour"), |ui| {
        let colours = LINE_COLOURS.map(|(colour, name)| (ink(colour), name.get()));
        let chosen = LINE_COLOURS.iter().position(|(colour, _)| *colour == look.colour);
        if let Some(index) = swatches::swatches(ui, &colours, chosen, t!("mouse.line_colour_name"))
        {
            look.colour = LINE_COLOURS[index].0;
            // The held button's colour stays apart from the line's.
            look.highlight = if look.colour == Rgb::BLUE { Rgb::WHITE } else { Rgb::BLUE };
        }
    });
    row(ui, t!("mouse.opacity"), |ui| {
        let (least, most) = MouseLook::OPACITY;
        let mut value = float(u32::from(look.opacity));
        let shown = tools.texts.mouse.opacity.of(u32::from(look.opacity), percent);
        let opacities = range((u32::from(least), u32::from(most)));
        if slide(ui, tools.sliders, (t!("mouse.opacity"), shown), &mut value, (opacities, 5.0)) {
            look.opacity = u8::try_from(whole(value)).unwrap_or(most);
        }
    });
}
