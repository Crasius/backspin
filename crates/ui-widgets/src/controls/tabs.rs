//! Choosing one of a few: [`tabs`] (text tabs over a page, the chosen one underlined, the line
//! gliding to a new choice) and the segmented control (`.sg`): a ground on the field fill with 9 px
//! corners and 3 px inside, parts 2 px apart with 6 px corners, each at least its look's least
//! width and as wide as its words plus its padding at either side, the chosen part in the light
//! inverse fill with dark 600 words, the others' words in 500. A part is measured in the weight it
//! is drawn in, as a browser lays it out, so a part whose words outgrow its least width widens a
//! little when it is chosen.
//!
//! The looks ([`Segments`]): the viewer's speeds 28 high, at least 44, 8 beside the words; Trim's
//! speeds 28 high, at least 40, 7 beside the words; a settings row's 26 high, at least 38, 8 beside
//! the words, on a ground with the 1 px inset edge. [`segmented`] chooses one part;
//! [`segmented_multi`] lets several parts be on (CS2's 2K to Ace on its game page: 26 high, at
//! least 40, 6 beside the words, the edged ground). Each takes the choice by `&mut` and returns
//! true when the user changed it; each part is its own target with the selected state for screen
//! readers. [`segmented_width`] is the width [`segmented`] takes, for rows that plan their room.

use egui::accesskit::Role;
use std::sync::Arc;

use egui::{
    Color32, EventFilter, Galley, Id, Key, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::palette::mix;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, fonts, motion};

use crate::layout::row;

/// Height of a tab row and thickness of the chosen tab's line.
pub const TAB_HEIGHT: f32 = 36.0;
const UNDERLINE: f32 = 2.0;

/// A segmented control's look (module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segments {
    /// The viewer's speeds (`Viewer`): 28 high, at least 44 wide, 8 beside the words.
    Toolbar,
    /// Trim's speeds (`Trim`): 28 high, at least 40 wide, 7 beside the words.
    ToolbarCompact,
    /// A settings row's choice: 26 high, at least 38 wide, 8 beside the words, on the ground with
    /// the 1 px inset edge.
    Row,
}

/// The sizes of one look: a part's height, its least width, the room beside its words, and
/// whether the ground has the inset edge.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    height: f32,
    least: f32,
    padding: f32,
    is_edged: bool,
}

impl Segments {
    const fn look(self) -> Look {
        match self {
            Self::Toolbar => Look {
                height: tokens::SEGMENT_ITEM,
                least: 44.0,
                padding: tokens::SPACE_S,
                is_edged: false,
            },
            Self::ToolbarCompact => {
                Look { height: tokens::SEGMENT_ITEM, least: 40.0, padding: 7.0, is_edged: false }
            }
            Self::Row => Look {
                height: tokens::SEGMENT_ITEM_COMPACT,
                least: 38.0,
                padding: tokens::SPACE_S,
                is_edged: true,
            },
        }
    }
}

/// The multi-kill tiers' look (module doc).
const TIERS: Look =
    Look { height: tokens::SEGMENT_ITEM_COMPACT, least: 40.0, padding: 6.0, is_edged: true };

/// The width [`tabs`] takes for `labels`, for a row that plans its room.
pub fn tabs_width(ui: &Ui, labels: &[&str]) -> f32 {
    let ink = theme::palette(ui.ctx()).text_primary;
    let words: f32 = labels.iter().map(|label| tab_width(ui, label, ink)).sum();
    #[expect(clippy::cast_precision_loss, reason = "a handful of tabs")]
    let gaps = labels.len().saturating_sub(1) as f32 * tokens::SPACE_XS;
    words + gaps
}

/// One tab's width: its words and the room beside them.
fn tab_width(ui: &Ui, label: &str, ink: Color32) -> f32 {
    let galley = text::line(ui, label, TypeRole::Label.font(), ink, f32::INFINITY);
    galley.size().x + 2.0 * tokens::SPACE_M
}

