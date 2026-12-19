//! Dropdowns and the library head's square button:
//!
//! - [`header_dropdown`] (`.dd` in the library head, "All games"): 34 high, the control fill, 12
//!   beside the words, the 12 px chevron 8 after them; as wide as its words.
//! - [`panel_dropdown`] (`.dd` in Settings, "AV1"): 32 high and 170 wide by default, the field fill
//!   with the 1 px inset edge, the words at the left, the chevron at the right end. The words stand
//!   on ONE line, never wrapped (not two lines for "The one running the game"): a value that does
//!   not fit the width grows the dropdown, up to the room the parent ui offers (`available_width`
//!   at the call); in a row's right-to-left controls it grows leftwards, so its right edge stays in
//!   the column of controls. Only beyond that room the value ends in an ellipsis, with the whole
//!   value as the tooltip. In a card every panel dropdown takes the card's widest one's width, so
//!   their left edges line up too (`crate::layout::column`).
//!
//! The words have proportional figures ("2 minutes", "20 GB"), as the `font` shorthand of `.dd`
//! sets them.
//! - [`choose`]: either of them with its list: a click opens the context menu below it with one
//!   checked item per option ([`super::menu`]) and a second click closes it again, and the pick
//!   becomes the shown value.
//! - [`HeadButton`] ([`head_button`]): a head's 34 by 34 square on the control fill (the gear,
//!   the filter, the collections rail's button), lit while what it opens stands open, with an
//!   optional count inside its corner.
//!
//! Each is one button for screen readers, a combo box named by what it chooses with the shown
//! value as its value.

use egui::accesskit::Role;
use egui::{Color32, FontId, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, fonts, icons};

use crate::controls::menu::{self, Entry};
use crate::layout::{column, row};

/// The gap between the words and the chevron (`.dd`: 8), and the chevron's room at the right
/// end of a panel dropdown (`padding: 0 10px 0 12px`).
const CHEVRON_GAP: f32 = tokens::SPACE_S;
const PANEL_RIGHT: f32 = tokens::GAP_10;

/// A dropdown's look (module doc).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Look {
    /// The library head's: 34 high, as wide as its words.
    Header,
    /// A settings row's: 32 high, this wide.
    Panel(f32),
}

impl Look {
    /// A settings row's dropdown at 170.
    pub const PANEL: Self = Self::Panel(tokens::PANEL_DROPDOWN_WIDTH);
}

/// The library head's dropdown showing `value`; `name` says what it chooses.
pub fn header_dropdown(ui: &mut Ui, value: &str, name: &str) -> Response {
    button(ui, value, name, Look::Header)
}

/// The width of [`header_dropdown`] showing `value`, to lay out a head before drawing it.
pub fn header_width(ui: &Ui, value: &str) -> f32 {
    let words = text::line(ui, value, words_font(), Color32::PLACEHOLDER, f32::INFINITY);
    2.0 * tokens::SPACE_M + words.size().x + CHEVRON_GAP + tokens::ICON_SMALL
}

/// A settings row's dropdown `width` wide showing `value`; `name` says what it chooses.
pub fn panel_dropdown(ui: &mut Ui, value: &str, name: &str, width: f32) -> Response {
    button(ui, value, name, Look::Panel(width))
}

/// A dropdown in `look` showing `options[*selected]`; a click opens the list below it and a second
/// click closes it, and a pick sets `selected`. True when the user picked another option.
pub fn choose(ui: &mut Ui, look: Look, options: &[&str], selected: &mut usize, name: &str) -> bool {
    let shown = options.get(*selected).copied().unwrap_or_default();
    let owner = button(ui, shown, name, look);
    if owner.clicked() {
        menu::toggle_below(ui, &owner);
    }
    let entries: Vec<Entry<'_>> = options
        .iter()
        .enumerate()
        .map(|(index, option)| Entry::check(option, index == *selected))
        .collect();
    match menu::context_menu(ui, &owner, &entries) {
        Some(index) if index != *selected => {
            *selected = index;
            true
        }
        _ => false,
    }
}

/// A head's 34 by 34 square with `icon` on the control fill (module doc): the gear, the filter, the
/// collections rail's button. Every icon button of a page head is this one.
#[must_use]
pub struct HeadButton<'a> {
    icon: icons::Icon,
    name: &'a str,
    tooltip: &'a str,
    is_lit: bool,
    count: Option<&'a str>,
    value: Option<String>,
}

impl<'a> HeadButton<'a> {
    /// The square with `icon`, named `name`, with `tooltip` (the name and its key) under the
    /// pointer.
    pub fn new(icon: icons::Icon, (name, tooltip): (&'a str, &'a str)) -> Self {
        Self { icon, name, tooltip, is_lit: false, count: None, value: None }
    }

