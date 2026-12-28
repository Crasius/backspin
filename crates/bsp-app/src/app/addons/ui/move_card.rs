//! The card at the top of a storage add-on's page (`super::page`), drawn by the host, so every
//! add-on with the `target` capability has it without code of its own:
//!
//! - **What is there** (`super::storage`): the clips and their size, and "Move clips…", which opens
//!   the window (`super::move_window`). It is there as soon as the place holds a clip a move takes,
//!   also with no other place on. An add-on with copies in several targets has a row for each. With
//!   none that a move takes, one quiet line.
//! - **A move** from or to the place stands there instead, until the user closes it
//!   (`super::super::moving::view`): from where to where, how far, its buttons, what it does now, and
//!   the clips that failed.
//!
//! The card takes at most [`SHARE`] of the page and scrolls in it, so the add-on's view keeps room
//! on a small window. Its lines have the columns of `super::move_rows`.

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{
    Align, Frame, Layout, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::{self, tokens, tokens::TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::{chips, slider};
use ui_widgets::layout::{page as frame, panel};

use super::super::moving::view;
use super::move_rows::{Ink, TEXT, fit, line, words};
use super::storage::{Figures, Held, NONE_YET, Stored};
use crate::app::App;

/// The most of the page the card takes (our own).
const SHARE: f32 = 0.62;

/// What the card shows, taken from the app before the page draws.
pub enum Card {
    /// No clip a move takes; the lines are the targets that hold a copy all the same.
    Empty(Vec<Stored>),
    Clips {
        held: Held,
        targets: Vec<Stored>,
        unread: Option<&'static str>,
    },
    Move(view::Shown),
}

/// What the user asked of the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// "Move clips…".
    Open,
    Move(view::Asked),
}

/// The card of the page of the add-on at `at` of the host's list at input time `now`; `None` for one
/// that is no storage place.
pub fn of(app: &App, at: usize, now: f64) -> Option<Card> {
    let found = app.addons.listed().get(at)?;
    found.manifest.as_ref().ok()?.targets().next()?;
    Some(card(app, found.id()?, now))
}

fn card(app: &App, addon: &str, now: f64) -> Card {
    if let Some(shown) = view::of(app, addon, now) {
        return Card::Move(shown);
    }
    let figures: &Figures = &app.addons_kept.storage;
    let its = figures.lines().iter().filter(|line| line.addon.as_str() == addon).cloned();
    let targets: Vec<Stored> = its.collect();
    match figures.held(addon) {
        None => Card::Empty(targets),
        Some(held) => Card::Clips { held: held.clone(), targets, unread: view::unread(app) },
    }
}

/// Draws `card` at the top of `rect`, the page's body, in the page frame's padding; the rect under
/// it, where the add-on's view goes with its own padding, and what the user asked.
pub fn show(ui: &mut Ui, rect: Rect, card: &Card) -> (Rect, Option<Asked>) {
    let side = f32::from(frame::PAD_SIDE);
    let top = rect.top() + f32::from(frame::PAD_TOP);
    let place = Rect::from_min_max(
        pos2(rect.left() + side, top),
        pos2((rect.right() - side).max(rect.left() + side), rect.bottom()),
    );
    let mut child = ui.new_child(UiBuilder::new().id_salt("stored clips").max_rect(place));
    child.spacing_mut().item_spacing = Vec2::ZERO;
    let area = ScrollArea::vertical().id_salt("stored clips area").auto_shrink([false, true]);
    let shown =
        area.max_height((rect.height() * SHARE).max(0.0)).show(&mut child, |ui| match card {
            Card::Empty(lines) if lines.is_empty() => {
                words(ui, NONE_YET.get(), (TypeRole::Body.font(), Ink::Quiet));
                None
            }
            Card::Empty(lines) => {
                for line in lines {
                    words(ui, &line.said, (TypeRole::Body.font(), Ink::Quiet));
                }
                None
            }
            Card::Clips { held, targets, unread } => clips(ui, held, targets, *unread),
            Card::Move(shown) => panel::card(ui, None, |ui, _| running(ui, shown)).map(Asked::Move),
        });
    // The area's own `inner_rect` is the room it had, not what it took.
    let bottom = child.min_rect().bottom().min(rect.bottom());
    (Rect::from_min_max(pos2(rect.left(), bottom), rect.max), shown.inner)
}

fn clips(ui: &mut Ui, held: &Held, targets: &[Stored], unread: Option<&str>) -> Option<Asked> {
    panel::card(ui, None, |ui, rows| {
        let hint = held.alone.as_deref();
        let is_pressed = rows.setting(ui, (&held.clips, hint), |ui| {
            Button::primary(t!("moves.open_window")).show(ui).clicked()
        });
        if targets.len() > 1 {
            for target in targets {
                rows.setting(ui, (&target.label, Some(&target.figures)), |_| ());
            }
        }
        if let Some(unread) = unread {
            panel::message(ui, unread, chips::Tone::Warning, None);
        }
        is_pressed.then_some(Asked::Open)
    })
}

fn running(ui: &mut Ui, shown: &view::Shown) -> Option<view::Asked> {
    let inner = Frame::new().inner_margin(panel::ROW_PAD_X);
    inner
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            way(ui, shown);
            ui.add_space(tokens::SPACE_S);
            let asked = title(ui, shown);
            ui.add_space(tokens::SPACE_S);
            slider::progress_bar(ui, Some(shown.fraction), ui.available_width(), &shown.bar);
            ui.add_space(tokens::SPACE_M);
            line(ui, &shown.amount, view::Tone::Quiet);
            for said in &shown.lines {
                ui.add_space(tokens::SPACE_S);
                line(ui, &said.words, said.tone);
            }
            asked
        })
        .inner
}

