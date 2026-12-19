//! What a view shows instead of its content: [`empty`] (nothing yet, and how to get some),
//! [`loading`] (the first load, with its way out) and [`error`] (what went wrong, in a plain
//! sentence, and the way out). Each takes at least one action by type ([`Ways`]), so no state
//! is a dead end (UW-01).
//!
//! The block (`.empty`): the state's glyph on a 56 point circle in the raised fill, the title, the
//! sentence (at most 40 em wide, so it reads as one paragraph) and the actions in a row of large
//! buttons, 12 points apart. It stands where the view's text starts: at the left of a page, as the
//! drawing has it, and centred when the caller's `ui` centres (a state inside a picture). It stands
//! a fixed distance below the view's top, never in the middle of all the height left (UL-13): on a
//! tall window a centred hint drifts away from the toolbar the user just used.

use egui::{Align, Layout, Rect, RichText, Sense, Ui, pos2, vec2};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};

use crate::controls::buttons::{self, Button};

/// The sentence's width at most (`.empty .muted`: 40 em of body text), and the block's distance
/// below the view's top (our own number).
const TEXT_WIDTH: f32 = 40.0 * 14.0;
pub const TOP_OFFSET: f32 = tokens::SPACE_3XL;
/// Between the block's parts and between its actions (`.empty`: gap s3).
const GAP: f32 = tokens::SPACE_M;

/// The actions of a state: one at least, the first the main one.
#[derive(Debug, Clone, Copy)]
pub struct Ways<'a> {
    first: &'a str,
    rest: &'a [&'a str],
}

impl<'a> Ways<'a> {
    pub const fn one(first: &'a str) -> Self {
        Self { first, rest: &[] }
    }

    pub const fn with(first: &'a str, rest: &'a [&'a str]) -> Self {
        Self { first, rest }
    }

    fn labels(self) -> impl Iterator<Item = &'a str> {
        std::iter::once(self.first).chain(self.rest.iter().copied())
    }
}

/// Nothing to show yet: `icon`, a title and a sentence on how content arrives, and its actions
/// ("Open settings"). The index of the action clicked.
pub fn empty(
    ui: &mut Ui,
    icon: icons::Icon,
    (title, detail): (&str, &str),
    ways: Ways<'_>,
) -> Option<usize> {
    let color = theme::palette(ui.ctx()).text_secondary;
    block(ui, Glyph::Icon(icon, color), (title, Some(detail)), (ways, true))
}

/// The first load is running: a spinner (a bounded loop) and `title`; its actions ("Cancel")
/// stay secondary.
pub fn loading(ui: &mut Ui, title: &str, ways: Ways<'_>) -> Option<usize> {
    block(ui, Glyph::Spinner, (title, None), (ways, false))
}

/// The load failed: a title, the reason in a plain sentence (what and why, UW-03) and the ways
/// out, the first ("Retry") the main one.
pub fn error(ui: &mut Ui, (title, reason): (&str, &str), ways: Ways<'_>) -> Option<usize> {
    let color = theme::palette(ui.ctx()).error;
    block(ui, Glyph::Icon(icons::WARNING_CIRCLE, color), (title, Some(reason)), (ways, true))
}

#[derive(Clone, Copy)]
enum Glyph {
    Icon(icons::Icon, egui::Color32),
    Spinner,
}

fn block(
    ui: &mut Ui,
    glyph: Glyph,
    (title, detail): (&str, Option<&str>),
    (ways, has_main): (Ways<'_>, bool),
) -> Option<usize> {
    let palette = theme::palette(ui.ctx());
    let align = ui.layout().horizontal_align();
    let text_width = ui.available_width().min(TEXT_WIDTH);
    ui.add_space(TOP_OFFSET);
    ui.with_layout(Layout::top_down(align), |ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        mark(ui, glyph);
        ui.scope(|ui| {
            ui.set_max_width(text_width);
            ui.label(RichText::new(title).font(TypeRole::Lead.font()).color(palette.text_primary));
            if let Some(detail) = detail {
                let words = RichText::new(detail).font(TypeRole::Body.font());
                ui.label(words.color(palette.text_secondary));
            }
        });
        actions(ui, ways, has_main, align)
    })
    .inner
}

/// The state's glyph centred on its raised circle.
fn mark(ui: &mut Ui, glyph: Glyph) {
    let palette = theme::palette(ui.ctx());
    let side = tokens::STATE_MARK;
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.painter().circle_filled(rect.center(), side / 2.0, palette.raise);
    let slot = Rect::from_center_size(rect.center(), vec2(tokens::ICON_STATE, tokens::ICON_STATE));
    match glyph {
        Glyph::Icon(icon, color) => {
            crate::glyph::paint(ui, icon, slot.center(), tokens::ICON_STATE, color);
        }
        Glyph::Spinner => buttons::spinner(ui, response.id, slot, palette.text_secondary),
    }
}

