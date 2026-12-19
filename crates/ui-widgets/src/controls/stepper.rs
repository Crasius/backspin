//! The stepper (`.stp`): "− value +" in one control of a row's height (32, the ladder's
//! `tokens::ROW_CONTROL`), the field fill with the 1 px inset edge, square minus and plus cells
//! parted from the value by the same edge inside each cell (the minus cell's last pixel column, the
//! plus cell's first), the value centred in 14/600, the signs as the app's minus and plus icons.
//! Each sign is its own button (named by the caller: "Start one frame earlier"); the value is read
//! as the control's value. The width the caller asks for is the least: a stepper grows to show its
//! value whole, up to the room its row leaves ("1000 kb/s" was cut to "1000 kb…" at 150 px), and in
//! a card as wide as the card's widest stepper, so their left edges line up ([`mod@column`]). A
//! number the user may also type is [`super::number`]. [`read_only`] is `.stp.ro`: the value alone
//! in the same place, no fill and no edges (Trim's Length), so the column of values lines up.

use egui::accesskit::Role;
use egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette};

use crate::layout::{column, row};

/// The signs' icons: a 16/600 minus and plus draw about 9 wide, the icons' bars span 14 of their
/// 24 units.
const SIGN: f32 = 16.0;
/// The least room between the value and each cell's edge (our own number).
const VALUE_PAD: f32 = tokens::SPACE_S;
/// The minus and plus cells: squares of the control's height.
pub(crate) const CELL: f32 = tokens::ROW_CONTROL;

/// What a [`stepper`] answered: its two buttons.
pub struct Stepper {
    pub less: Response,
    pub more: Response,
}

/// A stepper `width` wide showing `value`; `less` and `more` name its buttons.
pub fn stepper(ui: &mut Ui, value: &str, (less, more): (&str, &str), width: f32) -> Stepper {
    let palette = theme::palette(ui.ctx());
    let width = fitted_width(ui, value, width, &palette);
    let (rect, frame) = ui.allocate_exact_size(vec2(width, tokens::ROW_CONTROL), Sense::hover());
    frame.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::SpinButton, true, value);
        info.current_text_value = Some(value.to_owned());
        info
    });
    let stepper = cells(ui, (frame.id, rect), (less, more), &palette);
    if ui.is_rect_visible(rect) {
        paint_value(ui, rect, value, &palette);
    }
    stepper
}

/// The frame, the edges and the two sign buttons of a stepper at `rect` under `id`, without its
/// value (a typed number puts its editor there, `super::number`).
pub(crate) fn cells(
    ui: &Ui,
    (id, rect): (egui::Id, Rect),
    (less, more): (&str, &str),
    palette: &Palette,
) -> Stepper {
    let cell = CELL;
    let minus = Rect::from_min_max(rect.min, pos2(rect.left() + cell, rect.bottom()));
    let plus = Rect::from_min_max(pos2(rect.right() - cell, rect.top()), rect.max);
    let less = sign(ui, (id.with("less"), minus), less);
    let more = sign(ui, (id.with("more"), plus), more);
    if ui.is_rect_visible(rect) {
        let edge = Stroke::new(1.0, palette.line_strong);
        ui.painter().rect(rect, tokens::RADIUS_CONTROL, palette.field, edge, StrokeKind::Inside);
        // Each cell's 1 px border is inside its square (`border-right` and `border-left`): the minus
        // cell's last pixel and the plus cell's first, its sign centred on the rest beside it.
        let (minus_sign, plus_sign) =
            (minus.with_max_x(minus.right() - 1.0), plus.with_min_x(plus.left() + 1.0));
        let signs = [(&less, minus_sign, icons::MINUS), (&more, plus_sign, icons::PLUS)];
        for (response, cell_rect, icon) in signs {
            paint_sign(ui, response, cell_rect, icon, palette);
        }
        ui.painter().vline(minus.right() - 0.5, rect.y_range(), edge);
        ui.painter().vline(plus.left() + 0.5, rect.y_range(), edge);
        for (response, cell_rect) in [(&less, minus), (&more, plus)] {
            crate::focus::ring_inside(ui, response, cell_rect, tokens::RADIUS_CONTROL);
        }
    }
    Stepper { less, more }
}

