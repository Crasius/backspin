//! The title row (`.top`): the 48 px back button, which leaves full screen, then the title over the
//! game and day; at the right, 8 apart, Previous, "12 of 418", Next, a separator, Favourite (the
//! outlined star, filled in the kill's yellow when on), Trim (pressed while Trim shows), Export
//! (pressed while its list stands open, `super::super::presets`) and More. The More menu stands
//! 12 under its button; the previews of the previous and next clip stand 12 under theirs once the
//! pointer rested there for the tooltip's delay, aligned to the button's outer edge, and nothing
//! shows without a neighbour.

use std::sync::Arc;

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Area, Color32, Galley, Id, Order, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{TypeRole, full as sizes};
use ui_widgets::controls::filmstrip;
use ui_widgets::picture::button::{IconButton, Size};
use ui_widgets::picture::{self, PALETTE, card};

use super::super::act::Intent;
use super::super::{Mode, Stage, presets};
use super::{Anchor, Peek, Popup};
use crate::firsts::FirstKey;
use crate::logic::keys::Command;
use crate::logic::words::Step;

/// The menu's inside and its line's room (`.menu`: `padding: 4px`; `.mi-sep`: `margin: 4px 6px`).
const MENU_PAD: f32 = 4.0;
const MENU_LINE: (f32, f32) = (4.0, 6.0);
/// The preview's inside, its words' room and the gap above its key line (`.peek`, `.peek-b`,
/// `.peek-k`).
const PEEK_PAD: f32 = 6.0;
const PEEK_WORDS: (f32, f32) = (10.0, 4.0);
const PEEK_KEY: f32 = 8.0;
const PEEK_KEY_ROW: f32 = 24.0;

/// The More menu's items: its words, its key, and whether it is the danger.
fn menu_rows() -> [(&'static str, Option<&'static str>); 5] {
    [
        (t!("menu.rename"), Some("F2")),
        (t!("menu.copy_file"), Some(t!("keys.copy"))),
        (t!("show_in_folder"), None),
        (t!("full.keys"), Some("?")),
        (t!("menu.delete"), Some(t!("keys.delete"))),
    ]
}

pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let place = place_galley(ui, stage);
    let place_width = place.size().x.max(sizes::PLACE_WIDTH);
    let separator = sizes::SEPARATOR.x + 2.0 * sizes::SEPARATOR_MARGIN;
    let group = 6.0 * sizes::BUTTON + place_width + separator + 7.0 * sizes::GROUP_GAP;
    let right = Rect::from_min_max(pos2(rect.right() - group, rect.top()), rect.max);
    let left = Rect::from_min_max(rect.min, pos2(right.left() - sizes::TITLE_GAP, rect.bottom()));
    lead(ui, stage, left);
    ui_widgets::within(ui, right, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = sizes::GROUP_GAP;
            neighbour(ui, stage, Step::Previous);
            let (slot, response) =
                ui.allocate_exact_size(vec2(place_width, sizes::BUTTON), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, place.text()));
            let at = slot.center() - place.size() / 2.0;
            ui.painter().galley(at, place, PALETTE.text_strong);
            neighbour(ui, stage, Step::Next);
            picture::separator(ui);
            buttons(ui, stage);
        });
    });
    if stage.full.popup == Some(Popup::More) {
        menu(ui, stage);
    }
}

/// "12 of 418" (`.cnt`: 14/500).
fn place_galley(ui: &Ui, stage: &Stage<'_>) -> std::sync::Arc<egui::Galley> {
    let font = TypeRole::Label.font_at(14.0);
    text::line(ui, &stage.session.place, font, PALETTE.text_strong, f32::INFINITY)
}

