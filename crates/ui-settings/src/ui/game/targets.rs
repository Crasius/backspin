//! A game page's targets: one card whose head names the columns, "What makes a clip | Condition |
//! Before | After | On", and one 52 px row per target the game has (`crate::logic::rules`, The
//! rows): the kinds the game declares, in the order it declares them; the bookmark only marks and
//! has no row. A row shows its label and hint, a streak's condition, its seconds before and after
//! in number boxes, and its switch. The columns are
//! `grid-template-columns: 1fr 232px 64px 64px 40px`, 16 apart; on a card narrower than [`WIDE`]
//! the Condition column goes and a condition moves under the label and its hint, [`UNDER_GAP`]
//! below them, in a row that much higher (UL-12).
//!
//! Only a streak has a condition: the tiers its kind declares where the game reports rounds, and
//! for every other game the least count of one fight as a number the user steps or types, since a
//! fight has no top tier. Every other row leaves the column empty.
//!
//! A target whose every source is off (a kind only the match report states, while its switch is
//! off) reads muted, its hint "Needs {source}" in place of its own
//! (`crate::logic::integrations::sources`, A target nothing fires); its controls still work.
//!
//! The card names no kind: labels, hints, tier words and the conditions come from the game's
//! declarations, which the rows carry. Every change edits the game's own rules: the settings
//! keep what differs from the values the game ships with, one sparse choice per changed value,
//! and a value set back to the shipped one leaves none (`AutoClipSettings::edit`).

use bsp_i18n::t;
use bsp_model::game::GameId;
use bsp_model::time::TimeSpan;
use egui::accesskit::Role;
use egui::{Id, Rect, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::toggles;

use crate::logic::fields::Field;
use crate::logic::lists;
use crate::logic::rules::{self, Condition, Row};
use crate::page::SettingsPage;
use crate::save::When;
use crate::ui::card::{self, Card, Words};
use crate::ui::{bind, controls};

/// A target's row: a settings row (52 high).
pub(crate) const ROW: f32 = tokens::SETTINGS_ROW;
const CONDITION: f32 = 232.0;
const SECONDS: f32 = 88.0;
const ON: f32 = 40.0;
const GAP: f32 = tokens::SPACE_L;
const PAD: f32 = tokens::SPACE_L;
/// The narrowest card that keeps the Condition column (our own number: the label's room).
const WIDE: f32 = 640.0;
/// Between a target's words and the condition under them on a narrower card (our own number).
const UNDER_GAP: f32 = tokens::SPACE_XS;

/// The columns' left edges in a card of `width`: label, condition, before, after, on.
fn columns(left: f32, width: f32, wide: bool) -> [f32; 5] {
    let right = left + width - PAD;
    let on = right - ON;
    let after = on - GAP - SECONDS;
    let before = after - GAP - SECONDS;
    let condition = if wide { before - GAP - CONDITION } else { before };
    [left + PAD, condition, before, after, on]
}

/// The group "Clip targets" of `game` (module doc).
pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage, game: &GameId, now: f64) {
    let width = ui.available_width();
    let wide = width >= WIDE;
    let _title = ui_widgets::layout::panel::group_title(ui, t!("group.targets"));
    let table = rules::table(&page.draft.auto_clips, game);
    // The rows own their words, so the page is free to change while they are drawn.
    let rows = rules::rows(&table, rules::has_rounds(game));
    let needs: Vec<Option<String>> = rows.iter().map(|row| needs(page, game, row.id)).collect();
    card::card(ui, None, |ui, card| {
        let columns = head(ui, wide);
        for (row, needs) in rows.iter().zip(needs) {
            target(ui, page, card, (game, row, needs.as_deref()), (wide, columns), now);
        }
    });
}

/// "Needs Riot match data" for the target of kind `id` while every source of it is off (module
/// doc).
fn needs(page: &SettingsPage, game: &GameId, id: &str) -> Option<String> {
    let def = bsp_model::event::find(rules::events(game), id)?;
    let source = page.texts.game(game)?.sources.needs(def)?;
    Some(t!("targets.needs", source))
}

/// The head row naming the columns; the label nodes of Before, After and On, which name a
/// target's controls with the target's label.
fn head(ui: &mut Ui, wide: bool) -> [Id; 3] {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), card::HEAD), Sense::hover());
    let corners = egui::CornerRadius {
        nw: tokens::RADIUS_MEDIUM - 1,
        ne: tokens::RADIUS_MEDIUM - 1,
        sw: 0,
        se: 0,
    };
    ui.painter().rect_filled(rect, corners, palette.panel_head);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, palette.line_soft));
    let [label, condition, before, after, on] = columns(rect.left(), rect.width(), wide);
    let mut names = vec![(label, t!("group.targets_head"), "label", false)];
    if wide {
        names.push((condition, t!("targets.condition"), "condition", false));
    }
    let [before_id, after_id, on_id] = ["before", "after", "on"];
    names.extend([
        (before, t!("targets.before"), before_id, true),
        (after, t!("targets.after"), after_id, true),
        (on, t!("status.on"), on_id, false),
    ]);
    let middle = rect.top() + (card::HEAD - 1.0) / 2.0;
    let id_of = |column: &str| ui.make_persistent_id(("ui-settings targets head", column));
    for (left, words, column, centred) in names {
        let id = id_of(column);
        let galley =
            text::line(ui, words, TypeRole::Small.font(), palette.text_secondary, f32::INFINITY);
        let x = if centred { left + (SECONDS - galley.size().x) / 2.0 } else { left };
        let cell = Rect::from_min_size(pos2(x, middle - galley.size().y / 2.0), galley.size());
        let response = ui.interact(cell, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
        ui.painter().galley(cell.min, galley, palette.text_secondary);
    }
    [before_id, after_id, on_id].map(id_of)
}

