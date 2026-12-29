//! What the player's panel and the clip details are made of where a user files a clip: a button that
//! looks like a search ([`Kind::Opener`]), the search with what it finds ([`Kind::Finder`]), a line
//! that is switched as a whole ([`Kind::Tick`]) and the box of small words with a field behind them
//! ([`Kind::Tokens`]).
//!
//! **Finder.** The field has the keyboard from the start and keeps it after a pick. One line is
//! marked: the first, or the one the arrows went to. Enter picks the marked line once the user
//! walked; before that the add-on gets the words, so a line that is still from the words before
//! is never picked. In a room of a fixed height the lines scroll in what is left of it. A line is a
//! [`Kind::Tick`] or any other view: one that does something on a click is walked to as well, and
//! what does nothing, a heading or the words that nothing was found, only stands there.

use backspin_contract::view::{Button, Gesture, Hand, Kind, Node, On, Value};
use bsp_view::state::Draft;
use bsp_view::{Id, children};
use egui::accesskit::Role;
use egui::{
    Align2, Color32, CursorIcon, Key, Modifiers, Rect, Response, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::fonts::TextWeight;
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::chips;
use ui_widgets::controls::field::{self, SearchLook};
use ui_widgets::layout::row::state_fill;
use ui_widgets::{focus, glyph};

use crate::look;
use crate::painter::Drawer;
use crate::stage::{area, eid};

/// The height of a line that is switched as a whole.
pub(crate) const TICK: f32 = tokens::TRACK_ROW + tokens::SPACE_XS;
/// Between the field, what stands under it and the lines.
const GAP: f32 = tokens::SPACE_M;
/// The least lines that stay in view.
const LEAST: f32 = 3.0;

/// Looks like a search field; its key stands at its end where there is room.
pub(crate) fn opener(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    id: Id,
    rect: Rect,
    own: (&str, &str),
) -> Response {
    let (label, key) = own;
    let palette = d.stage.palette;
    let response = ui.interact(rect, eid(id.with("opener")), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let fill = state_fill(ui, &response, palette.panel);
    let edge = Stroke::new(1.0, palette.line_strong);
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, edge, StrokeKind::Inside);
    let (middle, ink) = (rect.center().y, palette.text_secondary);
    let at = pos2(rect.left() + tokens::SPACE_L, middle);
    glyph::paint(ui, icons::MAGNIFYING_GLASS, at, tokens::ICON_INLINE, ink);
    let left = rect.left() + tokens::SPACE_L * 2.0;
    let width = rect.right() - left - tokens::SPACE_S;
    let line = text::line(ui, label, TypeRole::Body.font(), ink, width);
    let hint = chips::key_hint_width(ui, key, TextWeight::Regular);
    if !key.is_empty() && line.size().x + hint + tokens::SPACE_S <= width {
        let at = pos2(left + width - hint, middle);
        chips::paint_key_hint(ui, key, at, (false, TextWeight::Regular));
    }
    ui.painter().galley(pos2(left, middle - line.size().y / 2.0), line, ink);
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    let said = if key.is_empty() { label.to_owned() } else { format!("{label} ({key})") };
    response.on_hover_cursor(CursorIcon::Text).on_hover_text(said)
}

/// The colour of the kind at this place: a few that follow each other.
const fn hue(d: &Drawer<'_, '_>, at: u32) -> Color32 {
    match at % 3 {
        0 => d.stage.palette.warning,
        1 => d.stage.palette.markers.round_won,
        _ => d.stage.palette.accent,
    }
}

/// One large line to click, its words cut before the check at its end; `is_marked` while a search
/// would pick it.
pub(crate) fn tick(
    d: &mut Drawer<'_, '_>,
    ui: &Ui,
    (node, id): (&Node, Id),
    rect: Rect,
    is_marked: bool,
) {
    let Kind::Tick { label, icon, is_on, hue: place, by_itself } = &node.kind else { return };
    let palette = d.stage.palette;
    let is_fixed = !by_itself.is_empty();
    let now = d.shown(ui, id, is_on);
    let sense = if is_fixed { Sense::hover() } else { Sense::click() };
    let response = ui.interact(rect, eid(id.with("tick")), sense);
    response.widget_info(|| {
        let is_free = !is_fixed && response.enabled();
        WidgetInfo::selected(Role::CheckBox, is_free, now || is_fixed, label)
    });
    let ground = if is_marked { palette.field } else { Color32::TRANSPARENT };
    let fill = state_fill(ui, &response, ground);
    ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, fill);
    let middle = rect.center().y;
    let left = rect.left() + tokens::SPACE_L;
    if let Some(icon) = icon {
        let own = place.map(|at| hue(d, at)).or(look::tone(node.look.tone, &palette));
        let ink = own.unwrap_or(palette.text_secondary);
        glyph::paint(ui, look::icon(icon), pos2(left, middle), icons::SIZE, ink);
    }
    let right = rect.right() - tokens::SPACE_L;
    let end = if is_fixed { tokens::SPACE_3XL } else { tokens::SPACE_L };
    let room = (right - left - end - tokens::SPACE_L).max(0.0);
    let ink = palette.text_primary;
    let words = text::line(ui, label, TypeRole::Control.font(), ink, room);
    let at = pos2(left + tokens::SPACE_L, middle - words.size().y / 2.0);
    ui.painter().galley(at, words, ink);
    if is_fixed {
        let at = pos2(rect.right() - tokens::SPACE_XS, middle);
        let (font, ink) = (TypeRole::Small.font(), palette.text_tint);
        ui.painter().text(at, Align2::RIGHT_CENTER, by_itself, font, ink);
    } else {
        check(d, ui, pos2(right, middle), now);
    }
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    if response.clicked() && !is_fixed {
        switch(d, ui, (node, id));
    }
    let hint = if node.look.hint.is_empty() { label } else { &node.look.hint };
    if let Some(because) = &node.look.disabled_because {
        response.on_disabled_hover_text(because);
    } else {
        response.on_hover_text(hint);
    }
}