/// From where to where: the two places with their icons and an arrow between them, one label for
/// screen readers.
fn way(ui: &mut Ui, shown: &view::Shown) {
    let palette = theme::palette(ui.ctx());
    let style = (TypeRole::Label.font(), palette.text_strong);
    let height = text::normal_line_height(ui.ctx(), &style.0).max(tokens::ICON);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let ((from_icon, from), (to_icon, to)) = (&shown.from, &shown.to);
    let said = t!("moves.places", from = from, to = to);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    let middle = rect.center().y;
    let icon = |ui: &Ui, icon: Icon, left: f32, ink| {
        let center = pos2(left + tokens::ICON / 2.0, middle);
        ui_widgets::glyph::paint(ui, icon, center, tokens::ICON, ink);
    };
    let arrow = tokens::ICON + 2.0 * tokens::SPACE_M;
    let room = (rect.width() - 2.0 * TEXT - arrow).max(0.0);
    let (first, first_cut) = fit(ui, from, style.clone(), room / 2.0);
    let (second, second_cut) = fit(ui, to, style, (room - first.size().x).max(0.0));
    icon(ui, *from_icon, rect.left(), palette.text_secondary);
    let after = rect.left() + TEXT + first.size().x + tokens::SPACE_M;
    icon(ui, icons::ARROW_RIGHT, after, palette.text_faint);
    let next = after + tokens::ICON + tokens::SPACE_M;
    icon(ui, *to_icon, next, palette.text_secondary);
    for (galley, left) in [(first, rect.left() + TEXT), (second, next + TEXT)] {
        let at = pos2(left, middle - galley.size().y / 2.0);
        ui.painter().galley(at, galley, palette.text_strong);
    }
    if first_cut || second_cut {
        response.on_hover_text(said);
    }
}

/// How many clips went, on the text column, and the move's buttons at the right end.
fn title(ui: &mut Ui, shown: &view::Shown) -> Option<view::Asked> {
    let size = vec2(ui.available_width(), tokens::ROW_CONTROL);
    let row = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
        let mut asked = None;
        // The first one stands first from the left, and the row fills from the right end.
        for (label, name, asks) in shown.buttons.iter().rev() {
            let button = if *asks == view::Asked::Continue {
                Button::primary(label)
            } else {
                Button::secondary(label)
            };
            if button.named(name).show(ui).clicked() {
                asked = Some(asks.clone());
            }
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(TEXT);
            words(ui, &shown.title, (TypeRole::Label.font(), Ink::Strong));
        });
        asked
    };
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), row).inner
}