    /// The raised fill while what it opens stands open.
    pub fn lit(mut self, is_lit: bool) -> Self {
        self.is_lit = is_lit;
        self
    }

    /// A small count inside its top right corner ("2" active filters), `None` for none.
    pub fn count(mut self, count: Option<&'a str>) -> Self {
        self.count = count;
        self
    }

    /// The value screen readers hear after its name ("2 active").
    pub fn value(mut self, value: String) -> Self {
        self.value = Some(value);
        self
    }

    /// Draws it; the tooltip stays off while it is lit (it would cover what it opened).
    pub fn show(self, ui: &mut Ui) -> Response {
        let palette = theme::palette(ui.ctx());
        let side = tokens::HEAD_CONTROL;
        let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Button, response.enabled(), self.name);
            info.current_text_value.clone_from(&self.value);
            info
        });
        if ui.is_rect_visible(rect) {
            let at_rest = if self.is_lit { palette.raise } else { palette.control };
            let fill = row::state_fill(ui, &response, at_rest);
            ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, fill);
            let ink = palette.text_control;
            crate::glyph::paint(ui, self.icon, rect.center(), tokens::ICON_LARGE, ink);
            if let Some(count) = self.count {
                paint_count(ui, rect, count);
            }
            crate::focus::ring_control(ui, &response, rect);
        }
        if self.is_lit { response } else { response.on_hover_text(self.tooltip) }
    }
}

/// A head button's count: a round plate in the inverse fill inside the button's top right
/// corner, never over its edge.
fn paint_count(ui: &Ui, rect: egui::Rect, count: &str) {
    let palette = theme::palette(ui.ctx());
    let center =
        pos2(rect.right() - COUNT_RADIUS - COUNT_INSET, rect.top() + COUNT_RADIUS + COUNT_INSET);
    ui.painter().circle_filled(center, COUNT_RADIUS, palette.inverse);
    let galley = text::line(ui, count, TypeRole::Key.font(), palette.on_inverse, f32::INFINITY);
    ui.painter().galley(center - galley.size() / 2.0, galley, palette.on_inverse);
}

/// The count's radius and its room to the button's edges (our own numbers: inside the corner's
/// 8 px radius curve, clear of the 18 px icon's middle).
const COUNT_RADIUS: f32 = 6.0;
const COUNT_INSET: f32 = 2.0;

/// The gear: [`HeadButton`] with `icon`, named `name`, with `tooltip` under the pointer.
pub fn head_button(ui: &mut Ui, icon: icons::Icon, names: (&str, &str)) -> Response {
    HeadButton::new(icon, names).show(ui)
}

fn button(ui: &mut Ui, value: &str, name: &str, look: Look) -> Response {
    let palette = theme::palette(ui.ctx());
    let pad = tokens::SPACE_M;
    let chevron = tokens::ICON_SMALL;
    let (size, room) = match look {
        Look::Header => (vec2(header_width(ui, value), tokens::HEAD_CONTROL), f32::INFINITY),
        Look::Panel(width) => {
            let beside = pad + CHEVRON_GAP + chevron + PANEL_RIGHT;
            let whole = crate::elide::width(ui, value, words_font());
            // Grown to the value, up to the room the parent offers (never below the look's width),
            // and in a card to its widest dropdown (`column`).
            let room = ui.available_width().max(width);
            let fitted = width.max(beside + whole).min(room);
            let width = column::width(ui.ctx(), column::Kind::Dropdown, fitted).min(room);
            (vec2(width, tokens::ROW_CONTROL), (width - beside).max(0.0))
        }
    };
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, response.enabled(), name);
        info.current_text_value = Some(value.to_owned());
        info
    });
    let font = words_font();
    let words = text::line(ui, value, font, palette.text_control, room);
    let is_cut = words.elided;
    if ui.is_rect_visible(rect) {
        let (resting, edge) = match look {
            Look::Header => (palette.control, Stroke::NONE),
            Look::Panel(_) => (palette.field, Stroke::new(1.0, palette.line_strong)),
        };
        let fill = row::state_fill(ui, &response, resting);
        ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, edge, StrokeKind::Inside);
        let top = rect.center().y - words.size().y / 2.0;
        let words_right = rect.left() + pad + words.size().x;
        ui.painter().galley(pos2(rect.left() + pad, top), words, palette.text_control);
        let chevron_x = match look {
            Look::Header => words_right + CHEVRON_GAP + chevron / 2.0,
            Look::Panel(_) => rect.right() - PANEL_RIGHT - chevron / 2.0,
        };
        let center = pos2(chevron_x, rect.center().y);
        crate::glyph::paint(ui, icons::CARET_DOWN, center, chevron, palette.text_control);
        crate::focus::ring_control(ui, &response, rect);
    }
    if is_cut { response.on_hover_text(value) } else { response }
}