/// The actions in one row of large buttons, from the block's edge (or centred with it); the first
/// is primary when the state has a main one.
fn actions(ui: &mut Ui, ways: Ways<'_>, has_main: bool, align: Align) -> Option<usize> {
    let button = |index: usize, label| {
        let button =
            if index == 0 && has_main { Button::primary(label) } else { Button::secondary(label) };
        button.bar()
    };
    let total = ways
        .labels()
        .enumerate()
        .map(|(index, label)| button(index, label).width(ui) + GAP)
        .sum::<f32>()
        - GAP;
    let room = ui.max_rect();
    let left = match align {
        Align::Center => room.center().x - total / 2.0,
        Align::Min => room.left(),
        Align::Max => room.right() - total,
    };
    let height = tokens::ROW_CONTROL;
    let row = Rect::from_min_size(pos2(left, ui.cursor().top()), vec2(total, height));
    let chosen = crate::within(ui, row, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let mut chosen = None;
            for (index, label) in ways.labels().enumerate() {
                if button(index, label).show(ui).clicked() {
                    chosen = Some(index);
                }
            }
            chosen
        })
        .inner
    });
    ui.advance_cursor_after_rect(row);
    chosen
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::epaint::{CircleShape, Shape};
    use egui::vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use ui_theme::theme::{self, icons, tokens};

    use super::{TOP_OFFSET, Ways, empty, error, loading};

    #[test]
    fn each_state_offers_its_action_and_stands_near_the_top() {
        let clicked = Rc::new(Cell::new(None));
        let shared = clicked.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(900.0, 1000.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                ui.columns(3, |columns| {
                    let [first, second, third] = columns else { return };
                    let picks = [
                        empty(
                            first,
                            icons::FILM_STRIP,
                            (
                                "No clips yet",
                                "Press Alt+F10 in a game to save the last 30 seconds.",
                            ),
                            Ways::one("Open settings"),
                        )
                        .map(|index| (0, index)),
                        loading(second, "Scanning the clip folder", Ways::one("Cancel"))
                            .map(|index| (1, index)),
                        error(
                            third,
                            ("The library did not load", "D:\\Clips is locked by another program."),
                            Ways::with("Retry", &["Open folder"]),
                        )
                        .map(|index| (2, index)),
                    ];
                    if let Some(pick) = picks.into_iter().flatten().next() {
                        shared.set(Some(pick));
                    }
                });
            });
        harness.run();
        let title = harness.get_by_label("No clips yet").rect();
        assert!(
            title.top() < TOP_OFFSET + tokens::STATE_MARK + 40.0,
            "near the top, not in the middle of 1000 pt: {title:?}"
        );
        harness.get_by_label("Open folder").click();
        harness.run();
        assert_eq!(clicked.get(), Some((2, 1)));
        harness.get_by_label("Cancel").click();
        harness.run();
        assert_eq!(clicked.get(), Some((1, 0)));
        let found = ui_theme::test_support::clip_check::inspect(&mut harness);
        assert!(found.is_empty(), "{found:#?}");
    }

    /// The circles painted in the last frame.
    fn circles(harness: &Harness<'_>) -> Vec<CircleShape> {
        fn collect(shape: &Shape, found: &mut Vec<CircleShape>) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, found)),
                Shape::Circle(circle) => found.push(*circle),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for clipped in &harness.output().shapes {
            collect(&clipped.shape, &mut found);
        }
        found
    }

    #[test]
    fn an_empty_page_states_its_case_from_the_left_on_a_raised_circle() {
        let mut harness = Harness::builder()
            .with_size(vec2(1000.0, 600.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                let detail =
                    "While a game runs, F8 saves the last 2:00. New clips go to D:\\Clips.";
                let ways = Ways::with("Change folder", &["Set a hotkey"]);
                empty(ui, icons::FILM_STRIP, ("No clips yet", detail), ways);
            });
        harness.run();
        let title = harness.get_by_label("No clips yet").rect();
        let main = harness.get_by_label("Change folder").rect();
        let raise = theme::DARK.raise;
        let circle = circles(&harness).into_iter().find(|circle| circle.fill == raise);
        let circle = circle.expect("the glyph's raised circle");
        assert!((circle.radius * 2.0 - tokens::STATE_MARK).abs() < 0.01, "56 points: {circle:?}");
        let left = circle.center.x - circle.radius;
        assert!(left < tokens::SPACE_L, "at the page's left, not centred in 1000 points: {left}");
        for (part, at) in [("title", title.left()), ("action", main.left())] {
            assert!((at - left).abs() < 0.5, "the {part} starts where the circle does: {at}");
        }
        assert!(circle.center.y + circle.radius < title.top(), "the circle stands above the title");
        assert_eq!(main.height(), tokens::BAR_CONTROL, "the state's action is large (36)");
        let found = ui_theme::test_support::clip_check::inspect(&mut harness);
        assert!(found.is_empty(), "{found:#?}");
    }
}