/// A row of text tabs; the chosen one is underlined in the accent. True when a click changed
/// `selected`.
pub fn tabs(ui: &mut Ui, id: Id, labels: &[&str], selected: &mut usize) -> bool {
    let palette = theme::palette(ui.ctx());
    let mut changed = false;
    let mut chosen_rect = None;
    let row_rect = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_XS;
            for (index, label) in labels.iter().enumerate() {
                let is_selected = index == *selected;
                let color = if is_selected { palette.text_primary } else { palette.text_secondary };
                let galley = text::line(ui, label, TypeRole::Label.font(), color, f32::INFINITY);
                let size = vec2(tab_width(ui, label, color), TAB_HEIGHT);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                response.widget_info(|| WidgetInfo::labeled(Role::Tab, response.enabled(), *label));
                // A tab is selected, not toggled, for screen readers.
                ui.ctx().accesskit_node_builder(response.id, |node| node.set_selected(is_selected));
                if response.clicked() && !is_selected {
                    *selected = index;
                    changed = true;
                }
                if is_selected {
                    chosen_rect = Some(rect);
                }
                if ui.is_rect_visible(rect) {
                    let plate = rect.shrink2(vec2(0.0, tokens::SPACE_XS));
                    let fill = row::state_fill(ui, &response, Color32::TRANSPARENT);
                    ui.painter().rect_filled(plate, tokens::RADIUS_SMALL, fill);
                    centred(ui, rect, galley, color);
                }
            }
        })
        .response
        .rect;
    if let Some(chosen) = chosen_rect {
        let left =
            motion::glide(ui.ctx(), id.with("underline left"), chosen.left(), motion::MEDIUM);
        let right =
            motion::glide(ui.ctx(), id.with("underline right"), chosen.right(), motion::MEDIUM);
        let line = Rect::from_min_max(
            pos2(left + tokens::SPACE_M, row_rect.bottom() - UNDERLINE),
            pos2(right - tokens::SPACE_M, row_rect.bottom()),
        );
        ui.painter().rect_filled(line, 1, palette.inverse);
    }
    changed
}

/// One of `labels` as segments in `look` (module doc), the chosen one filled; `selected` past
/// the end chooses none. True when a click or an arrow changed `selected`.
///
/// It is one tab stop, as a radio group (a roving tabindex): Tab reaches the chosen part, or the
/// first while none is chosen; the arrows choose the part before or after it, round at the ends,
/// and take the focus along. A click chooses without taking the focus.
pub fn segmented(ui: &mut Ui, look: Segments, labels: &[&str], selected: &mut usize) -> bool {
    let look = look.look();
    let chosen = *selected;
    let parts = ground(ui, labels, look, |index| index == chosen);
    let part_id = |index: usize, label: &str| ui.make_persistent_id(("segment", index, label));
    // The one tab stop (doc of [`segmented`]).
    let stop = if *selected < labels.len() { *selected } else { 0 };
    let mut changed = false;
    let mut stepped_to = None;
    for (index, (label, rect)) in labels.iter().zip(parts).enumerate() {
        let sense = if index == stop { Sense::click() } else { Sense::CLICK };
        let response = ui.interact(rect, part_id(index, label), sense);
        let is_selected = index == *selected;
        response.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, response.enabled(), is_selected, *label)
        });
        if response.clicked() && !is_selected {
            *selected = index;
            changed = true;
        }
        if response.has_focus() {
            stepped_to = arrow_step(ui, response.id, index, labels.len());
        }
        paint_segment(ui, &response, rect, (label, is_selected));
    }
    if let Some((to, label)) = stepped_to.and_then(|to| Some((to, *labels.get(to)?))) {
        *selected = to;
        changed = true;
        // The chosen part becomes the tab stop next pass; the focus waits for it there.
        ui.memory_mut(|memory| memory.request_focus(part_id(to, label)));
        ui.ctx().request_repaint();
    }
    changed
}