/// The back button, then the title over the game and day, cut with an ellipsis and the whole
/// title as the tooltip.
fn lead(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let back = Rect::from_min_size(
        pos2(rect.left(), rect.center().y - sizes::BUTTON_LARGE / 2.0),
        vec2(sizes::BUTTON_LARGE, sizes::BUTTON_LARGE),
    );
    let pressed = ui_widgets::within(ui, back, |ui| {
        IconButton::new(icons::CARET_LEFT, t!("full.leave"))
            .size(Size::Large)
            .tooltip(t!("full.leave_key"))
            .show(ui)
            .clicked()
    });
    if pressed {
        stage.intents.push(Intent::Fullscreen);
    }
    let words_left = back.right() + sizes::TITLE_GAP;
    let room = (rect.right() - words_left).max(0.0);
    let title = text::line(
        ui,
        stage.session.shown_title(),
        sizes::TITLE.font(),
        PALETTE.text_primary,
        room,
    );
    let meta_font = TypeRole::Body.font_at(14.0);
    let meta = text::line(ui, &stage.session.meta, meta_font, PALETTE.text_secondary, room);
    let gap = 2.0;
    let block = sizes::TITLE.line_height + gap + meta.size().y;
    let top = rect.center().y - block / 2.0;
    let title_rect =
        Rect::from_min_size(pos2(words_left, top), vec2(title.size().x, sizes::TITLE.line_height));
    let is_cut = title.elided;
    let response = ui.interact(title_rect, Id::unique("full screen title"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, stage.session.shown_title()));
    let title_top = title_rect.center().y - title.size().y / 2.0;
    ui.painter().galley(pos2(words_left, title_top), title, PALETTE.text_primary);
    if is_cut {
        let _tooltip = response.on_hover_text(stage.session.shown_title());
    }
    let meta_at = pos2(words_left, title_rect.bottom() + gap);
    ui.painter().galley(meta_at, meta, PALETTE.text_secondary);
}

/// Previous or Next: greyed with its reason without a neighbour; with one, its preview after the
/// rest ([`peek`]).
fn neighbour(ui: &mut Ui, stage: &mut Stage<'_>, step: Step) {
    let has = stage.session.neighbours[step.slot()].is_some();
    let icon = match step {
        Step::Previous => icons::CARET_LEFT,
        Step::Next => icons::CARET_RIGHT,
    };
    let button = IconButton::new(icon, step.name()).enabled(has);
    let button =
        if has { button } else { button.tooltip(&stage.session.neighbour_tips[step.slot()]) };
    let response = button.show(ui);
    let full = &mut *stage.full;
    if has && response.hovered() {
        if full.peek.is_none_or(|peek| peek.step != step) {
            full.peek = Some(Peek { step, since: stage.tick.now, is_closed: false });
        }
        full.peek_anchor = Anchor(response.rect);
    } else if full.peek.is_some_and(|peek| peek.step == step) {
        full.peek = None;
    }
    if response.clicked() {
        let command = match step {
            Step::Previous => Command::Previous,
            Step::Next => Command::Next,
        };
        stage.intents.push(Intent::Command(command));
    }
}

/// Favourite, Trim, Export and More.
fn buttons(ui: &mut Ui, stage: &mut Stage<'_>) {
    let is_favourite = stage.session.is_favourite();
    let (name, ink) = if is_favourite {
        (t!("full.unfavourite"), PALETTE.markers.kill)
    } else {
        (t!("full.add_favourite"), PALETTE.text_control)
    };
    let favourite = IconButton::new(icons::STAR.lit(is_favourite), t!("full.favourite"))
        .lit(is_favourite)
        .ink(ink)
        .tooltip(name);
    if favourite.show(ui).clicked() {
        stage.intents.push(Intent::Favourite(!is_favourite));
    }
    let is_trim = stage.mode == Mode::Trim;
    let trim =
        IconButton::new(icons::SCISSORS, t!("trim.title")).on(is_trim).tooltip(t!("full.trim_key"));
    if trim.show(ui).clicked() {
        stage.intents.push(if is_trim { Intent::Back } else { Intent::Command(Command::Trim) });
    }
    let tip = stage.list_blocker.unwrap_or(presets::TIP.get());
    let export =
        IconButton::new(icons::EXPORT, t!("export.name")).on(stage.list.is_open).tooltip(tip);
    let export = export.enabled(stage.list_blocker.is_none());
    let response = export.show(ui);
    presets::list(ui, stage, &response, response.clicked());
    let is_open = stage.full.popup == Some(Popup::More);
    let more =
        IconButton::new(icons::DOTS_THREE, t!("full.more")).on(is_open).tooltip(t!("full.more"));
    let response = more.show(ui);
    stage.full.anchors[2] = Anchor(response.rect);
    if response.clicked() {
        stage.full.popup = if is_open { None } else { Some(Popup::More) };
    }
}

