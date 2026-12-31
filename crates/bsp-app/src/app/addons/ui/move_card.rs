//! The card at the top of a storage's page in the settings (`crate::app::page`), drawn by the app,
//! so every storage has it without code of its own:
//!
//! - **What is there** (`super::storage`): the clips and their size, and "Move clips…", which opens
//!   the window (`super::move_window`). It is there as soon as the place holds a clip a move takes,
//!   also with no other place on. A storage with copies in several targets has a row for each. With
//!   none that a move takes, one quiet line.
//! - **A move** from or to the place stands there instead, until the user closes it
//!   (`super::super::moving::view`): from where to where, its buttons, how far it is, the clips on
//!   their way (`super::move_pictures`), and lines when something is in the way. What leads to the clips
//!   there is something to say of stands beside their number while the move goes, and at the right end of the
//!   first line once it is over.
//!
//! The card takes at most [`SHARE`] of the page and scrolls in it, so the storage's view keeps room
//! on a small window. A page narrower than [`WIDE`] has the names of the places and the figures in
//! rows of their own, and a low one leaves the pictures out. Which of them it is follows from the
//! window alone, so the card of a move keeps its height while the move goes.

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{
    Align, Color32, Frame, Layout, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2,
    vec2,
};
use ui_theme::text;
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::{self, tokens, tokens::TypeRole};
use ui_widgets::controls::buttons::{Button, inline_action, inline_action_width};
use ui_widgets::controls::slider;
use ui_widgets::layout::{page as frame, panel};

use super::super::moving::view;
use super::move_pictures::{self as pictures, Slots, Sources};
use super::move_rows::{Ink, TEXT, fit, line, words};
use super::places::storage_on;
use super::storage::{Figures, Held, NONE_YET, Stored};
use crate::app::App;
use crate::app::nav::Page;

/// The most of the page the card takes (our own).
const SHARE: f32 = 0.62;
/// What the frame of a card adds to the height of what is in it (`panel::card`).
const FRAME: f32 = 4.0;
/// The least width of a card with the two places beside the buttons, and with all figures in one row
/// (our own).
const WIDE: f32 = 640.0;

/// What the card shows, taken from the app before the page draws.
pub enum Card {
    /// No clip a move takes; the lines are the targets that hold a copy all the same.
    Empty(Vec<Stored>),
    Clips {
        held: Held,
        targets: Vec<Stored>,
    },
    Move(Box<view::Shown>),
}

/// What the user asked of the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// "Move clips…".
    Open,
    Move(view::Asked),
}

/// The card of `page`; `None` for one that is no storage's.
pub fn of(app: &App, page: Page) -> Option<Card> {
    Some(card(app, storage_on(app, page)?.id.as_str()))
}

fn card(app: &App, addon: &str) -> Card {
    if let Some(shown) = view::of(app, addon) {
        return Card::Move(Box::new(shown));
    }
    let figures: &Figures = &app.addons_kept.storage;
    let its = figures.lines().iter().filter(|line| line.addon.as_str() == addon).cloned();
    let targets: Vec<Stored> = its.collect();
    match figures.held(addon) {
        None => Card::Empty(targets),
        Some(held) => Card::Clips { held: held.clone(), targets },
    }
}

/// Draws `card` at the top of `rect`, the page's body, in the page frame's padding, a move with the
/// `pictures` of its clips; the rect under it, where the storage's view goes with its own padding, and
/// what the user asked.
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    card: &Card,
    pictures: (&mut Slots, Sources<'_>),
) -> (Rect, Option<Asked>) {
    let side = f32::from(frame::PAD_SIDE);
    let top = rect.top() + f32::from(frame::PAD_TOP);
    let place = Rect::from_min_max(
        pos2(rect.left() + side, top),
        pos2((rect.right() - side).max(rect.left() + side), rect.bottom()),
    );
    let mut child = ui.new_child(UiBuilder::new().id_salt("stored clips").max_rect(place));
    child.spacing_mut().item_spacing = Vec2::ZERO;
    let area = ScrollArea::vertical().id_salt("stored clips area").auto_shrink([false, true]);
    let most = (rect.height() * SHARE).max(0.0);
    let shown = area.max_height(most).show(&mut child, |ui| match card {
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
        Card::Clips { held, targets } => clips(ui, held, targets),
        Card::Move(shown) => {
            let inside = (most - FRAME, pictures);
            panel::card(ui, None, |ui, _| running(ui, shown, inside)).map(Asked::Move)
        }
    });
    // The area's own `inner_rect` is the room it had, not what it took.
    let bottom = child.min_rect().bottom().min(rect.bottom());
    (Rect::from_min_max(pos2(rect.left(), bottom), rect.max), shown.inner)
}

fn clips(ui: &mut Ui, held: &Held, targets: &[Stored]) -> Option<Asked> {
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
        is_pressed.then_some(Asked::Open)
    })
}

