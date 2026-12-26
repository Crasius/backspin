//! The inspector's Keys sections:
//!
//! - **Layout**: Preset, the shown keys for a kind of game (Minimal, Movement, Shooter, MOBA, MMO,
//!   Racing, Left hand; "Custom" once the user showed or hid a cap themselves). Every cap stands at
//!   its key's home or at the place the user gave it, which a preset keeps; a line under the row
//!   says that some cap has one. Another preset keeps the caps' size and the part's centre. The
//!   keys' own caps are edited in the Keys stage, which its tab opens (`crate::canvas`).
//! - **Place**: Size and Gap; Size is the part's place and leaves the look alone.
//! - **Depth**: what shows how far a key is pressed ("Shown as": Fill, Edge, Bar), and Percent,
//!   which writes the depth on a part-pressed key. A track without live press depth says so
//!   under the rows: its caps show full or empty.
//! - **Caps**: the Idle and Pressed switch in the head chooses which of a cap's two states the
//!   six rows set: Key (colour and strength), Outline (colour and width), Corners and Text. A
//!   colour chosen for a part that does not show yet (strength 0) shows at full strength.
//! - **Glow and font**: Glow (its radius, off at 0, and its colour while it is on), Font and
//!   Bold.
//! - **Backdrop**: Kind (None, Solid, Blurred) with the plate's Colour, Opacity, Padding and
//!   Corners while it has one.
//!
//! A changed value makes the look the user's own ("Custom" in the section).

use bsp_i18n::{Text, t, text};
use bsp_input::look::{CapLook, DepthShows, KeyFont, KeysBackdrop, KeysLook, Rgb, Rgba};
use bsp_model::clip::overlay::{CapPreset, KeysPart, KeysStyle, SIZE_PERCENT};
use egui::{Ui, vec2};
use ui_widgets::controls::{dropdown, swatches, toggles};

use super::{
    Memo, Tools, float, ink, note, percent, pixels, range, row, section, segments, slide, tenths,
    whole,
};
use crate::rules::{self, CAP_INKS, PLATE_COLOURS};
use crate::{Ctx, KeysView, Target};

/// The line under Layout while some cap has a place of the user's own.
const PLACES: Text = text!("keys.places");
/// The glow's value at 0.
pub(super) const OFF: Text = text!("keys.glow_off");
/// The Idle and Pressed switch in the Caps section's head: "Pressed" whole with the segments' room
/// beside it.
pub(super) const STATE_WIDTH: f32 = 148.0;
/// Every row's name, for the column test.
#[cfg(test)]
pub(super) const LABELS: &[Text] = &[
    text!("keys.preset"),
    text!("keys.size"),
    text!("keys.gap"),
    text!("keys.shown_as"),
    text!("keys.percent"),
    text!("keys.key"),
    text!("keys.strength"),
    text!("keys.outline"),
    text!("keys.width"),
    text!("keys.corners"),
    text!("keys.text"),
    text!("keys.glow"),
    text!("keys.glow_colour"),
    text!("keys.font"),
    text!("keys.bold"),
    text!("keys.kind"),
    text!("keys.colour"),
    text!("keys.opacity"),
    text!("keys.padding"),
];

/// The tab's value texts and which of a cap's states its rows set.
#[derive(Default)]
pub(super) struct Texts {
    size: Memo<u32>,
    gap: Memo<u32>,
    key: Memo<u32>,
    width: Memo<u32>,
    corners: Memo<u32>,
    glow: Memo<u32>,
    plate: Memo<u32>,
    padding: Memo<u32>,
    plate_corners: Memo<u32>,
    /// 0 for idle, 1 for pressed.
    state: usize,
}

/// Whether the track holds live press depth; true while it is not read yet.
fn has_depth<T: Target>(ctx: &Ctx<'_, T>) -> bool {
    ctx.source.is_none_or(|source| source.overview.has_depth)
}

/// A colour with its strength in percent.
fn strength(colour: Rgba) -> u32 {
    (u32::from(colour.3) * 100 + 127) / 255
}

/// `colour` at `percent` strength.
fn with_strength(colour: &mut Rgba, percent: u32) {
    colour.3 = u8::try_from((percent.min(100) * 255 + 50) / 100).unwrap_or(u8::MAX);
}