/// A dropdown's words: 13 px, 500, with proportional figures ("2 minutes", "20 GB"): the `font`
/// shorthand of `.dd` resets the page's tabular figures (`ui_theme::theme::fonts`).
fn words_font() -> FontId {
    let role = TypeRole::Control;
    FontId::new(role.size(), fonts::proportional_figures(role.weight()))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;

    use egui::epaint::Shape;
    use egui::vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use ui_theme::theme::{icons, tokens};

    use super::{Look, choose, head_button, header_dropdown, panel_dropdown};

    #[test]
    fn a_pick_in_the_list_becomes_the_shown_value() {
        let picked = Rc::new(Cell::new(0_usize));
        let shared = picked.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 300.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                ui.horizontal(|ui| {
                    header_dropdown(ui, "All games", "Game");
                    let mut codec = shared.get();
                    choose(ui, Look::PANEL, &["AV1", "H.264", "HEVC"], &mut codec, "Codec");
                    shared.set(codec);
                    head_button(ui, icons::GEAR, ("Settings", "Settings (Ctrl+,)"));
                });
            });
        harness.run();
        let game = harness.get_by_label("Game").rect();
        assert_eq!(game.height(), tokens::HEAD_CONTROL, "the head's 34");
        let codec = harness.get_by_label("Codec").rect();
        assert_eq!(codec.size(), vec2(tokens::PANEL_DROPDOWN_WIDTH, tokens::ROW_CONTROL));
        assert_eq!(harness.get_by_label("Settings").rect().size(), vec2(34.0, 34.0));
        harness.get_by_label("Codec").click();
        harness.run();
        harness.get_by_label("H.264").click();
        harness.run();
        assert_eq!(picked.get(), 1, "the pick is the new value");
        assert!(harness.query_by_label("HEVC").is_none(), "the pick closes the list");
    }

    /// A click on the dropdown while its list stands open closes the list (it opened again
    /// instead), and the next click opens it again.
    #[test]
    fn a_second_click_on_the_dropdown_closes_its_list() {
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 300.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                let mut codec = 0;
                choose(ui, Look::PANEL, &["AV1", "H.264", "HEVC"], &mut codec, "Codec");
            });
        harness.run();
        for (click, is_open) in [(1, true), (2, false), (3, true)] {
            harness.get_by_label("Codec").click();
            harness.run();
            assert_eq!(harness.query_by_label("HEVC").is_some(), is_open, "click {click}");
        }
    }

    /// The painted galley of `value` and the dropdown labelled `name` in a `size` ui whose
    /// controls run right to left, as a settings row's do.
    fn shown(value: &str, size: egui::Vec2) -> (egui::Rect, Arc<egui::Galley>, bool) {
        let value = value.to_owned();
        let mut harness = Harness::builder()
            .with_size(size)
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    panel_dropdown(ui, &value, "Graphics card", tokens::PANEL_DROPDOWN_WIDTH);
                });
            });
        harness.run();
        let owner = harness.get_by_label("Graphics card").rect();
        let galley = harness.output().shapes.iter().find_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.job.text.starts_with("The one") => {
                Some(Arc::clone(&text.galley))
            }
            _ => None,
        });
        let galley = galley.expect("the value painted");
        let is_cut = galley.elided;
        (owner, galley, is_cut)
    }

    /// "The one running the game" stands on one line, the dropdown grown wider than 170 with its
    /// right edge where it was.
    #[test]
    fn a_long_value_grows_the_dropdown_and_stays_on_one_line() {
        let (owner, galley, is_cut) = shown("The one running the game", vec2(400.0, 100.0));
        assert_eq!(galley.rows.len(), 1, "one line");
        assert!(!is_cut, "not elided");
        assert!(owner.width() > tokens::PANEL_DROPDOWN_WIDTH, "grown: {owner:?}");
        let (short, _, _) = shown("The one", vec2(400.0, 100.0));
        assert_eq!(owner.right(), short.right(), "right edge kept: {owner:?}");
        let chevron_left = owner.right() - 10.0 - tokens::ICON_SMALL;
        let words_right = owner.left() + 12.0 + galley.size().x;
        assert!(words_right < chevron_left, "words end left of the chevron");
    }

    #[test]
    fn a_value_that_fits_keeps_the_boards_width() {
        let (owner, _, is_cut) = shown("The one", vec2(400.0, 100.0));
        assert_eq!(owner.width(), tokens::PANEL_DROPDOWN_WIDTH);
        assert!(!is_cut);
    }

    #[test]
    fn a_value_beyond_the_room_is_elided_on_one_line() {
        let (owner, galley, is_cut) = shown("The one running the game", vec2(150.0, 100.0));
        assert_eq!(galley.rows.len(), 1, "one line");
        assert!(is_cut, "elided");
        assert!(owner.width() <= 170.0 + 0.5, "capped by the room: {owner:?}");
    }
}
