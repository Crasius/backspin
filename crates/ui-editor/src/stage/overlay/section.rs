//! The Viewer's Overlay section stands first in the side panel for clips with input data.
//!
//! ```text
//! Overlay  Save with overlay  Reset  [switch]
//! Own look for this clip
//! Mouse   [ Plate      v ]  [=]     [switch]
//! Keys    [ Fill       v ]  [=]     [switch]
//! ```
//!
//! - **The head** carries the layer's switch (the lane's switch and T set the same value) and,
//!   while the clip has a look of its own, "Reset" before it, which takes it away (its name and
//!   tooltip say what the clip follows then: "Reset to Counter-Strike 2"). Before them stands
//!   "Save with overlay", which writes the clip again with the overlay burnt in ([`super::export`]).
//!   Where a language's words leave no room for both, "Reset" stands in the line below.
//! - **Whose look** the clip shows, in one line with the words of the inspector's head
//!   (`ui_overlay::whose`): "Own look", "Follows Counter-Strike 2" or "Follows All games".
//! - **A part's row** (Mouse, Keys): its preset ("Custom" once a value of the inspector differs;
//!   choosing a preset drops the user's own values), the button that opens the inspector on the
//!   part ([`super::inspector`]) and the part's switch.
//! - **Keys** on a clip whose track holds no keys says so in place of its preset and has no
//!   switch to turn; its inspector still opens, since the mouse's buttons can show as caps.
//! - **Its height** is the same with one part and with two and with or without "Reset"
//!   so nothing below it moves (UL-08). Only a running export and its fresh result
//!   add rows below the parts.
//! - A track this build cannot read shows the head and the reason in place of the rows.

use bsp_i18n::t;
use bsp_model::clip::overlay::{KeysPreset, KeysStyle, MousePreset, MouseStyle};
use egui::accesskit::Role;
use egui::{Align, Color32, Id, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_overlay::Part;
use ui_overlay::rules::{self, Whose};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::controls::{dropdown, toggles};

use super::Look;
use crate::input::State;
use crate::stage::Stage;
use crate::stage::parts::{self, SIDE_PAD};
use crate::stage::viewer::{DETAIL_ROW, detail_heading};

/// Leave space below the source of the overlay settings before the first dropdown.
const WHOSE: f32 = tokens::CONTROL_HEIGHT_SMALL;
/// A part's name column and the gaps of its row.
const NAME: f32 = 44.0;
pub(super) const GAP: f32 = tokens::GAP_10;

/// The section keeps its rows' space even if the input data cannot be read.
pub(crate) fn show(ui: &mut Ui, stage: &mut Stage<'_>) {
    let Some(look) = super::look(stage.session, stage.overlay_defaults) else { return };
    let unreadable = stage.session.overlay.as_ref().and_then(|overlay| match overlay.layer.state {
        State::Unreadable(reason) => Some(reason),
        State::Loading | State::Ready(_) => None,
    });
    let head = detail_heading(ui, t!("overlay.name"));
    if let Some(reason) = unreadable {
        let (rect, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), WHOSE + 2.0 * DETAIL_ROW),
            Sense::hover(),
        );
        let palette = theme::palette(ui.ctx());
        let top = rect.left_top() + vec2(SIDE_PAD, 0.0);
        let width = rect.width() - 2.0 * SIDE_PAD;
        let font = TypeRole::Small.font();
        let words = text::wrapped(
            ui,
            reason.sentence(),
            (font, palette.text_secondary),
            (width, usize::MAX, Align::LEFT),
        );
        ui.painter().galley(top, words, palette.text_secondary);
        return;
    }
    let size = tokens::SWITCH_COMPACT;
    let centre = pos2(head.right() - SIDE_PAD - size.x / 2.0, head.center().y);
    let mut is_on = look.is_on;
    let place = Rect::from_center_size(centre, size);
    let room = Rect::from_min_max(head.min, pos2(place.left() - GAP, head.bottom()));
    let has_room = head_holds_reset(ui, stage, room);
    let left = if has_room { reset(ui, stage, look, room) } else { room.right() };
    super::export::head(ui, stage, Rect::from_min_max(room.min, pos2(left, room.bottom())));
    let switch = ui_widgets::within(ui, place, |ui| {
        toggles::switch_compact(ui, &mut is_on, t!("overlay.show"))
    });
    if switch.changed() {
        super::change(stage, |overlay| overlay.on = is_on);
    }
    let line = whose(ui, stage, look);
    if !has_room {
        reset(ui, stage, look, line);
    }
    mouse(ui, stage, look);
    keys(ui, stage, look);
    super::export::show(ui, stage);
}