fn check(d: &Drawer<'_, '_>, ui: &Ui, at: egui::Pos2, is_on: bool) {
    let palette = d.stage.palette;
    let mark = Rect::from_center_size(at, vec2(tokens::SPACE_L, tokens::SPACE_L));
    if is_on {
        ui.painter().rect_filled(mark, tokens::RADIUS_TILE, palette.accent);
        glyph::paint(ui, icons::CHECK, mark.center(), tokens::SPACE_L, palette.knob);
    } else {
        let edge = Stroke::new(1.0, palette.line_strong);
        ui.painter().rect_stroke(mark, tokens::RADIUS_TILE, edge, StrokeKind::Inside);
    }
}

fn switch(d: &mut Drawer<'_, '_>, ui: &Ui, (node, id): (&Node, Id)) {
    let Kind::Tick { is_on, by_itself, .. } = &node.kind else { return };
    if !by_itself.is_empty() || node.look.disabled_because.is_some() {
        return;
    }
    let next = !d.shown(ui, id, is_on);
    d.changed(ui, id, (is_on, next));
    d.act(node, On::Change, Value::Bool(next));
}

/// Whether the arrows of a finder stop at this line.
fn is_picked(line: &Node) -> bool {
    let look = &line.look;
    let is_clicked = |own: &Hand| own.what == Gesture::Click(Button::Left);
    let answers = matches!(line.kind, Kind::Tick { .. })
        || line.action(On::Click).is_some()
        || look.does.is_some()
        || look.hands.iter().any(is_clicked);
    answers && look.disabled_because.is_none()
}

/// The lines of a finder, each with its height.
type Lines<'d> = [(&'d Node, Id, f32)];

/// What a finder keeps while it is on the screen.
#[derive(Clone, Default)]
struct Found {
    draft: Draft,
    /// The place of the marked line among those that are picked, and whether the user went there.
    marked: usize,
    has_walked: bool,
}

/// The tools of a finder as the column they stand in.
fn tools_high<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id, width: f32) -> f32 {
    let mut height = 0.0;
    for (at, tool) in node.tools.iter().enumerate().filter(|(_, tool)| tool.kind != Kind::Nothing) {
        height += d.high(ui, tool, id.with(("tool", at)), width) + GAP;
    }
    height
}