/// The width [`segmented`] takes for `labels` in `look` with `selected` chosen.
pub fn segmented_width(ui: &Ui, look: Segments, labels: &[&str], selected: usize) -> f32 {
    outer_width(&part_widths(ui, labels, look.look(), |index| index == selected))
}

/// A settings row's segmented control whose parts are on or off each (`on[i]` for `labels[i]`),
/// in the tiers' look (module doc): a click flips one part; every part is its own tab stop and
/// reads as a toggled button. True when a click changed `on`.
pub fn segmented_multi(ui: &mut Ui, labels: &[&str], on: &mut [bool]) -> bool {
    let shown: Vec<bool> = on.to_vec();
    let parts = ground(ui, labels, TIERS, |index| shown.get(index).copied().unwrap_or(false));
    let mut changed = false;
    for ((label, rect), is_on) in labels.iter().zip(parts).zip(on.iter_mut()) {
        let id = ui.make_persistent_id(("segment multi", label));
        let response = ui.interact(rect, id, Sense::click());
        let shown = *is_on;
        response
            .widget_info(|| WidgetInfo::selected(Role::Button, response.enabled(), shown, *label));
        if response.clicked() {
            *is_on = !*is_on;
            changed = true;
        }
        paint_segment(ui, &response, rect, (label, shown));
    }
    changed
}

/// Each part's width in `look`: its words in the weight they are drawn in (600 where `is_on`,
/// 500 elsewhere) plus the padding at either side, at least the look's least width.
fn part_widths(ui: &Ui, labels: &[&str], look: Look, is_on: impl Fn(usize) -> bool) -> Vec<f32> {
    labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let words = crate::elide::width(ui, label, words_font(is_on(index)));
            (words + 2.0 * look.padding).max(look.least)
        })
        .collect()
}

/// The ground's width around parts `widths` wide.
fn outer_width(widths: &[f32]) -> f32 {
    let gaps = tokens::SEGMENT_GAP * f32::from(u16::try_from(widths.len()).unwrap_or(1).max(1) - 1);
    widths.iter().sum::<f32>() + gaps + 2.0 * tokens::SEGMENT_PAD
}

/// A part's words: 12 px, 600 while chosen or on, 500 otherwise, with proportional figures (the
/// `font` shorthand of `.sg button` resets the page's tabular figures, `ui_theme::theme::fonts`).
/// The part takes this weight's room.
fn words_font(is_on: bool) -> egui::FontId {
    let role = if is_on { TypeRole::Section } else { TypeRole::Chip };
    egui::FontId::new(role.size(), fonts::proportional_figures(role.weight()))
}

/// The weight a part's words are drawn in: the chosen part's dark words on the light fill a step
/// lighter than their room's 600 (`fonts::TextWeight::lighter`).
fn drawn_font(is_on: bool) -> egui::FontId {
    let role = if is_on { TypeRole::Section } else { TypeRole::Chip };
    let weight = if is_on { role.weight().lighter() } else { role.weight() };
    egui::FontId::new(role.size(), fonts::proportional_figures(weight))
}

/// Paints the ground of `labels` in `look` and returns each part's rect.
fn ground(ui: &mut Ui, labels: &[&str], look: Look, is_on: impl Fn(usize) -> bool) -> Vec<Rect> {
    let palette = theme::palette(ui.ctx());
    let widths = part_widths(ui, labels, look, is_on);
    let size = vec2(outer_width(&widths), look.height + 2.0 * tokens::SEGMENT_PAD);
    let (outer, _) = ui.allocate_exact_size(size, Sense::hover());
    let edge = if look.is_edged { Stroke::new(1.0, palette.line_strong) } else { Stroke::NONE };
    ui.painter().rect(outer, tokens::RADIUS_SEGMENT, palette.field, edge, StrokeKind::Inside);
    let mut left = outer.left() + tokens::SEGMENT_PAD;
    widths
        .into_iter()
        .map(|width| {
            let rect = Rect::from_min_size(
                pos2(left, outer.top() + tokens::SEGMENT_PAD),
                vec2(width, look.height),
            );
            left += width + tokens::SEGMENT_GAP;
            rect
        })
        .collect()
}