/// The app's inline action (`buttons::inline_action`) saying `words` at the right end of `room`, on
/// its middle, named `name`; greyed and deaf to clicks unless `is_enabled`. Its width and its
/// response, to which the caller gives its tooltip.
pub(super) fn action(
    ui: &mut Ui,
    room: Rect,
    (words, name): (&str, &str),
    is_enabled: bool,
) -> (f32, egui::Response) {
    let right = pos2(room.right(), room.center().y);
    let response = buttons::inline_action(ui, right, (words, name), is_enabled);
    (response.rect.width(), response)
}

/// Whether the head's `room` holds its title, "Save with overlay" and "Reset" side by side.
fn head_holds_reset(ui: &Ui, stage: &Stage<'_>, room: Rect) -> bool {
    let font = TypeRole::Heading.font();
    let title = text::line(ui, t!("overlay.name"), font, Color32::PLACEHOLDER, f32::INFINITY);
    let reset = buttons::inline_action_width(ui, t!("overlay.reset"));
    let save = super::export::head_width(ui, stage);
    SIDE_PAD + title.size().x + GAP + save + GAP + reset <= room.width()
}

/// "Reset" at the right end of `room`, while the clip has a look of its own (module doc); where
/// the room left of it ends.
fn reset(ui: &mut Ui, stage: &mut Stage<'_>, look: Look, room: Rect) -> f32 {
    if look.whose != Whose::Clip {
        return room.right();
    }
    let has_game = stage.overlay_defaults.game_has_own(&stage.session.entry.sidecar.game);
    let Some(overlay) = stage.session.overlay.as_mut() else { return room.right() };
    let name =
        if has_game { overlay.words.reset_to_game.as_str() } else { t!("overlay.reset_all") };
    let (width, response) = action(ui, room, (t!("overlay.reset"), name), true);
    if response.on_hover_text(name).clicked() {
        overlay.own = None;
        overlay.close();
    }
    room.right() - width - GAP
}

/// Whose look the clip shows; the line's place.
fn whose(ui: &mut Ui, stage: &Stage<'_>, look: Look) -> Rect {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), WHOSE), Sense::hover());
    let inner = rect.shrink2(vec2(SIDE_PAD, 0.0));
    let Some(overlay) = stage.session.overlay.as_ref() else { return inner };
    let words = match look.whose {
        Whose::Game => overlay.words.follows_game.as_str(),
        Whose::All => t!("overlay.follows_all"),
        Whose::Clip => ui_overlay::whose::OWN.get(),
    };
    let ink = palette.text_secondary;
    let galley = text::line(ui, words, TypeRole::Small.font(), ink, inner.width());
    let label = Rect::from_min_size(pos2(inner.left(), inner.top() + 2.0), galley.size());
    let told = ui.interact(label, Id::unique("overlay whose"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(label.min, galley, ink);
    inner
}

/// What a part's row shows and what its controls are called.
struct PartRow<'a> {
    part: Part,
    name: &'a str,
    /// The presets, the one chosen and the dropdown's name; or why the part has none to show.
    presets: Result<(&'a [&'a str], usize, &'a str), &'a str>,
    is_on: bool,
    switch: &'a str,
    customize: &'a str,
}

/// What the user did in a part's row: the preset picked and the switch's new value.
struct Asked {
    preset: Option<usize>,
    is_on: Option<bool>,
}

/// A part's row: its name, its preset, the button for its settings and its switch.
fn part_row(ui: &mut Ui, stage: &mut Stage<'_>, row: &PartRow<'_>) -> Asked {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), DETAIL_ROW), Sense::hover());
    let inner = rect.shrink2(vec2(SIDE_PAD, 0.0));
    let mut is_on = row.is_on;
    let (preset, customize, switched) = ui_widgets::within(ui, inner, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let font = TypeRole::Body.font();
            parts::words(ui, row.name, (font, palette.text_primary), NAME);
            ui.add_space(NAME - ui.min_rect().width().min(NAME));
            let button = Button::icon_small(icons::SLIDERS_HORIZONTAL, row.customize);
            let end = button.width(ui) + tokens::SWITCH_COMPACT.x + 2.0 * GAP;
            let width = (ui.available_width() - end).max(0.0);
            let preset = match row.presets {
                Ok((options, chosen, name)) => {
                    let mut chosen = chosen;
                    let look = dropdown::Look::Panel(width);
                    dropdown::choose(ui, look, options, &mut chosen, name).then_some(chosen)
                }
                Err(reason) => {
                    parts::words(
                        ui,
                        reason,
                        (TypeRole::Small.font(), palette.text_secondary),
                        width,
                    );
                    ui.add_space(width - (ui.min_rect().width() - NAME - GAP).min(width));
                    None
                }
            };
            let customize = button.show(ui);
            let switched = if row.presets.is_ok() {
                toggles::switch_compact(ui, &mut is_on, row.switch).changed()
            } else {
                toggles::switch_disabled(ui, false, row.switch);
                false
            };
            (preset, customize, switched)
        })
        .inner
    });
    if customize.clicked()
        && let Some(overlay) = stage.session.overlay.as_mut()
    {
        overlay.edit.select(row.part);
        ui.ctx().request_repaint();
    }
    Asked { preset, is_on: switched.then_some(is_on) }
}