pub(crate) fn finder_high<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    width: f32,
) -> f32 {
    let tools = tools_high(d, ui, node, id, width);
    let lines: f32 = lines(d, ui, node, id, width).iter().map(|own| own.2).sum();
    tokens::HEAD_CONTROL + GAP + tools + lines
}

fn lines<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    width: f32,
) -> Vec<(&'d Node, Id, f32)> {
    let high = |(line, id): (&'d Node, Id)| {
        let is_tick = matches!(line.kind, Kind::Tick { .. });
        (line, id, if is_tick { TICK } else { d.high(ui, line, id, width) })
    };
    children(node, id).map(high).collect()
}

pub(crate) fn finder<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let Kind::Finder { text: theirs, placeholder } = &node.kind else { return };
    let found_id = eid(id.with("found"));
    let pass = ui.ctx().cumulative_pass_nr();
    let known = ui.data(|data| data.get_temp::<Found>(found_id));
    let known = known.and_then(|mut own| own.draft.stays(pass).then_some(own));
    let is_new = known.is_none();
    let mut found =
        known.unwrap_or_else(|| Found { draft: Draft::new(theirs), ..Found::default() });
    found.draft.stays(pass);
    let before = found.draft.text.clone();
    found.draft.follow(theirs, d.answers);
    let mut is_reset = found.draft.text != before;
    let place = Rect::from_min_size(rect.min, vec2(rect.width(), tokens::HEAD_CONTROL));
    let typed = found.draft.text.clone();
    let look = (placeholder.as_str(), SearchLook::Header);
    let field = ui_widgets::within(ui, place, |ui| {
        field::search_field(ui, &mut found.draft.text, look, place.width())
    });
    if is_new {
        field.request_focus();
        field.scroll_to_me(None);
    }
    if found.draft.text != typed {
        found.draft.sent();
        d.act(node, On::Change, Value::Text(found.draft.text.clone()));
        is_reset = true;
    }
    if is_reset {
        (found.marked, found.has_walked) = (0, false);
    }
    let lines = lines(d, ui, node, id, rect.width());
    let picked: Vec<(&Node, Id)> =
        lines.iter().filter(|own| is_picked(own.0)).map(|own| (own.0, own.1)).collect();
    let has_walked = keys(d, ui, node, (&field, &mut found), &picked);
    found.marked = found.marked.min(picked.len().saturating_sub(1));
    let mut top = place.bottom() + GAP;
    for (at, tool) in node.tools.iter().enumerate().filter(|(_, tool)| tool.kind != Kind::Nothing) {
        let own = id.with(("tool", at));
        let high = d.high(ui, tool, own, rect.width());
        let place = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), high));
        d.stage.is_plain = true;
        d.draw(ui, tool, own, area(place));
        d.stage.is_plain = false;
        top = place.bottom() + GAP;
    }
    let room = rect.with_min_y(top);
    let marked = picked.get(found.marked).map(|own| own.1);
    let clicked = draw_lines(d, ui, (&lines, id), room, (marked, is_reset, has_walked));
    if clicked {
        field.request_focus();
    }
    ui.data_mut(|data| data.insert_temp(found_id, found));
}