/// A condition's place in `row`: in the Condition column that starts at `column`, or, on a card
/// without that column, at the row's foot under the words.
fn condition_rect(row: Rect, column: Option<f32>) -> Rect {
    let height = tokens::ROW_CONTROL;
    let min = match column {
        Some(left) => pos2(left, row.center().y - height / 2.0),
        None => pos2(row.left(), row.bottom() - height),
    };
    Rect::from_min_size(min, vec2(CONDITION, height))
}

/// A condition's control; what the user changed.
fn condition_control(ui: &mut Ui, condition: &Condition) -> Option<Change> {
    match condition {
        Condition::Tiers(tiers) => {
            controls::tiers(ui, tiers).map(|(tier, on)| Change::Tier(tier, on))
        }
        Condition::Least { count, name, signs } => {
            let mut count = *count;
            let names = (name.as_str(), (signs.0.as_str(), signs.1.as_str()));
            controls::least_count(ui, &mut count, names).then_some(Change::Least(count))
        }
    }
}

/// One target's row (module doc).
fn target(
    ui: &mut Ui,
    page: &mut SettingsPage,
    card: &mut Card,
    (game, target, needs): (&GameId, &Row, Option<&str>),
    (wide, [before_head, after_head, on_head]): (bool, [Id; 3]),
    now: f64,
) {
    let name = target.label;
    let condition = target.condition.as_ref();
    // The room at the row's foot of a condition that stands under the words.
    let foot = match condition {
        Some(_) if !wide => tokens::ROW_CONTROL + UNDER_GAP,
        _ => 0.0,
    };
    let mut on = target.on;
    let before = lists::roll_choices(&lists::BEFORE, target.before);
    let after = lists::roll_choices(&lists::AFTER, target.after);
    let hint = needs.or(target.hint.as_deref());
    let words = Words { foot, is_muted: needs.is_some(), ..Words::new(name, hint) };
    let field = Field::Target(target.id);
    let mut changed: Option<(Field, Change)> = None;
    // A control is named by the row's label and its column's head: "Kill On", "Kill Before".
    card.row(ui, words, ROW + foot, |ui, row_label| {
        let row = ui.max_rect();
        // The words' part of the row: the controls beside them are centred on it.
        let beside = row.with_max_y(row.bottom() - foot);
        let [_, condition_x, before_x, after_x, on_x] =
            columns(row.left() - PAD, row.width() + 2.0 * PAD, wide);
        let middle = beside.center().y;
        let cell = |x: f32, width: f32, height: f32| {
            Rect::from_min_size(pos2(x, middle - height / 2.0), vec2(width, height))
        };
        let place = |ui: &mut Ui, rect: Rect, add: &mut dyn FnMut(&mut Ui)| {
            // From the cell's left edge: the tiers start at the column (`justify-self: start`).
            // Salted with the row's kind, so a row's controls have ids of their own. A tier is
            // named by its words alone ("2K"), which is one name per page while a game declares
            // one streak, as every registered game does.
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            let builder = UiBuilder::new().max_rect(rect).layout(layout).id_salt(target.id);
            let mut child = ui.new_child(builder);
            add(&mut child);
        };
        place(ui, cell(on_x, ON, tokens::SWITCH.y), &mut |ui| {
            if toggles::switch(ui, &mut on, name)
                .labelled_by(row_label)
                .labelled_by(on_head)
                .changed()
            {
                changed = Some((field, Change::On(on)));
            }
        });
        place(ui, cell(after_x, SECONDS, tokens::ROW_CONTROL), &mut |ui| {
            if let Some(at) = controls::seconds(ui, &after, (name, [row_label, after_head])) {
                changed = Some((field, Change::After(lists::AFTER[at])));
            }
        });
        place(ui, cell(before_x, SECONDS, tokens::ROW_CONTROL), &mut |ui| {
            if let Some(at) = controls::seconds(ui, &before, (name, [row_label, before_head])) {
                changed = Some((field, Change::Before(lists::BEFORE[at])));
            }
        });
        if let Some(condition) = condition {
            let rect = condition_rect(row, wide.then_some(condition_x));
            place(ui, rect, &mut |ui| {
                if let Some(change) = condition_control(ui, condition) {
                    changed = Some((Field::Condition(target.id), change));
                }
            });
        }
        // The label's room ends at the first column of controls.
        let first = if wide { condition_x } else { before_x };
        ui.advance_cursor_after_rect(Rect::from_min_max(pos2(first, row.top()), row.max));
    });
    let Some((field, change)) = changed else {
        bind::message(ui, page, card, field, now);
        return;
    };
    rules::edit(&mut page.draft.auto_clips, game, |table| {
        // The row comes from this table, so its kind has a target there.
        let Some(target) = table.target_mut(target.id) else { return };
        match (change, target.streak.as_mut()) {
            (Change::On(on), _) => target.enabled = on,
            (Change::Before(span), _) => target.pre_roll = span,
            (Change::After(span), _) => target.post_roll = span,
            (Change::Tier(tier, on), Some(streak)) => streak.set_tier(tier, on),
            (Change::Least(count), Some(streak)) => streak.least = count,
            (Change::Tier(..) | Change::Least(_), None) => {}
        }
    });
    page.commit(field, When::Now, now);
}

/// What a target's row changed: the switch, the span picked before or after the event, a tier
/// with whether it is on now, a streak's least count.
enum Change {
    On(bool),
    Before(TimeSpan),
    After(TimeSpan),
    Tier(u32, bool),
    Least(u32),
}