/// A move on a card that is at most so high.
fn running(
    ui: &mut Ui,
    shown: &view::Shown,
    (most, (slots, mut sources)): (f32, (&mut Slots, Sources<'_>)),
) -> Option<view::Asked> {
    let inner = Frame::new().inner_margin(panel::ROW_PAD_X);
    inner
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let top = ui.cursor().top();
            let width = ui.available_width();
            let mut asked = if width >= WIDE {
                let asked = with_buttons(ui, shown, |ui| way(ui, shown));
                ui.add_space(tokens::SPACE_M);
                bar(ui, shown);
                ui.add_space(tokens::SPACE_M);
                figures(ui, shown).or(asked)
            } else {
                way(ui, shown);
                ui.add_space(tokens::SPACE_S);
                let title = (TypeRole::Label.font(), Ink::Strong);
                let asked = with_buttons(ui, shown, |ui| {
                    words(ui, &shown.title, title);
                });
                ui.add_space(tokens::SPACE_M);
                bar(ui, shown);
                ui.add_space(tokens::SPACE_M);
                words(ui, &shown.amount, (TypeRole::Body.font(), Ink::Quiet));
                asked
            };
            // With the room of a line that may come under them.
            let line_under = tokens::SPACE_M + tokens::ICON;
            let has = ui.cursor().top() - top + 2.0 * panel::ROW_PAD_X + line_under;
            let size = pictures::fits(width);
            let size = size.filter(|(_, size)| has + tokens::SPACE_M + size.y <= most);
            if let (Some(clips), Some(size)) = (&shown.clips, size) {
                ui.add_space(tokens::SPACE_M);
                pictures::show(ui, (slots, clips), size, &mut sources);
            }
            let mut action = shown.shows.filter(|_| shown.failed.is_none());
            for own in &shown.lines {
                ui.add_space(tokens::SPACE_M);
                asked = line_with(ui, own, action.take()).or(asked);
            }
            if width < WIDE {
                asked = failed(ui, shown, tokens::SPACE_M).or(asked);
            }
            asked
        })
        .inner
}

fn bar(ui: &mut Ui, shown: &view::Shown) {
    let (looks, name) = &shown.bar;
    let palette = theme::palette(ui.ctx());
    let ink: Color32 = match looks {
        view::Bar::Goes => palette.accent,
        view::Bar::Rests => palette.text_faint,
        view::Bar::Holds => palette.warning,
        view::Bar::Ended => palette.success,
    };
    let size = vec2(ui.available_width(), slider::BAR);
    slider::progress_bar_in(ui, Some(shown.fraction), size, (name, ink));
}

/// One line of the card, and at its right end what `shows` the clips it is about.
fn line_with(ui: &mut Ui, own: &view::Line, shows: Option<&str>) -> Option<view::Asked> {
    let Some(shows) = shows else {
        line(ui, own);
        return None;
    };
    // Its words end where the card's column does, the room around them outside.
    let (width, left) = (ui.available_width() + tokens::SPACE_S, ui.cursor().min);
    let room = width - inline_action_width(ui, shows) - tokens::SPACE_M;
    let inside = vec2(room.max(1.0), 0.0);
    ui.allocate_ui_with_layout(inside, Layout::top_down(Align::Min), |ui| line(ui, own));
    let half = text::normal_line_height(ui.ctx(), &TypeRole::Body.font()) / 2.0;
    let is_pressed = inline_action(ui, left + vec2(width, half), (shows, shows), true).clicked();
    is_pressed.then_some(view::Asked::ShowClips)
}

/// How many clips went and how many did not, and at the right end how much and how fast.
fn figures(ui: &mut Ui, shown: &view::Shown) -> Option<view::Asked> {
    let title = (TypeRole::Label.font(), Ink::Strong);
    let height = text::normal_line_height(ui.ctx(), &title.0).max(tokens::ICON);
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        words(ui, &shown.amount, (TypeRole::Body.font(), Ink::Quiet));
        ui.add_space(tokens::SPACE_L);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            words(ui, shown.came_to.as_ref().unwrap_or(&shown.title), title);
            failed(ui, shown, tokens::SPACE_L)
        })
        .inner
    })
    .inner
}

/// How many clips did not go while the others do, `after` what stands before it, and what shows them.
fn failed(ui: &mut Ui, shown: &view::Shown, after: f32) -> Option<view::Asked> {
    let count = shown.failed.as_ref()?;
    ui.add_space(after);
    let font = TypeRole::Body.font();
    let height = text::normal_line_height(ui.ctx(), &font).max(tokens::ICON);
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
        let ink = theme::palette(ui.ctx()).warning;
        ui_widgets::glyph::decorative(ui, icons::WARNING, tokens::ICON, ink);
        let said = words(ui, count, (font, Ink::Warning)).rect;
        let action = shown.shows?;
        let right = said.right() + tokens::SPACE_S + inline_action_width(ui, action);
        let is_pressed = inline_action(ui, pos2(right, said.center().y), (action, action), true);
        is_pressed.clicked().then_some(view::Asked::ShowClips)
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

/// What `leads` draws, and the move's buttons at the right end of its row.
fn with_buttons(
    ui: &mut Ui,
    shown: &view::Shown,
    leads: impl FnOnce(&mut Ui),
) -> Option<view::Asked> {
    let size = vec2(ui.available_width(), tokens::ROW_CONTROL);
    let row = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
        let mut asked = None;
        // The first one stands first from the left, and the row fills from the right end.
        for own in shown.buttons.iter().rev() {
            let button = if own.asks == view::Asked::Continue {
                Button::primary(own.label)
            } else {
                Button::secondary(own.label)
            };
            let button = button.named(&own.name);
            if ui.add_enabled_ui(!own.is_off, |ui| button.show(ui)).inner.clicked() {
                asked = Some(own.asks.clone());
            }
        }
        ui.add_space(tokens::SPACE_S);
        ui.with_layout(Layout::left_to_right(Align::Center), leads);
        asked
    };
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), row).inner
}