/// The keys of the field (module doc); whether an arrow was pressed.
fn keys(
    d: &mut Drawer<'_, '_>,
    ui: &Ui,
    node: &Node,
    (field, found): (&Response, &mut Found),
    lines: &[(&Node, Id)],
) -> bool {
    if !(field.has_focus() || field.lost_focus()) {
        return false;
    }
    if ui.input(|input| input.key_pressed(Key::Escape)) {
        if found.draft.text.is_empty() {
            d.act(node, On::Leave, Value::None);
            return false;
        }
        *found = Found { draft: std::mem::take(&mut found.draft), ..Found::default() };
        found.draft.text.clear();
        found.draft.sent();
        d.act(node, On::Change, Value::Text(String::new()));
        field.request_focus();
        return false;
    }
    if ui.input(|input| input.key_pressed(Key::Enter)) {
        field.request_focus();
        match lines.get(found.marked).filter(|_| found.has_walked) {
            Some(line) if matches!(line.0.kind, Kind::Tick { .. }) => switch(d, ui, *line),
            Some((line, _)) => {
                d.clicked(ui, line);
            }
            None => {
                d.act(node, On::Submit, Value::Text(found.draft.text.clone()));
            }
        }
        return false;
    }
    let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let (is_down, is_up) = (pressed(Key::ArrowDown), pressed(Key::ArrowUp));
    if is_down {
        found.marked = (found.marked + 1).min(lines.len().saturating_sub(1));
    }
    if is_up {
        found.marked = found.marked.saturating_sub(1);
    }
    found.has_walked |= is_down || is_up;
    is_down || is_up
}

/// The lines in `room`, scrolling where it is lower than they are; whether one was clicked.
fn draw_lines<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    (lines, id): (&Lines<'d>, Id),
    room: Rect,
    (marked, is_reset, has_walked): (Option<Id>, bool, bool),
) -> bool {
    #[expect(clippy::cast_precision_loss, reason = "the lines of a list")]
    let count = lines.len() as f32;
    let height = room.height().max(LEAST.min(count) * TICK);
    let mut area = ScrollArea::vertical()
        .id_salt(eid(id.with("lines")))
        .min_scrolled_height(TICK)
        .max_height(height)
        .auto_shrink([false, true]);
    if is_reset {
        area = area.vertical_scroll_offset(0.0);
    } else if has_walked {
        let before = lines.iter().take_while(|own| Some(own.1) != marked).map(|own| own.2);
        let middle = before.sum::<f32>() - (height - TICK) * 0.5;
        area = area.vertical_scroll_offset(middle.max(0.0));
    }
    let mut is_clicked = false;
    ui_widgets::within(ui, room, |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        area.show_viewport(ui, |ui, seen| {
            let size = vec2(ui.available_width(), lines.iter().map(|own| own.2).sum());
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let mut top = 0.0;
            for (line, id, high) in lines {
                let place = Rect::from_min_size(pos2(0.0, top), vec2(size.x, *high));
                top += high;
                if seen.y_range().intersects(place.y_range()) {
                    let place = place.translate(rect.min.to_vec2());
                    is_clicked |= draw_line(d, ui, (line, *id), place, marked == Some(*id));
                }
            }
        });
    });
    is_clicked
}

/// One line of a finder; whether it was clicked.
fn draw_line<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    (line, id): (&'d Node, Id),
    rect: Rect,
    is_marked: bool,
) -> bool {
    if matches!(line.kind, Kind::Tick { .. }) {
        ui_widgets::within(ui, rect, |ui| {
            ui.add_enabled_ui(line.look.disabled_because.is_none(), |ui| {
                tick(d, ui, (line, id), rect, is_marked);
            });
        });
        let own = ui.ctx().read_response(eid(id.with("tick")));
        return own.is_some_and(|own| own.clicked());
    }
    if is_marked {
        ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, d.stage.palette.field);
    }
    d.draw(ui, line, id, area(rect));
    let is_released = ui.input(|input| input.pointer.primary_clicked());
    is_released && is_picked(line) && ui.rect_contains_pointer(rect)
}

/// The room inside the box of small words, between them, and the least a field needs beside them.
const BOX_PAD: f32 = tokens::SPACE_S;
const CHIP_GAP: f32 = tokens::SPACE_S;
const FIELD_LEAST: f32 = 80.0;
const FIELD_PAD: i8 = 4;
const CHIP: f32 = tokens::CONTROL_HEIGHT_SMALL;