/// The part an arrow chooses from the focused part `index` of `count` (doc of [`segmented`]),
/// keeping the arrows from egui's own focus moves.
fn arrow_step(ui: &Ui, id: Id, index: usize, count: usize) -> Option<usize> {
    let filter =
        EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    let (back, on) = ui.input(|input| {
        (
            input.key_pressed(Key::ArrowLeft) || input.key_pressed(Key::ArrowUp),
            input.key_pressed(Key::ArrowRight) || input.key_pressed(Key::ArrowDown),
        )
    });
    match (back, on) {
        (true, false) => Some(index.checked_sub(1).unwrap_or(count.saturating_sub(1))),
        (false, true) => Some(if index + 1 < count { index + 1 } else { 0 }),
        _ => None,
    }
}

fn paint_segment(ui: &Ui, response: &Response, rect: Rect, (label, is_selected): (&str, bool)) {
    let palette = theme::palette(ui.ctx());
    let on = motion::fade(ui.ctx(), response.id.with("raised"), is_selected, motion::FAST);
    let resting = Color32::TRANSPARENT.lerp_to_gamma(palette.inverse, on);
    let fill = row::state_fill(ui, response, resting);
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, fill);
    // The words follow the fill as it fades, so they never sit dark on the dark ground; the
    // chosen part's take 600's room ([`drawn_font`]), the others' are 500.
    let idle = if response.hovered() { palette.text_primary } else { palette.text_tint };
    let color = mix(idle, palette.on_inverse, on);
    let galley = text::line(ui, label, drawn_font(is_selected), Color32::PLACEHOLDER, rect.width());
    centred(ui, rect, galley, color);
    crate::focus::ring_inside(ui, response, rect, tokens::RADIUS_SMALL);
}