/// The More menu (`.menu`: 248 wide, 12 under its button, its right edge on the button's).
fn menu(ui: &Ui, stage: &mut Stage<'_>) {
    let anchor = stage.full.anchors[2].0;
    let height = 2.0 * MENU_PAD + 5.0 * sizes::MENU_ITEM + 2.0 * MENU_LINE.0 + 1.0;
    let rect = Rect::from_min_size(
        pos2(anchor.right() - sizes::MENU_WIDTH, anchor.bottom() + sizes::POPUP_GAP),
        vec2(sizes::MENU_WIDTH, height),
    );
    let ctx = ui.ctx().clone();
    let chosen = Area::new(Id::unique("full screen menu"))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .show(&ctx, |ui| {
            card::paint(ui.painter(), rect, card::MENU);
            let mut chosen = None;
            let mut top = rect.top() + MENU_PAD;
            let rows = menu_rows();
            for (index, (words, key)) in rows.into_iter().enumerate() {
                let is_danger = index == rows.len() - 1;
                if is_danger {
                    let line = Rect::from_min_size(
                        pos2(rect.left() + MENU_PAD + MENU_LINE.1, top + MENU_LINE.0),
                        vec2(rect.width() - 2.0 * (MENU_PAD + MENU_LINE.1), 1.0),
                    );
                    ui.painter().rect_filled(line, 0, PALETTE.line);
                    top += 2.0 * MENU_LINE.0 + 1.0;
                }
                let item = Rect::from_min_size(
                    pos2(rect.left() + MENU_PAD, top),
                    vec2(rect.width() - 2.0 * MENU_PAD, sizes::MENU_ITEM),
                );
                top += sizes::MENU_ITEM;
                if card::menu_item(ui, item, words, (key, is_danger)).clicked() {
                    chosen = Some(index);
                }
            }
            chosen
        });
    let Some(index) = chosen.inner else {
        super::popups::close_outside(&ctx, stage, rect, anchor);
        return;
    };
    stage.full.popup = None;
    match index {
        0 => stage.intents.push(Intent::Command(Command::Rename)),
        1 => stage.intents.push(Intent::CopyFile),
        2 => stage.intents.push(Intent::ShowInFolder),
        3 => stage.full.sheet = true,
        _ => stage.intents.push(Intent::Command(Command::Delete)),
    }
}