/// Where each word of the box stands in `width` from its inner corner, and the field after them.
fn places(ui: &Ui, tokens: &[String], width: f32) -> (Vec<Rect>, Rect) {
    let mut at = pos2(0.0, 0.0);
    let mut all = Vec::with_capacity(tokens.len());
    for token in tokens {
        let own = chips::tag_width(ui, token).min(width);
        if at.x > 0.0 && at.x + own > width {
            at = pos2(0.0, at.y + CHIP + CHIP_GAP);
        }
        all.push(Rect::from_min_size(at, vec2(own, CHIP)));
        at.x += own + CHIP_GAP;
    }
    if at.x > 0.0 && at.x + FIELD_LEAST > width {
        at = pos2(0.0, at.y + CHIP + CHIP_GAP);
    }
    (all, Rect::from_min_max(at, pos2(width, at.y + CHIP)))
}

pub(crate) fn tokens_high(ui: &Ui, node: &Node, width: f32) -> f32 {
    let Kind::Tokens { tokens, .. } = &node.kind else { return 0.0 };
    places(ui, tokens, width - 2.0 * BOX_PAD).1.bottom() + 2.0 * BOX_PAD
}

/// The box: a click on a word's cross takes it out, Enter in the field adds what was typed and
/// keeps the keyboard there.
pub(crate) fn tokens(d: &mut Drawer<'_, '_>, ui: &mut Ui, node: &Node, id: Id, rect: Rect) {
    let Kind::Tokens { tokens, placeholder, takes_focus } = &node.kind else { return };
    let (fill, edge) = (d.stage.palette.field, Stroke::new(1.0, d.stage.palette.line_strong));
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, edge, StrokeKind::Inside);
    let inner = rect.shrink(BOX_PAD);
    let (all, slot) = places(ui, tokens, inner.width());
    let offset = inner.min.to_vec2();
    for (token, place) in tokens.iter().zip(all) {
        let chip = ui_widgets::within(ui, place.translate(offset), |ui| {
            chips::tag_chip(ui, token, chips::TagGround::Field)
        });
        if chip.remove.clicked() {
            d.act(node, On::Remove, Value::Text(token.clone()));
        }
    }
    let typed_id = eid(id.with("typed"));
    let mut typed = ui.data(|data| data.get_temp::<String>(typed_id)).unwrap_or_default();
    let field = ui_widgets::within(ui, slot.translate(offset), |ui| {
        box_field(ui, (eid(id.with("field")), placeholder), &mut typed)
    });
    // Asked in the pass before too, it has had the keyboard already.
    let (asked, pass) = (eid(id.with("asked")), ui.ctx().cumulative_pass_nr());
    let before = ui.data(|data| data.get_temp::<u64>(asked));
    if *takes_focus {
        if before.is_none_or(|last| last + 1 < pass) {
            field.request_focus();
        }
        ui.data_mut(|data| data.insert_temp(asked, pass));
    }
    // `lost_focus` says so for two passes; the add-on hears of it once.
    let (held_id, has_focus) = (eid(id.with("held")), field.has_focus());
    let was_held = ui.data(|data| data.get_temp::<bool>(held_id)).unwrap_or(false);
    ui.data_mut(|data| data.insert_temp(held_id, has_focus));
    let is_entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    if is_entered && !typed.trim().is_empty() {
        d.act(node, On::Submit, Value::Text(std::mem::take(&mut typed)));
        field.request_focus();
    } else if was_held && !has_focus {
        d.act(node, On::Leave, Value::None);
    }
    ui.data_mut(|data| data.insert_temp(typed_id, typed));
}

/// The frameless field in the box, as high as the words beside it.
fn box_field(ui: &mut Ui, (id, placeholder): (egui::Id, &str), typed: &mut String) -> Response {
    let size = ui.available_size();
    ui.spacing_mut().interact_size.y = CHIP;
    // egui paints the hint in the weak text colour: every hint is the dim text.
    ui.visuals_mut().weak_text_color = Some(ui_theme::theme::palette(ui.ctx()).text_faint);
    let margin = egui::Margin::symmetric(FIELD_PAD, 0);
    let response = ui.add(
        egui::TextEdit::singleline(typed)
            .id(id)
            .hint_text(placeholder)
            .font(TypeRole::Body.font())
            .frame(egui::Frame::new().inner_margin(margin))
            .align(Align2::LEFT_CENTER)
            .min_size(size)
            .desired_width(size.x),
    );
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(placeholder));
    response
}