/// The Mouse row (module doc).
fn mouse(ui: &mut Ui, stage: &mut Stage<'_>, look: Look) {
    let presets = MousePreset::ALL.map(MousePreset::label);
    let options = [presets[0], presets[1], presets[2], rules::CUSTOM.get()];
    let chosen = rules::preset_index(&look.mouse.style);
    // "Custom" is listed only while the look is one: it names a state, it cannot be chosen.
    let listed = if chosen < presets.len() { &options[..presets.len()] } else { &options[..] };
    let row = PartRow {
        part: Part::Mouse,
        name: t!("overlay.mouse"),
        presets: Ok((listed, chosen, t!("overlay.mouse_look"))),
        is_on: look.mouse.on,
        switch: t!("overlay.mouse"),
        customize: t!("overlay.mouse_customize"),
    };
    let asked = part_row(ui, stage, &row);
    if let Some(preset) = asked.preset.and_then(|index| MousePreset::ALL.get(index)) {
        super::change(stage, |overlay| overlay.mouse.style = MouseStyle::Preset(*preset));
    }
    if let Some(is_on) = asked.is_on {
        super::change(stage, |overlay| overlay.mouse.on = is_on);
    }
}

/// The Keys row (module doc).
fn keys(ui: &mut Ui, stage: &mut Stage<'_>, look: Look) {
    let presets = KeysPreset::ALL.map(KeysPreset::label);
    let options = [presets[0], presets[1], presets[2], rules::CUSTOM.get()];
    let chosen = rules::keys_preset_index(&look.keys.style);
    let listed = if chosen < presets.len() { &options[..presets.len()] } else { &options[..] };
    let ready = stage.session.overlay.as_ref().and_then(|overlay| overlay.layer.ready());
    let has_keys = ready.is_none_or(|ready| ready.overview.has_keys);
    let row = PartRow {
        part: Part::Keys,
        name: t!("overlay.keys"),
        presets: if has_keys {
            Ok((listed, chosen, t!("overlay.keys_look")))
        } else {
            Err(t!("overlay.no_keys"))
        },
        is_on: look.keys.on,
        switch: t!("overlay.keys"),
        customize: t!("overlay.keys_customize"),
    };
    let asked = part_row(ui, stage, &row);
    if let Some(preset) = asked.preset.and_then(|index| KeysPreset::ALL.get(index)) {
        super::change(stage, |overlay| overlay.keys.style = KeysStyle::Preset(*preset));
    }
    if let Some(is_on) = asked.is_on {
        super::change(stage, |overlay| overlay.keys.on = is_on);
    }
}