/// A row of swatches for `colour`, which keeps its strength; one that did not show does.
fn colours(ui: &mut Ui, name: &str, offered: &[(Rgb, Text); 4], colour: &mut Rgba) {
    let shown = offered.map(|(colour, name)| (ink(colour), name.get()));
    let chosen = offered.iter().position(|(offer, _)| offer.with_alpha(colour.3) == *colour);
    if let Some(index) = swatches::swatches(ui, &shown, chosen, name)
        && let Some((picked, _)) = offered.get(index)
    {
        *colour = picked.with_alpha(if colour.3 == 0 { u8::MAX } else { colour.3 });
    }
}

/// The sections (module doc), the first of the inspector unless a picked cap's stands above. What
/// the user changed goes into the overlay edited.
pub(super) fn sections<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, is_first: bool) {
    let view = ctx.keys_view();
    let before = view.style.look();
    let mut look = before;
    let sized = KeysPart { place: view.place, ..KeysPart::default() };
    let percent_before = u32::from(sized.size_percent());
    let mut size = float(percent_before);
    let lacks_depth = !has_depth(ctx);
    let has_places = !ctx.target.overlay().keys.places.is_empty();
    let layout = section(
        ui,
        t!("keys.layout"),
        is_first,
        |_| {},
        |ui| {
            let asked = layout_row(ui, view);
            if has_places {
                note(ui, PLACES.get());
            }
            asked
        },
    );
    let mut tools = Tools { sliders: &mut *ctx.sliders, texts: &mut ctx.edit.texts };
    section(
        ui,
        t!("keys.place"),
        false,
        |_| {},
        |ui| place_rows(ui, &mut tools, (percent_before, &mut size), &mut look),
    );
    section(
        ui,
        t!("keys.depth"),
        false,
        |_| {},
        |ui| depth_rows(ui, &mut tools, &mut look, lacks_depth),
    );
    cap_rows(ui, &mut tools, &mut look);
    section(
        ui,
        t!("keys.glow_and_font"),
        false,
        |_| {},
        |ui| {
            glow_rows(ui, &mut tools, &mut look);
            font_rows(ui, &mut look);
        },
    );
    section(ui, t!("keys.backdrop"), false, |_| {}, |ui| plate_rows(ui, &mut tools, &mut look));
    let percent_now = whole(size);
    if look == before && percent_now == percent_before && layout == Layout::Kept {
        return;
    }
    ctx.target.change(|overlay| {
        let keys = &mut overlay.keys;
        if look != before {
            keys.style = KeysStyle::Custom(look.normalized());
        }
        if percent_now != percent_before {
            keys.set_size_percent(u16::try_from(percent_now).unwrap_or(SIZE_PERCENT.1));
        }
        if let Layout::Preset(preset) = layout {
            keys.preset = preset;
            keys.caps = None;
        }
    });
}

/// Size, whose value was `percent_before`, and Gap.
fn place_rows(
    ui: &mut Ui,
    tools: &mut Tools<'_>,
    (percent_before, size): (u32, &mut f32),
    look: &mut KeysLook,
) {
    row(ui, t!("keys.size"), |ui| {
        let shown = tools.texts.keys.size.of(percent_before, percent);
        let span = range((u32::from(SIZE_PERCENT.0), u32::from(SIZE_PERCENT.1)));
        slide(ui, tools.sliders, (t!("keys.size_name"), shown), size, (span, 5.0));
    });
    row(ui, t!("keys.gap"), |ui| {
        let before = u32::from(look.gap) / 10;
        let mut value = float(before);
        let shown = tools.texts.keys.gap.of(before, pixels);
        let most = float(u32::from(KeysLook::MAX_GAP) / 10);
        let gap = (t!("keys.gap_name"), shown);
        if slide(ui, tools.sliders, gap, &mut value, (0.0..=most, 1.0)) {
            look.gap = u8::try_from(whole(value) * 10).unwrap_or(KeysLook::MAX_GAP);
        }
    });
}

/// What the Layout row asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Kept,
    Preset(CapPreset),
}