/// A part's words centred on it; the part itself carries the name for screen readers.
fn centred(ui: &Ui, rect: Rect, galley: Arc<Galley>, color: Color32) {
    let at = rect.center() - galley.size() / 2.0;
    ui.painter().galley(at, galley, color);
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::accesskit::Toggled;
    use egui::{Id, Key, Modifiers, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    use ui_theme::theme::tokens;

    use super::{Segments, segmented, segmented_multi, segmented_width, tabs};
    use crate::controls::buttons::Button;

    #[test]
    fn a_click_changes_the_choice_and_the_selected_state_follows() {
        let state = Rc::new(Cell::new((0, 0)));
        let shared = Rc::clone(&state);
        let mut harness = Harness::builder()
            .with_size(vec2(500.0, 120.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let (mut tab, mut mode) = shared.get();
                tabs(ui, Id::unique("tabs"), &["Clips", "Recordings", "Bookmarks"], &mut tab);
                segmented(ui, Segments::Toolbar, &["Grid", "List"], &mut mode);
                shared.set((tab, mode));
            });
        harness.run();
        harness.get_by_label("Recordings").click();
        harness.get_by_label("List").click();
        harness.run();
        assert_eq!(state.get(), (1, 1));
        assert_eq!(harness.get_by_label("Recordings").accesskit_node().is_selected(), Some(true));
        assert_eq!(harness.get_by_label("Clips").accesskit_node().is_selected(), Some(false));
        assert_eq!(
            harness.get_by_label("List").accesskit_node().toggled(),
            Some(Toggled::True),
            "the chosen segment is checked"
        );
        let grid = harness.get_by_label("Grid").rect();
        assert_eq!(grid.height(), tokens::SEGMENT_ITEM, "the toolbar's 28 px parts");
        assert!(grid.width() >= 44.0, "at least 44 wide: {grid:?}");
    }

    #[test]
    fn a_row_choice_is_compact_and_a_multi_choice_flips_parts_alone() {
        let state = Rc::new(Cell::new((0_usize, [true, false, false, false])));
        let shared = Rc::clone(&state);
        let mut harness = Harness::builder()
            .with_size(vec2(500.0, 120.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let (mut theme, mut tiers) = shared.get();
                segmented(ui, Segments::Row, &["Dark", "Light", "System"], &mut theme);
                segmented_multi(ui, &["2K", "3K", "4K", "Ace"], &mut tiers);
                shared.set((theme, tiers));
            });
        harness.run();
        assert_eq!(harness.get_by_label("Dark").rect().height(), tokens::SEGMENT_ITEM_COMPACT);
        harness.get_by_label("4K").click();
        harness.get_by_label("2K").click();
        harness.run();
        assert_eq!(state.get().1, [false, false, true, false], "each part flips alone");
        let four = harness.get_by_label("4K").accesskit_node().toggled();
        assert_eq!(four, Some(Toggled::True));
    }

    #[test]
    fn a_segmented_choice_is_one_tab_stop_whose_arrows_choose() {
        let mode = Rc::new(Cell::new(1_usize));
        let shared = Rc::clone(&mode);
        let mut harness = Harness::builder()
            .with_size(vec2(500.0, 120.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let mut current = shared.get();
                segmented(ui, Segments::Toolbar, &["Grid", "List", "Wall"], &mut current);
                shared.set(current);
                let _after = Button::secondary("After").show(ui);
            });
        harness.run();
        let focused = |harness: &Harness<'_>, label: &str| harness.get_by_label(label).is_focused();
        harness.key_press(Key::Tab);
        harness.run();
        assert!(focused(&harness, "List"), "Tab reaches the chosen part");
        harness.key_press(Key::ArrowRight);
        harness.run();
        assert_eq!(mode.get(), 2, "the arrow chooses the next part");
        assert!(focused(&harness, "Wall"), "and takes the focus along");
        harness.key_press(Key::ArrowRight);
        harness.run();
        assert_eq!(mode.get(), 0, "round at the end");
        assert!(focused(&harness, "Grid"));
        harness.key_press(Key::ArrowLeft);
        harness.run();
        assert_eq!(mode.get(), 2, "and back round at the start");
        harness.key_press(Key::Tab);
        harness.run();
        assert!(focused(&harness, "After"), "the next Tab leaves the pill");
        mode.set(usize::MAX);
        harness.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
        harness.run();
        assert!(focused(&harness, "Grid"), "with none chosen, the first part is the stop");
    }

    const SPEEDS: &[&str] = &["0.25×", "0.5×", "1×", "1.5×", "2×"];

    /// One segmented control: its look, labels, the chosen part, and the part widths and ground
    /// width a browser lays out for it (measured).
    struct Board {
        look: Segments,
        labels: &'static [&'static str],
        chosen: usize,
        parts: &'static [f32],
        ground: f32,
    }

    const BOARDS: [Board; 5] = [
        Board {
            look: Segments::Toolbar,
            labels: SPEEDS,
            chosen: 2,
            parts: &[49.72, 44.0, 44.0, 44.0, 44.0],
            ground: 239.72,
        },
        Board {
            look: Segments::ToolbarCompact,
            labels: SPEEDS,
            chosen: 2,
            parts: &[47.72, 40.19, 40.0, 40.0, 40.0],
            ground: 221.91,
        },
        Board {
            look: Segments::Row,
            labels: &["30", "60", "120", "144", "240"],
            chosen: 3,
            parts: &[38.0, 38.0, 38.0, 38.0, 38.83],
            ground: 204.83,
        },
        Board {
            look: Segments::Row,
            labels: &["96", "128", "160", "192 kbps"],
            chosen: 3,
            parts: &[38.0, 38.0, 38.0, 67.66],
            ground: 193.66,
        },
        Board {
            look: Segments::Row,
            labels: &["Dark", "Light", "System"],
            chosen: 0,
            parts: &[43.34, 44.55, 58.8],
            ground: 156.69,
        },
    ];

    /// egui lays Inter's words out up to 2 px narrower than the browser (accepted); a part at its
    /// least width matches exactly.
    const TEXT_SLACK: f32 = 2.0;

    /// The rects of `labels`' parts and the width [`segmented_width`] planned for them.
    fn lay_out(
        look: Segments,
        labels: &'static [&'static str],
        chosen: usize,
    ) -> (Vec<egui::Rect>, f32) {
        let planned = Rc::new(Cell::new(0.0_f32));
        let shared = Rc::clone(&planned);
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 80.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                shared.set(segmented_width(ui, look, labels, chosen));
                let mut current = chosen;
                segmented(ui, look, labels, &mut current);
            });
        harness.run();
        let rects = labels.iter().map(|label| harness.get_by_label(label).rect()).collect();
        (rects, planned.get())
    }

    #[test]
    fn each_look_lays_its_parts_out_as_its_board() {
        let mut off = Vec::new();
        for Board { look, labels, chosen, parts, ground } in BOARDS {
            let (rects, planned) = lay_out(look, labels, chosen);
            for ((label, rect), board) in labels.iter().zip(&rects).zip(parts) {
                let width = rect.width();
                if (width - board).abs() > TEXT_SLACK {
                    off.push(format!("{look:?} {label}: {width} wide, the board's {board}"));
                }
            }
            let (Some(first), Some(last)) = (rects.first(), rects.last()) else {
                panic!("{look:?}: no parts")
            };
            let outer = last.right() - first.left() + 2.0 * tokens::SEGMENT_PAD;
            if (outer - ground).abs() > TEXT_SLACK {
                off.push(format!("{look:?}: the ground {outer} wide, the board's {ground}"));
            }
            assert!((planned - outer).abs() < 0.01, "{look:?}: planned {planned}, laid {outer}");
            let height = match look {
                Segments::Toolbar | Segments::ToolbarCompact => tokens::SEGMENT_ITEM,
                Segments::Row => tokens::SEGMENT_ITEM_COMPACT,
            };
            assert_eq!(first.height(), height, "{look:?}");
        }
        assert!(off.is_empty(), "{off:#?}");
    }

    #[test]
    fn the_tiers_are_at_least_40_wide_with_6_beside_the_words() {
        const TIERS: [&str; 4] = ["2K", "3K", "4K", "Ace"];
        const LONG: &str = "Headshots only";
        let text = Rc::new(Cell::new(0.0_f32));
        let shared = Rc::clone(&text);
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 80.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let mut on = [false, true, true, true];
                segmented_multi(ui, &TIERS, &mut on);
                let mut long = [false];
                segmented_multi(ui, &[LONG], &mut long);
                shared.set(crate::elide::width(ui, LONG, super::words_font(false)));
            });
        harness.run();
        let rects: Vec<egui::Rect> =
            TIERS.iter().map(|label| harness.get_by_label(label).rect()).collect();
        for rect in &rects {
            assert_eq!(rect.width(), 40.0, "the tier parts: {rect:?}");
            assert_eq!(rect.height(), tokens::SEGMENT_ITEM_COMPACT);
        }
        let (Some(first), Some(last)) = (rects.first(), rects.last()) else { panic!("no tiers") };
        let ground = last.right() - first.left() + 2.0 * tokens::SEGMENT_PAD;
        assert_eq!(ground, 172.0, "the Multi-kill ground");
        let words = harness.get_by_label(LONG).rect().width();
        let text = text.get();
        assert!((words - text - 12.0).abs() < 0.01, "6 beside the words: {words} for {text}");
    }
}
