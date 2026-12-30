//! The pages' controls bound to values: the dropdown (`.dd`, a row's 170 on every page) over a list
//! of [`Choices`], a target's seconds (a dropdown in its table cell over a list of seconds: a
//! choice of values is a dropdown everywhere), segments, a streak target's tiers and its least
//! count, a status (dot and words), a usage or level bar (the dropdowns' column wide: the 6 px bar
//! over a 12 px caption) and the button (`.bt`). Each control names itself, and the row's label
//! names it instead (`labelled_by`, which takes the place of the control's own name), with its
//! column's head where a row holds several (a target's "Kill On"); the microphone's meter keeps its
//! own name, which says more than its row. A list's control returns the index the user picked.
//!
//! [`wrapped`] lays out the pages' text over several lines: details, messages, paragraphs and log
//! entries, through `ui_theme::text`'s galley cache (UR-01, UR-02) with a browser's baseline.

use std::sync::Arc;

use bsp_i18n::t;
use bsp_model::settings::LEAST_COUNT;
use egui::accesskit::Role;
use egui::{Align, Color32, FontId, Galley, Id, Rect, Response, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::menu::{self, Entry};
use ui_widgets::controls::{dropdown, number, slider, tabs, toggles};
use ui_widgets::focus;
use ui_widgets::layout::column;

use crate::logic::lists::Choices;
use crate::logic::rules::Tier;

/// The gap between a bar and its caption.
const BAR_GAP: f32 = 5.0;

/// `text` in `font` and `color`, wrapped at `width`; allocates only for a text not laid out in
/// the last two passes.
pub(crate) fn wrapped(
    ui: &Ui,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) -> Arc<Galley> {
    text::wrapped(ui, text, (font, color), (width.max(1.0), usize::MAX, Align::LEFT))
}

/// A dropdown `width` wide showing `choices.current`, named `name`; the entry picked.
pub(crate) fn dropdown(
    ui: &mut Ui,
    choices: &Choices,
    (name, label): (&str, Id),
    width: f32,
) -> Option<usize> {
    let response = dropdown::panel_dropdown(ui, &choices.current, name, width).labelled_by(label);
    list(ui, &response, choices)
}

/// The list of `choices` below `owner`, opened by a click on it and closed by the next: one
/// checked entry per value.
fn list(ui: &Ui, owner: &Response, choices: &Choices) -> Option<usize> {
    if owner.clicked() {
        menu::toggle_below(ui, owner);
    }
    if !menu::is_open(ui, owner) {
        return None;
    }
    // Built only while the menu stands open.
    let entries: Vec<Entry<'_>> = choices
        .entries
        .iter()
        .enumerate()
        .map(|(index, (words, mark))| {
            let entry = Entry::check(words, choices.selected == Some(index));
            if mark.is_empty() { entry } else { entry.shortcut(mark) }
        })
        .collect();
    menu::context_menu(ui, owner, entries).filter(|index| choices.selected != Some(*index))
}

/// A target's seconds (module doc): a dropdown as wide as its table cell that opens the list of
/// `choices`, named by `labels` (the target's row and its column), `name` while they are not
/// drawn.
pub(crate) fn seconds(
    ui: &mut Ui,
    choices: &Choices,
    (name, labels): (&str, [Id; 2]),
) -> Option<usize> {
    let width = ui.available_width();
    let response = dropdown::panel_dropdown(ui, &choices.current, name, width);
    let response = labels.into_iter().fold(response, Response::labelled_by);
    list(ui, &response, choices)
}

/// A switch named `name`; true when the user flipped it.
pub(crate) fn switch(ui: &mut Ui, on: &mut bool, (name, label): (&str, Id)) -> bool {
    toggles::switch(ui, on, name).labelled_by(label).changed()
}

/// One of `labels` as the row's segments; `selected` past the end selects none. The index the user
/// chose.
pub(crate) fn segments(ui: &mut Ui, labels: &[&str], selected: usize) -> Option<usize> {
    let mut index = selected;
    (tabs::segmented(ui, tabs::Segments::Row, labels, &mut index) && index != selected)
        .then_some(index)
}

/// A streak target's tiers (`logic::rules::Tier`), each on or off on its own; the count of the
/// tier that flipped and whether it is on now.
pub(crate) fn tiers(ui: &mut Ui, tiers: &[Tier]) -> Option<(u32, bool)> {
    let labels: Vec<&str> = tiers.iter().map(|tier| tier.label.as_str()).collect();
    let mut on: Vec<bool> = tiers.iter().map(|tier| tier.on).collect();
    if !tabs::segmented_multi(ui, &labels, &mut on) {
        return None;
    }
    let flipped = tiers.iter().zip(&on).find(|(tier, now)| tier.on != **now)?;
    Some((flipped.0.count, *flipped.1))
}

/// The width of [`least_count`]: a settings row's stepper.
pub(crate) const LEAST_COUNT_WIDTH: f32 = tokens::ROW_STEPPER_WIDTH;

/// A streak target's least count, within `LEAST_COUNT`: a number the user steps or types
/// (`ui_widgets::controls::number`), named `name` with the minus and plus buttons `signs`; true
/// when it changed.
pub(crate) fn least_count(
    ui: &mut Ui,
    count: &mut u32,
    (name, signs): (&str, (&str, &str)),
) -> bool {
    number::count(ui, count, LEAST_COUNT, (name, signs), LEAST_COUNT_WIDTH)
}

/// A status: the 7 px dot of `color` and 13 px words, 7 apart (`st`).
pub(crate) fn status(ui: &mut Ui, words: &str, color: Color32) -> Response {
    let palette = theme::palette(ui.ctx());
    let galley = text::line(ui, words, TypeRole::Body.font(), palette.text_strong, f32::INFINITY);
    let gap = tokens::STATUS_DOT;
    let size = vec2(tokens::STATUS_DOT + gap + galley.size().x, galley.size().y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    let center = pos2(rect.left() + tokens::STATUS_DOT / 2.0, rect.center().y);
    super::card::dot(ui, center, color);
    let at = pos2(rect.left() + tokens::STATUS_DOT + gap, rect.top());
    ui.painter().galley(at, galley, palette.text_strong);
    response
}

/// A bar filled to `fraction` over its 12 px `caption` (a label node), as wide as the card's
/// dropdowns so it starts on their column's edge, named `name`.
pub(crate) fn bar(ui: &mut Ui, fraction: f32, caption: &str, name: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let width = column::width(ui.ctx(), column::Kind::Dropdown, tokens::PANEL_DROPDOWN_WIDTH);
    // The caption's line is `line-height: normal` (`.mu`).
    let caption_height = text::normal_line_height(ui.ctx(), &TypeRole::Small.font());
    let height = 6.0 + BAR_GAP + caption_height;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    // The bar at the top, whatever the row's layout.
    let layout = egui::Layout::top_down(egui::Align::Min);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    let response = slider::level_bar(&mut child, fraction, width, name);
    let galley = text::line(ui, caption, TypeRole::Small.font(), palette.text_secondary, width);
    let at = pos2(rect.left(), rect.top() + 6.0 + BAR_GAP);
    let words = ui.interact(
        Rect::from_min_size(at, galley.size()),
        response.id.with("caption"),
        Sense::hover(),
    );
    words.widget_info(|| WidgetInfo::labeled(Role::Label, true, caption));
    ui.painter().galley(at, galley, palette.text_secondary);
    response
}

/// The button (`.bt`) saying `words`, named `name` when the words alone are not unique ("Open"
/// twice on General).
pub(crate) fn button(ui: &mut Ui, words: &str, name: &str) -> bool {
    Button::secondary(words).named(name).show(ui).clicked()
}

/// A slider over `steps` showing its value through `format`, named `name`; the new value and
/// whether the drag ended.
pub(crate) fn slider(
    ui: &mut Ui,
    current: u32,
    steps: crate::logic::limits::Steps,
    (name, label): (&str, Id),
    format: fn(u32) -> String,
) -> Option<(u32, bool)> {
    let (range, step) = steps.slider();
    let mut value = ui_theme::narrow(f64::from(current));
    let response =
        slider::slider(ui, &mut value, (range, step), name, |shown| format(steps.round(shown)))
            .labelled_by(label);
    let picked = if response.changed() { steps.snap(value) } else { current };
    let ended = response.drag_stopped();
    (picked != current || ended).then_some((picked, ended))
}

/// `words` in a control's place, for a value the row shows but does not set, labelled by
/// `label`.
pub(crate) fn value(ui: &mut Ui, words: &str, label: Id) -> Response {
    let palette = theme::palette(ui.ctx());
    let galley = text::line(ui, words, TypeRole::Body.font(), palette.text_strong, f32::INFINITY);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(rect.min, galley, palette.text_strong);
    response.labelled_by(label)
}

/// `words` at `at` as a label node (a control's visible name outside a row); its id, for
/// `labelled_by`. `salt` keeps two such labels apart.
pub(crate) fn words(
    ui: &Ui,
    (salt, words): (&str, &str),
    at: egui::Pos2,
    (font, color): (egui::FontId, Color32),
) -> Id {
    let galley = text::line(ui, words, font, color, f32::INFINITY);
    let rect = Rect::from_min_size(at, galley.size());
    let id = ui.make_persistent_id(("ui-settings words", salt));
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(at, galley, color);
    id
}

/// The colour of a quiet status dot (`#55555c`).
pub(crate) fn quiet_dot(ui: &Ui) -> Color32 {
    theme::palette(ui.ctx()).on_inverse_faint
}

/// The icon of a chevron leading to a page (the gallery's tiles).
pub(crate) const CHEVRON: icons::Icon = icons::CARET_RIGHT;

/// The way back to the page `to`: a left chevron and `to`, 6 apart, at the left of the head row
/// `rect`, named "Back to `to`"; its response. `salt` keeps two ways back apart.
pub(crate) fn back_link(ui: &Ui, rect: Rect, to: &str, salt: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let galley = text::line(ui, to, TypeRole::Field.font(), palette.text_secondary, rect.width());
    let high = galley.size().y.max(tokens::ICON);
    let back = Rect::from_min_size(
        pos2(rect.left(), rect.center().y - high / 2.0),
        vec2(tokens::ICON + 6.0 + galley.size().x, high),
    );
    let response = ui.interact(back, ui.make_persistent_id(salt), Sense::click());
    response
        .widget_info(|| WidgetInfo::labeled(Role::Link, true, t!("button.back_to", place = to)));
    let ink = if response.hovered() { palette.text_primary } else { palette.text_secondary };
    let center = pos2(back.left() + tokens::ICON / 2.0, back.center().y);
    ui_widgets::glyph::paint(ui, icons::CARET_LEFT, center, tokens::ICON, ink);
    let at = pos2(back.left() + tokens::ICON + 6.0, back.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
    focus::ring_control(ui, &response, back.expand(2.0));
    response
}
