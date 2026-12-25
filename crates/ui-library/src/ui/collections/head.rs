//! The picked collection's head over the wall: the title row and the rule line, and the
//! collection's empty state.
//!
//! - **Title row**: the parents muted ("Highlights /"), the name, its count, all three on the
//!   name's baseline, with the page head's side padding; at the right the switch "Include
//!   sub-collections" for a collection with sub-collections (kept per collection, on by default)
//!   and the collection's menu (Rename, New sub-collection, Delete).
//! - **Rule line**: a funnel, then the rules as one sentence ("Clips from Counter-Strike 2 with
//!   an ace in the last 90 days"), each value a button that opens its rule (`super::rule`); at
//!   the right "and 1 added by hand" and "+ Rule". A collection without rules reads "Only clips
//!   you add". A sentence wider than the line ends in "…" and says itself under the pointer.
//!
//! The wall keeps its day groups under the head (a long collection still reads by date, and the
//! wall stays one component).

use bsp_i18n::t;
use bsp_model::collection::{Collection, CollectionId};
use bsp_model::game::GameId;
use egui::accesskit::Role;
use egui::{Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::controls::{menu, toggles};
use ui_widgets::feedback::states::{self, Ways};
use ui_widgets::{focus, glyph};

use super::rule::Open;
use crate::logic::collections::rules::{self as words, Rule, Words};
use crate::logic::filter::Field;
use crate::ui::{PAGE_PADDING, Page, View};

/// The title row's and the rule line's heights and the room under the line (the title centred
/// 36 below the wall's top, the line from 68 to 108).
const TITLE: f32 = 64.0;
const LINE: f32 = 40.0;
const BELOW: f32 = tokens::SPACE_S;
/// The head's height over the wall while a collection is picked.
pub const HEAD_HEIGHT: f32 = TITLE + LINE + BELOW;
/// Between a rule's lead and its value, and between parts.
const WORD_GAP: f32 = tokens::SPACE_XS + 2.0;
const PART_GAP: f32 = tokens::SPACE_S;

/// Draws the head of the picked collection into `rect`.
pub(in crate::ui) fn show(ui: &mut Ui, rect: Rect, page: &mut Page<'_>, view: &mut View<'_>) {
    let Some(id) = page.filter.collection else {
        return;
    };
    let palette = theme::palette(ui.ctx());
    let inner = rect.shrink2(vec2(PAGE_PADDING, 0.0));
    let title = Rect::from_min_size(inner.min, vec2(inner.width(), TITLE));
    let line = Rect::from_min_size(pos2(inner.left(), title.bottom()), vec2(inner.width(), LINE));
    title_row(ui, title, page, view, id, &palette);
    rule_line(ui, line, page, id, &palette);
}

fn title_row(
    ui: &mut Ui,
    rect: Rect,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    id: CollectionId,
    palette: &Palette,
) {
    let collections = page.shelf.collections();
    let Some(held) = collections.get(id) else {
        return;
    };
    let middle = rect.center().y + 4.0;
    let mut parents: Vec<&str> = collections.ancestors(id).map(Collection::name).collect();
    parents.reverse();
    let parents =
        if parents.is_empty() { String::new() } else { format!("{} /", parents.join(" / ")) };
    let has_subs = collections.children(Some(id)).next().is_some();
    let count = crate::logic::words::clips(page.derived.order().len());
    let name = held.name().to_owned();
    let mut x = rect.left();
    let room_right = rect.right() - if has_subs { 260.0 } else { 48.0 };
    // The three stand on the name's baseline, the name centred on the row.
    let name_galley =
        text::line(ui, &name, TypeRole::Title.font(), palette.text_strong, f32::INFINITY);
    let baseline = middle - name_galley.size().y / 2.0 + text::baseline(&name_galley);
    for (words, role, ink) in [
        (parents.as_str(), TypeRole::Heading, palette.text_secondary),
        (name.as_str(), TypeRole::Title, palette.text_strong),
        (count.as_str(), TypeRole::Body, palette.text_secondary),
    ] {
        if words.is_empty() {
            continue;
        }
        let galley = text::line(ui, words, role.font(), ink, (room_right - x).max(0.0));
        let width = galley.size().x;
        let top = baseline - text::baseline(&galley);
        ui.painter().galley(pos2(x, top), galley, ink);
        x += width + tokens::SPACE_M;
    }
    let size = vec2(tokens::HEAD_CONTROL, tokens::HEAD_CONTROL);
    let more = Rect::from_center_size(pos2(rect.right() - size.x / 2.0, middle), size);
    let more = ui_widgets::within(ui, more, |ui| {
        Button::icon(icons::DOTS_THREE, t!("collections.actions")).head().show(ui)
    });
    if more.clicked() {
        menu::toggle_below(ui, &more);
    }
    let entries = [
        menu::Entry::item(t!("collections.rename")).shortcut("F2"),
        menu::Entry::item(t!("collections.new_sub")).shortcut("Ctrl+Shift+N"),
        menu::Entry::item(t!("collections.delete")).shortcut("Del").danger(),
    ];
    let now = ui.input(|input| input.time);
    match menu::context_menu(ui, &more, &entries) {
        Some(0) => {
            page.state.collections.is_closed = false;
            page.state.collections.rail.rename(id, &name);
        }
        Some(1) => super::create_and_rename(page, view, now, Some(id)),
        Some(_) => page.state.collections.deleting = Some(id),
        None => {}
    }
    if has_subs {
        switch(ui, (rect, more.rect.left(), middle), page, id, palette);
    }
}

/// "Include sub-collections" and its switch, ending before `right`.
fn switch(
    ui: &mut Ui,
    (rect, right, middle): (Rect, f32, f32),
    page: &mut Page<'_>,
    id: CollectionId,
    palette: &Palette,
) {
    let label = t!("collections.with_subs");
    let size = tokens::SWITCH;
    let place = Rect::from_center_size(pos2(right - tokens::SPACE_M - size.x / 2.0, middle), size);
    let mut is_on = page.state.collections.with_subs(id);
    let response = ui_widgets::within(ui, place, |ui| toggles::switch(ui, &mut is_on, label));
    let words = text::line(ui, label, TypeRole::Body.font(), palette.text_primary, rect.width());
    let at = pos2(place.left() - tokens::SPACE_S - words.size().x, middle - words.size().y / 2.0);
    ui.painter().galley(at, words, palette.text_primary);
    if response.changed() {
        let held = &mut page.state.collections.without_subs;
        held.retain(|held| *held != id);
        if !is_on {
            held.push(id);
        }
        page.derive();
    }
}

/// The rule line (module doc).
fn rule_line(ui: &mut Ui, rect: Rect, page: &mut Page<'_>, id: CollectionId, palette: &Palette) {
    ui.painter().rect(
        rect,
        tokens::RADIUS_CONTROL,
        palette.panel,
        Stroke::new(1.0, palette.line),
        StrokeKind::Inside,
    );
    let middle = rect.center().y;
    let left = rect.left() + tokens::SPACE_M;
    glyph::paint(ui, icons::FUNNEL_SIMPLE, pos2(left + 7.0, middle), 14.0, palette.text_secondary);
    let filter = page.shelf.collections().get(id).and_then(|held| held.filter().cloned());
    let can_change = page.shelf.can_change();
    let right = right_end(ui, rect, page, (id, filter.is_some()), palette);
    let mut x = left + 14.0 + tokens::SPACE_S;
    let Some(filter) = filter else {
        let galley = text::line(
            ui,
            t!("collections.only_by_hand"),
            TypeRole::Body.font(),
            palette.text_secondary,
            right - x,
        );
        ui.painter().galley(
            pos2(x, middle - galley.size().y / 2.0),
            galley,
            palette.text_secondary,
        );
        return;
    };
    let game_names = |game: &GameId| page.derived.choices().0.game_name(game).map(str::to_owned);
    let kinds = page.shelf.index.kinds().to_vec();
    let words_of = Words { game_name: &game_names, kinds: &kinds };
    let parts: Vec<(Rule, String)> = words::parts(&filter)
        .into_iter()
        .map(|rule| (rule, words::value(&filter, rule, &words_of)))
        .collect();
    let sentence = sentence(&parts);
    x = word(ui, (x, middle), t!("rule.clips"), palette.text_secondary) + WORD_GAP;
    let mut opened = None;
    for (rule, value) in &parts {
        let lead = text::line(
            ui,
            rule.lead(),
            TypeRole::Body.font(),
            palette.text_secondary,
            f32::INFINITY,
        );
        let shown =
            text::line(ui, value, TypeRole::Control.font(), palette.text_strong, f32::INFINITY);
        if x + lead.size().x + WORD_GAP + shown.size().x + 12.0 > right {
            let cut = Rect::from_min_max(pos2(x, rect.top()), pos2(right, rect.bottom()));
            word(ui, (x, middle), "\u{2026}", palette.text_secondary);
            let cut_id = egui::Id::unique("collections rule line rest");
            ui.interact(cut, cut_id, Sense::hover()).on_hover_text(&sentence);
            break;
        }
        x = word(ui, (x, middle), rule.lead(), palette.text_secondary) + WORD_GAP;
        let response = value_button(ui, (x, rect), (*rule, value), can_change, palette);
        x = response.rect.right() + PART_GAP;
        if response.clicked() {
            opened = Some((*rule, response.rect));
        }
    }
    if let Some((rule, anchor)) = opened {
        page.state.collections.rule = Some(Open::editing(id, rule, anchor));
    }
}

/// The rule line's right end, drawn first: "+ Rule" and, for a collection with rules, "and 1
/// added by hand"; where the sentence must end.
fn right_end(
    ui: &mut Ui,
    rect: Rect,
    page: &mut Page<'_>,
    (id, has_rules): (CollectionId, bool),
    palette: &Palette,
) -> f32 {
    let label = t!("collections.add_rule");
    // The button's room, wider where the language's word asks for more.
    let room = buttons::width_of(ui, label, true).max(68.0);
    let add = Rect::from_min_max(
        pos2(rect.right() - 4.0 - room, rect.top() + 4.0),
        pos2(rect.right() - 4.0, rect.bottom() - 4.0),
    );
    let can_change = page.shelf.can_change();
    let add_response = ui_widgets::within(ui, add, |ui| {
        ui.add_enabled_ui(can_change, |ui| Button::subtle(label).with_icon(icons::PLUS).show(ui))
            .inner
    });
    if add_response.clicked() {
        page.state.collections.rule = Some(Open::adding(id, add_response.rect));
    }
    let mut right = add_response.rect.left() - PART_GAP;
    let by_hand = page.shelf.index.by_hand(id);
    if has_rules && by_hand > 0 {
        let hand = t!("collections.by_hand", count = by_hand);
        let galley = text::line(ui, &hand, TypeRole::Body.font(), palette.text_secondary, 220.0);
        right -= galley.size().x;
        let at = pos2(right, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, palette.text_secondary);
        right -= PART_GAP;
    }
    right
}

/// "Clips from Counter-Strike 2 with an ace": the whole sentence, for the tooltip of a cut line.
fn sentence(parts: &[(Rule, String)]) -> String {
    let words = parts.iter().map(|(rule, value)| format!("{} {value}", rule.lead()));
    std::iter::once(t!("rule.clips").to_owned()).chain(words).collect::<Vec<_>>().join(" ")
}

/// Paints `words` at `x` on `middle`; where they end.
fn word(ui: &Ui, (x, middle): (f32, f32), words: &str, ink: egui::Color32) -> f32 {
    let galley = text::line(ui, words, TypeRole::Body.font(), ink, f32::INFINITY);
    let width = galley.size().x;
    ui.painter().galley(pos2(x, middle - galley.size().y / 2.0), galley, ink);
    x + width
}

/// A rule's value as a button: strong words with a dotted line under them.
fn value_button(
    ui: &Ui,
    (x, line): (f32, Rect),
    (rule, value): (Rule, &str),
    can_change: bool,
    palette: &Palette,
) -> Response {
    let galley =
        text::line(ui, value, TypeRole::Control.font(), palette.text_strong, f32::INFINITY);
    let size = galley.size() + vec2(2.0 * 4.0, 8.0);
    let rect = Rect::from_min_size(pos2(x - 4.0, line.center().y - size.y / 2.0), size);
    let sense = if can_change { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, egui::Id::unique(("collections rule value", rule)), sense);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, can_change, rule.name());
        info.current_text_value = Some(value.to_owned());
        info
    });
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, palette.hover);
    }
    let at = pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0);
    let underline = at.y + galley.size().y + 1.0;
    ui.painter().galley(at, galley, palette.text_strong);
    let dash = Stroke::new(1.0, palette.text_secondary);
    let dashes = egui::Shape::dashed_line(
        &[pos2(rect.left() + 4.0, underline), pos2(rect.right() - 4.0, underline)],
        dash,
        2.0,
        2.0,
    );
    ui.painter().extend(dashes);
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    let tip = t!("collections.change_rule", rule = rule.name());
    response.on_hover_text(tip)
}

/// The picked collection with no clip: its title, how clips get in, and the way back to all clips.
/// `true` when it drew; the grid's other states draw otherwise.
pub(in crate::ui) fn empty_state(ui: &mut Ui, page: &mut Page<'_>) -> bool {
    let Some(id) = page.filter.collection else {
        return false;
    };
    let only_collection =
        page.filter.fields().eq([Field::Collection]) && !page.filter.is_searching();
    let Some(held) = page.shelf.collections().get(id).filter(|_| only_collection) else {
        return false;
    };
    let name = held.name().to_owned();
    let title = t!("collections.empty.title", name = &name);
    let detail = t!("collections.empty.detail", name);
    let way = Ways::one(t!("collections.empty.way"));
    if states::empty(ui, icons::STACK, (&title, &detail), way).is_some() {
        page.filter.drop_field(Field::Collection);
    }
    true
}
