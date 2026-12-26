//! The head of the setup's recording page: what this PC is, and the presets as tiles, each a
//! picture to record in one press (`crate::page::encoder::recommended`).

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Align, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text::{self, wrapped};
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::palette::mix;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, motion};
use ui_widgets::layout::{panel, row};

use crate::page::SettingsPage;
use crate::page::encoder::recommended;

/// The corner of the card and the tiles, as the settings' cards.
const CORNER: u8 = 10;
/// Below this width the PC's parts stand in two lines. Ours: a long card name takes two lines.
const ONE_LINE: f32 = 760.0;
/// The least width of a tile before a line holds one fewer.
const TILE_MIN: f32 = 104.0;

/// What this PC is: its processor, graphics card, RAM and screen, as far as they are known.
pub(super) fn parts(ui: &mut Ui, page: &SettingsPage) {
    let machine = &recommended::machine(page);
    let memory = machine.memory.map(|bytes| t!("setup.memory", gb = bytes >> 30));
    let parts: Vec<(Icon, &str, String)> = [
        (icons::CPU, t!("setup.processor"), machine.processor.clone()),
        (icons::GRAPHICS_CARD, t!("setup.card"), recommended::card_words(page)),
        (icons::STACK, t!("setup.ram"), memory),
        (icons::MONITOR, t!("setup.monitor"), Some(recommended::screen_words(page))),
    ]
    .into_iter()
    .filter_map(|(icon, name, value)| Some((icon, name, value?)))
    .collect();
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width();
    let per_line = if width < ONE_LINE { 2 } else { parts.len().max(1) };
    let pad = tokens::SPACE_L;
    #[expect(clippy::cast_precision_loss, reason = "at most four")]
    let cell = (width - 2.0 * pad) / per_line as f32;
    let text_left = icons::SIZE + tokens::SPACE_M;
    let room = (cell - text_left - tokens::SPACE_M).max(0.0);
    let top = ui.cursor().min;
    let ground = ui.painter().add(egui::Shape::Noop);
    let mut y = top.y + pad;
    for line in parts.chunks(per_line) {
        let mut height: f32 = 0.0;
        for (index, (icon, name, value)) in line.iter().enumerate() {
            #[expect(clippy::cast_precision_loss, reason = "at most four")]
            let at = pos2(top.x + pad + index as f32 * cell, y);
            let row = (room, usize::MAX, Align::Min);
            let ink = palette.text_secondary;
            let name_galley = wrapped(ui, name, (TypeRole::Small.font(), ink), row);
            let ink = palette.text_primary;
            let value_galley = wrapped(ui, value, (TypeRole::Label.font(), ink), row);
            let words = at + vec2(text_left, 0.0);
            let under = words + vec2(0.0, name_galley.size().y + tokens::SPACE_XS);
            let tall = under.y + value_galley.size().y - y;
            let place = Rect::from_min_size(at, vec2(cell, tall));
            let response = ui.interact(place, ui.scope_id().with(name), Sense::hover());
            response
                .widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{name}: {value}")));
            let middle = at + vec2(icons::SIZE / 2.0, tall / 2.0);
            ui_widgets::glyph::paint(ui, *icon, middle, icons::SIZE, palette.text_secondary);
            ui.painter().galley(words, name_galley, palette.text_secondary);
            ui.painter().galley(under, value_galley, palette.text_primary);
            height = height.max(tall);
        }
        y += height + pad;
    }
    let card = Rect::from_min_max(top, pos2(top.x + width, y));
    let edge = Stroke::new(1.0, palette.line);
    let shape = egui::epaint::RectShape::new(card, CORNER, palette.panel, edge, StrokeKind::Inside);
    ui.painter().set(ground, shape);
    ui.advance_cursor_after_rect(card);
}

/// The presets this screen can show, the one in use marked.
pub(super) fn presets(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    panel::group_title(ui, t!("setup.presets"));
    let presets: Vec<_> = recommended::presets(page).collect();
    let width = ui.available_width();
    let gap = tokens::SPACE_S;
    #[expect(clippy::cast_precision_loss, reason = "a handful of tiles")]
    let wide = |count: usize| (width - gap * (count - 1) as f32) / count as f32;
    let per_line = (1..=presets.len()).rev().find(|n| wide(*n) >= TILE_MIN).unwrap_or(1);
    let codec = page.settings().recording.codec;
    let (small, big) = (TypeRole::Small.font(), TypeRole::Title.font());
    let line = |font| text::normal_line_height(ui.ctx(), font);
    let height = 2.0 * tokens::SPACE_M + line(&big) + 2.0 * line(&small) + tokens::SPACE_XS;
    let size = vec2(wide(per_line), height.ceil());
    let top = ui.cursor().min;
    let mut end = top.y;
    for (index, preset) in presets.into_iter().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "a handful of tiles")]
        let (row, column) = ((index / per_line) as f32, (index % per_line) as f32);
        let at = top + vec2(column * (size.x + gap), row * (size.y + gap));
        let place = Rect::from_min_size(at, size);
        end = end.max(place.bottom());
        let title = t!("setup.preset", height = preset.height);
        let (rate, bitrate) =
            (t!("setup.fps", fps = preset.frame_rate), preset.bitrate(codec).to_string());
        let is_on = recommended::is_preset(page, preset);
        if tile(ui, place, [&title, &rate, &bitrate], is_on) {
            recommended::take_preset(page, preset, now);
        }
    }
    ui.advance_cursor_after_rect(Rect::from_min_max(top, pos2(top.x + width, end)));
}

/// One tile with its three lines; whether it was pressed.
fn tile(ui: &mut Ui, place: Rect, [title, rate, bitrate]: [&str; 3], is_on: bool) -> bool {
    let palette = theme::palette(ui.ctx());
    let name = format!("{title}, {rate}, {bitrate}");
    let response = ui.interact(place, ui.scope_id().with(&name), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, is_on, &name));
    let lit = motion::fade(ui.ctx(), response.id.with("on"), is_on, motion::MEDIUM);
    let tint = mix(palette.panel, palette.accent, 0.14);
    let resting = mix(palette.panel, tint, lit);
    let edge = Stroke::new(1.0 + lit, mix(palette.line, palette.accent, lit));
    let fill = row::state_fill(ui, &response, resting);
    ui.painter().rect(place, CORNER, fill, edge, StrokeKind::Inside);
    ui_widgets::focus::ring_control(ui, &response, place);
    let mut y = place.top() + tokens::SPACE_M;
    let room = place.width() - 2.0 * tokens::SPACE_S;
    let lines = [
        (title, TypeRole::Title, palette.text_primary),
        (rate, TypeRole::Small, palette.text_primary),
        (bitrate, TypeRole::Small, palette.text_secondary),
    ];
    for (index, (words, role, ink)) in lines.into_iter().enumerate() {
        let galley = text::line(ui, words, role.font(), ink, room);
        let at = pos2(place.center().x - galley.size().x / 2.0, y);
        y += galley.size().y + if index == 0 { tokens::SPACE_XS } else { 0.0 };
        ui.painter().galley(at, galley, ink);
    }
    response.clicked()
}