/// The value alone where a stepper would show it (module doc).
pub fn read_only(ui: &mut Ui, value: &str, width: f32) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(width, tokens::ROW_CONTROL), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, value));
    if ui.is_rect_visible(rect) {
        paint_value(ui, rect, value, &palette);
    }
    response
}

fn sign(ui: &Ui, (id, rect): (egui::Id, Rect), name: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), name));
    response.on_hover_text(name)
}

fn paint_sign(ui: &Ui, response: &Response, rect: Rect, icon: Icon, palette: &Palette) {
    let fill = row::state_fill(ui, response, Color32::TRANSPARENT);
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect.shrink(1.0), tokens::RADIUS_CONTROL - 1, fill);
    }
    crate::glyph::paint(ui, icon, rect.center(), SIGN, palette.text_control);
}

/// The width of a stepper asked to be `width` wide (module doc): wide enough to show `value`
/// whole between its cells, within the room `ui` has left less what a row's label keeps beside
/// it ([`tokens::ROW_LABEL_KEEP`]), and as wide as the widest stepper of its card
/// ([`mod@column`]).
pub(crate) fn fitted_width(ui: &Ui, value: &str, width: f32, palette: &Palette) -> f32 {
    let words = text::line(ui, value, value_font(), palette.text_primary, f32::INFINITY).size().x;
    let needed = (words + 2.0 * (CELL + VALUE_PAD)).ceil();
    let room = ui.available_width() - tokens::ROW_LABEL_KEEP;
    let fitted = width.max(needed.min(room));
    column::width(ui.ctx(), column::Kind::Stepper, fitted).min(fitted.max(room))
}

pub(crate) fn value_font() -> egui::FontId {
    egui::FontId::new(TypeRole::Label.size(), TypeRole::Heading.family())
}

fn paint_value(ui: &Ui, rect: Rect, value: &str, palette: &Palette) {
    let font = value_font();
    let room = rect.width() - 2.0 * CELL;
    let galley = text::line(ui, value, font, palette.text_primary, room.max(0.0));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, palette.text_primary);
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::epaint::Shape;
    use egui::vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use ui_theme::theme::tokens;

    use super::{read_only, stepper};

    /// Regression: Cloud storage's quiet-rate stepper showed "1000 kb…".
    #[test]
    fn a_stepper_grows_to_show_its_value_whole() {
        let value = "1000 kbit/s at most";
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 80.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                stepper(ui, value, ("Lower", "Higher"), 150.0);
            });
        harness.run();
        let width = harness.get_by_label(value).rect().width();
        let whole = harness.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Text(text)
                    if text.galley.text() == value && !text.galley.elided)
        });
        assert!(whole && width > 150.0, "the value whole in a wider stepper: {width}");
    }

    #[test]
    fn each_sign_is_its_own_button_and_the_value_column_lines_up() {
        let frames = Rc::new(Cell::new(0_i32));
        let shared = frames.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 160.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let names = ("Start one frame earlier", "Start one frame later");
                let start = stepper(ui, "0:12.40", names, 180.0);
                if start.less.clicked() {
                    shared.set(shared.get() - 1);
                }
                if start.more.clicked() {
                    shared.set(shared.get() + 1);
                }
                read_only(ui, "0:28.70", 180.0);
            });
        harness.run();
        harness.get_by_label("Start one frame later").click();
        harness.run();
        harness.get_by_label("Start one frame later").click();
        harness.get_by_label("Start one frame earlier").click();
        harness.run();
        assert_eq!(frames.get(), 1);
        let control = harness.get_by_label("0:12.40").rect();
        let length = harness.get_by_label("0:28.70").rect();
        assert_eq!(control.height(), tokens::ROW_CONTROL, "one control of a row's height");
        assert_eq!(control.center().x, length.center().x, "the values line up");
        // The dividers on the cells' own pixels.
        let mut dividers: Vec<f32> = harness
            .output()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::LineSegment { points, .. }
                    if points[0].x.total_cmp(&points[1].x).is_eq() =>
                {
                    Some(points[0].x)
                }
                _ => None,
            })
            .collect();
        dividers.sort_by(f32::total_cmp);
        let (left, right) = (control.left(), control.right());
        let inner = super::CELL - 0.5;
        assert_eq!(dividers, [left + inner, right - inner], "the cells' own last and first pixels");
    }
}