/// The Preset row; what it asked for.
fn layout_row(ui: &mut Ui, view: KeysView) -> Layout {
    let presets = CapPreset::ALL;
    let names = presets.map(CapPreset::label);
    let options =
        [names[0], names[1], names[2], names[3], names[4], names[5], names[6], rules::CUSTOM.get()];
    let preset = presets.iter().position(|known| *known == view.preset).unwrap_or(0);
    let mut chosen = if view.is_custom { presets.len() } else { preset };
    // "Custom" is listed only while the caps are the user's: it names a state.
    let listed = if view.is_custom { &options[..] } else { &options[..presets.len()] };
    let picked = row(ui, t!("keys.preset"), |ui| {
        let look = dropdown::Look::Panel(ui.available_width());
        dropdown::choose(ui, look, listed, &mut chosen, t!("keys.preset_name"))
    });
    let preset = presets.get(chosen).filter(|_| picked);
    preset.map_or(Layout::Kept, |preset| Layout::Preset(*preset))
}

/// Depth and Percent, and the line of a clip without press depth.
fn depth_rows(ui: &mut Ui, tools: &mut Tools<'_>, look: &mut KeysLook, lacks_depth: bool) {
    row(ui, t!("keys.shown_as"), |ui| {
        let labels = DepthShows::ALL.map(DepthShows::label);
        let mut chosen = DepthShows::ALL.iter().position(|shows| *shows == look.depth).unwrap_or(0);
        if segments(ui, tools.sliders, ("depth", &labels), &mut chosen) {
            look.depth = DepthShows::ALL[chosen.min(labels.len() - 1)];
        }
    });
    row(ui, t!("keys.percent"), |ui| {
        toggles::switch_compact(ui, &mut look.percent, t!("keys.percent_name"));
    });
    if lacks_depth {
        note(ui, t!("keys.no_depth"));
    }
}

/// The Caps section: the Idle and Pressed switch in its head and the six rows of the state it
/// chose.
fn cap_rows(ui: &mut Ui, tools: &mut Tools<'_>, look: &mut KeysLook) {
    let mut chosen = tools.texts.keys.state.min(1);
    let sliders = &mut *tools.sliders;
    let aside = |ui: &mut Ui| {
        ui.allocate_ui_with_layout(
            vec2(STATE_WIDTH, super::ROW),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                segments(
                    ui,
                    sliders,
                    ("state", &[t!("keys.idle"), t!("keys.pressed")]),
                    &mut chosen,
                )
            },
        );
    };
    super::section_head(ui, t!("keys.caps"), false, aside);
    tools.texts.keys.state = chosen;
    state_rows(ui, tools, look);
    super::section_foot(ui);
}

/// The six rows of the cap state the Caps section's switch chose.
fn state_rows(ui: &mut Ui, tools: &mut Tools<'_>, look: &mut KeysLook) {
    let cap = if tools.texts.keys.state == 0 { &mut look.idle } else { &mut look.pressed };
    row(ui, t!("keys.key"), |ui| colours(ui, t!("keys.key_name"), &PLATE_COLOURS, &mut cap.key));
    row(ui, t!("keys.strength"), |ui| {
        let before = strength(cap.key);
        let mut value = float(before);
        let shown = tools.texts.keys.key.of(before, percent);
        if slide(
            ui,
            tools.sliders,
            (t!("keys.strength_name"), shown),
            &mut value,
            (0.0..=100.0, 5.0),
        ) {
            with_strength(&mut cap.key, whole(value));
        }
    });
    row(ui, t!("keys.outline"), |ui| {
        colours(ui, t!("keys.outline_name"), &CAP_INKS, &mut cap.outline);
    });
    row(ui, t!("keys.width"), |ui| {
        let before = u32::from(cap.outline_width);
        let mut value = float(before);
        let shown = tools.texts.keys.width.of(before, |width| tenths(width, "px"));
        let most = float(u32::from(CapLook::MAX_OUTLINE_WIDTH));
        if slide(ui, tools.sliders, (t!("keys.width_name"), shown), &mut value, (0.0..=most, 5.0)) {
            cap.outline_width = u8::try_from((whole(value) + 2) / 5 * 5).unwrap_or(0);
        }
    });
    row(ui, t!("keys.corners"), |ui| {
        let before = u32::from(cap.corners) / 10;
        let mut value = float(before);
        let shown = tools.texts.keys.corners.of(before, pixels);
        let most = float(u32::from(CapLook::MAX_CORNERS) / 10);
        if slide(ui, tools.sliders, (t!("keys.corners_name"), shown), &mut value, (0.0..=most, 1.0))
        {
            cap.corners = u8::try_from(whole(value) * 10).unwrap_or(CapLook::MAX_CORNERS);
        }
    });
    row(ui, t!("keys.text"), |ui| colours(ui, t!("keys.text_name"), &CAP_INKS, &mut cap.text));
}