/// The preview of the clip Previous or Next opens (`.peek`), once the pointer rested on its
/// button for the tooltip's delay (module doc).
pub(super) fn peek(ui: &Ui, stage: &mut Stage<'_>) {
    let Some(peek) = stage.full.peek.filter(|peek| !peek.is_closed) else { return };
    let delay = f64::from(ui.style().interaction.tooltip_delay);
    let waited = stage.tick.now - peek.since;
    if waited < delay {
        ui.ctx().request_repaint_after_secs(ui_theme::narrow(delay - waited));
        return;
    }
    let slot = peek.step.slot();
    let Some(neighbour) = stage.session.neighbours[slot].as_ref() else { return };
    let anchor = stage.full.peek_anchor.0;
    let words_room = sizes::POPUP_WIDTH - 2.0 * (PEEK_PAD + PEEK_PAD);
    let title = text::line(
        ui,
        &neighbour.title,
        TypeRole::Lead.font_at(15.0),
        PALETTE.text_primary,
        words_room,
    );
    let meta = text::line(
        ui,
        &stage.session.neighbour_meta[slot],
        TypeRole::Body.font_at(13.0),
        PALETTE.text_secondary,
        words_room,
    );
    let words = PEEK_WORDS.0
        + title.size().y
        + 2.0
        + meta.size().y
        + PEEK_KEY
        + 1.0
        + PEEK_KEY
        + PEEK_KEY_ROW
        + PEEK_WORDS.1;
    let size = vec2(sizes::POPUP_WIDTH, 2.0 * PEEK_PAD + sizes::PEEK_FRAME.y + words);
    let left = match peek.step {
        Step::Previous => anchor.left(),
        Step::Next => anchor.right() - size.x,
    };
    let rect = Rect::from_min_size(pos2(left, anchor.bottom() + sizes::POPUP_GAP), size);
    let first =
        stage.firsts.drawn(&FirstKey::of(&neighbour.entry), (stage.tick.pass, stage.tick.now));
    let frame = first.map(|held| (held.texture.id(), held.size));
    let ctx = ui.ctx().clone();
    Area::new(Id::unique("full screen peek"))
        .order(Order::Tooltip)
        .fixed_pos(rect.min)
        .interactable(false)
        .show(&ctx, |ui| {
            let read = ui.allocate_rect(rect, Sense::hover());
            read.widget_info(|| {
                WidgetInfo::labeled(
                    Role::Tooltip,
                    true,
                    format!("{}: {}", peek.step.name(), neighbour.title),
                )
            });
            peek_card(ui, rect, (title, meta), frame, peek.step);
        });
}

/// The preview's card in `rect`: the neighbour's first `frame`, its `title` and `meta` words, a
/// line, and the name of `step` with its key.
fn peek_card(
    ui: &Ui,
    rect: Rect,
    (title, meta): (Arc<Galley>, Arc<Galley>),
    frame: Option<(egui::TextureId, [u32; 2])>,
    step: Step,
) {
    card::paint(ui.painter(), rect, card::POPUP);
    let picture = Rect::from_min_size(rect.min + vec2(PEEK_PAD, PEEK_PAD), sizes::PEEK_FRAME);
    paint_frame(ui, picture, 8, frame);
    let left = picture.left() + PEEK_PAD;
    let mut top = picture.bottom() + PEEK_WORDS.0;
    let title_height = title.size().y;
    ui.painter().galley(pos2(left, top), title, PALETTE.text_primary);
    top += title_height + 2.0;
    let meta_height = meta.size().y;
    ui.painter().galley(pos2(left, top), meta, PALETTE.text_secondary);
    top += meta_height + PEEK_KEY;
    let line = Rect::from_min_size(pos2(picture.left(), top), vec2(picture.width(), 1.0));
    ui.painter().rect_filled(line, 0, PALETTE.line);
    let row = Rect::from_min_size(
        pos2(left, top + 1.0 + PEEK_KEY),
        vec2(picture.width() - 2.0 * PEEK_PAD, PEEK_KEY_ROW),
    );
    let label = text::line(
        ui,
        step.name(),
        TypeRole::Body.font_at(13.0),
        PALETTE.text_secondary,
        row.width(),
    );
    let label_top = row.center().y - label.size().y / 2.0;
    ui.painter().galley(pos2(row.left(), label_top), label, PALETTE.text_secondary);
    card::key_cap(ui, step.key(), pos2(row.right(), row.center().y));
}

/// A frame `(texture, size)` cropped to cover `rect` with `radius` corners, or the window's
/// ground while it loads.
pub(super) fn paint_frame(
    ui: &Ui,
    rect: Rect,
    radius: u8,
    frame: Option<(egui::TextureId, [u32; 2])>,
) {
    let shape = match frame {
        Some((texture, [width, height])) => {
            let aspect = ui_theme::narrow(f64::from(width.max(1)) / f64::from(height.max(1)));
            let uv = filmstrip::cover_uv(rect.width() / rect.height(), aspect);
            egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, uv)
        }
        None => egui::epaint::RectShape::filled(rect, radius, PALETTE.frame),
    };
    ui.painter().add(shape);
}