/// Glow: its radius, and its colour while it is on.
fn glow_rows(ui: &mut Ui, tools: &mut Tools<'_>, look: &mut KeysLook) {
    row(ui, t!("keys.glow"), |ui| {
        let before = u32::from(look.glow_radius) / 10;
        let mut value = float(before);
        let shown =
            tools.texts.keys.glow.of(before, |radius| {
                if radius == 0 { OFF.get().to_owned() } else { pixels(radius) }
            });
        let most = float(u32::from(KeysLook::MAX_GLOW_RADIUS) / 10);
        if slide(ui, tools.sliders, (t!("keys.glow_name"), shown), &mut value, (0.0..=most, 1.0)) {
            look.glow_radius = u8::try_from(whole(value) * 10).unwrap_or(KeysLook::MAX_GLOW_RADIUS);
        }
    });
    if look.glow_radius > 0 {
        row(ui, t!("keys.glow_colour"), |ui| {
            colours(ui, t!("keys.glow_colour"), &CAP_INKS, &mut look.glow);
        });
    }
}

/// Font and Bold.
fn font_rows(ui: &mut Ui, look: &mut KeysLook) {
    row(ui, t!("keys.font"), |ui| {
        let labels = KeyFont::ALL.map(KeyFont::label);
        let mut chosen = KeyFont::ALL.iter().position(|font| *font == look.font).unwrap_or(0);
        let width = ui.available_width();
        if dropdown::choose(
            ui,
            dropdown::Look::Panel(width),
            &labels,
            &mut chosen,
            t!("keys.font_name"),
        ) {
            look.font = KeyFont::ALL[chosen.min(labels.len() - 1)];
        }
    });
    row(ui, t!("keys.bold"), |ui| {
        toggles::switch_compact(ui, &mut look.bold, t!("keys.bold_name"));
    });
}

/// Backdrop, and the plate's colour, strength, padding and corners while it has one.
fn plate_rows(ui: &mut Ui, tools: &mut Tools<'_>, look: &mut KeysLook) {
    row(ui, t!("keys.kind"), |ui| {
        let labels = KeysBackdrop::ALL.map(KeysBackdrop::label);
        let all = KeysBackdrop::ALL;
        let mut chosen = all.iter().position(|kind| *kind == look.backdrop).unwrap_or(0);
        if segments(ui, tools.sliders, ("kind", &labels), &mut chosen) {
            look.backdrop = all[chosen.min(labels.len() - 1)];
        }
    });
    if look.backdrop == KeysBackdrop::None {
        return;
    }
    row(ui, t!("keys.colour"), |ui| {
        colours(ui, t!("keys.colour_name"), &PLATE_COLOURS, &mut look.plate);
    });
    row(ui, t!("keys.opacity"), |ui| {
        let before = strength(look.plate);
        let mut value = float(before);
        let shown = tools.texts.keys.plate.of(before, percent);
        if slide(
            ui,
            tools.sliders,
            (t!("keys.opacity_name"), shown),
            &mut value,
            (0.0..=100.0, 5.0),
        ) {
            with_strength(&mut look.plate, whole(value));
        }
    });
    row(ui, t!("keys.padding"), |ui| {
        let before = u32::from(look.plate_padding) / 10;
        let mut value = float(before);
        let shown = tools.texts.keys.padding.of(before, pixels);
        let most = float(u32::from(KeysLook::MAX_PLATE_PADDING) / 10);
        if slide(ui, tools.sliders, (t!("keys.padding_name"), shown), &mut value, (0.0..=most, 1.0))
        {
            look.plate_padding = u8::try_from(whole(value) * 10).unwrap_or(0);
        }
    });
    row(ui, t!("keys.corners"), |ui| {
        let before = u32::from(look.plate_corners) / 10;
        let mut value = float(before);
        let shown = tools.texts.keys.plate_corners.of(before, pixels);
        let most = float(u32::from(CapLook::MAX_CORNERS) / 10);
        if slide(
            ui,
            tools.sliders,
            (t!("keys.plate_corners_name"), shown),
            &mut value,
            (0.0..=most, 1.0),
        ) {
            look.plate_corners = u8::try_from(whole(value) * 10).unwrap_or(0);
        }
    });
}
