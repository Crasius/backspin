//! Quick plates: round icon buttons that stand on a clip's own picture (`.quick`, `.qbtn`), a row
//! of them at the picture's top right. Each is the dark frame colour at [`ALPHA`] under its icon,
//! opaque under the pointer, and eases in with the picture's `shown`.
//!
//! - **Ink.** Everything on a plate takes the dark palette's ink in both themes: it sits on the
//!   clip's picture, not on a surface of the app.
//! - **Focus.** A plate takes clicks but no keyboard focus: the card it sits on is one stop, and
//!   the card's keys reach the plates' actions (F, Shift+F10), so Tab never walks a grid twice.
//! - **Names.** Each plate is a button for screen readers with its own name; one that switches
//!   something (Favourite) is a toggled button.

use egui::accesskit::Role;
use egui::{Color32, Id, Rect, Response, Sense, Ui, Vec2, WidgetInfo, pos2};
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::{self, tokens};

/// A plate's side, its distance from the picture's edges and the gap between two plates.
pub const SIZE: f32 = tokens::ROW_CONTROL;
const INSET: f32 = tokens::SPACE_S;
const GAP: f32 = 6.0;
/// How strongly the dark ground covers the picture under a plate at rest (`.qbtn`, and the time
/// on a hover preview, `.pic-time`).
pub const ALPHA: f32 = 0.78;

/// One plate: its icon, its name for screen readers, its tooltip, and whether it is on (`None`
/// for a plain action).
#[derive(Clone, Copy, Debug)]
pub struct Plate<'a> {
    pub icon: Icon,
    pub name: &'a str,
    pub tooltip: &'a str,
    pub is_on: Option<bool>,
}

/// The dark ground of a plate, from [`ALPHA`] at rest to opaque at `hover` 1.
pub fn ground(hover: f32) -> Color32 {
    theme::DARK.frame.gamma_multiply(ALPHA + (1.0 - ALPHA) * hover)
}

/// Where `N` plates stand on `frame`: a row ending at its top right, the last one rightmost.
pub fn rects<const N: usize>(frame: Rect) -> [Rect; N] {
    let right = frame.right() - INSET;
    let count = u16::try_from(N).unwrap_or(u16::MAX);
    std::array::from_fn(|index| {
        let from_right = f32::from(count) - 1.0 - f32::from(u16::try_from(index).unwrap_or(0));
        let left = right - SIZE - from_right * (SIZE + GAP);
        Rect::from_min_size(pos2(left, frame.top() + INSET), Vec2::splat(SIZE))
    })
}

/// The row of `plates` on `frame` at `shown` (0 to 1 while they ease in); `id` is the card's,
/// each plate's id derives from it and the plate's place, so a name that changes keeps its
/// plate's hover. The plates' responses, in order; a click is theirs.
pub fn row<const N: usize>(
    ui: &Ui,
    (id, frame): (Id, Rect),
    plates: [Plate<'_>; N],
    shown: f32,
) -> [Response; N] {
    let slots = rects::<N>(frame);
    let mut index = 0_usize;
    plates.map(|plate| {
        let rect = slots.get(index).copied().unwrap_or(Rect::NOTHING);
        let plate_id = id.with(("quick plate", index));
        index += 1;
        one(ui, (plate_id, rect), &plate, shown)
    })
}

fn one(ui: &Ui, (id, rect): (Id, Rect), plate: &Plate<'_>, shown: f32) -> Response {
    let response = ui.interact(rect, id, Sense::CLICK);
    response.widget_info(|| match plate.is_on {
        Some(is_on) => WidgetInfo::selected(Role::Button, true, is_on, plate.name),
        None => WidgetInfo::labeled(Role::Button, true, plate.name),
    });
    if ui.is_rect_visible(rect) {
        let hover = crate::layout::row::hover_amount(ui, &response);
        ui.painter().rect_filled(rect, tokens::RADIUS_PILL, ground(hover).gamma_multiply(shown));
        let icon = plate.icon.lit(plate.is_on == Some(true));
        let ink = theme::DARK.text_primary.gamma_multiply(shown);
        crate::glyph::paint(ui, icon, rect.center(), icons::SIZE, ink);
    }
    response.on_hover_text(plate.tooltip)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::accesskit::Toggled;
    use egui::{Id, Rect, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use ui_theme::theme::icons;

    use super::{Plate, SIZE, rects, row};

    #[test]
    fn plates_stand_in_a_row_at_the_top_right_and_take_no_focus() {
        let frame = Rect::from_min_size(pos2(20.0, 20.0), vec2(320.0, 180.0));
        let [favourite, more] = rects::<2>(frame);
        assert_eq!(more.right(), frame.right() - 8.0, "the last plate is rightmost");
        assert_eq!(more.top(), frame.top() + 8.0);
        assert_eq!(favourite.right(), more.left() - 6.0, "6 points apart");
        assert_eq!(favourite.size(), vec2(SIZE, SIZE));
        let clicks = Rc::new(Cell::new(0));
        let counted = clicks.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 240.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let plates = [
                    Plate {
                        icon: icons::STAR,
                        name: "Favourite",
                        tooltip: "Add to favourites (F)",
                        is_on: Some(true),
                    },
                    Plate { icon: icons::DOTS_THREE, name: "More", tooltip: "More", is_on: None },
                ];
                let [_, more] = row(ui, (Id::unique("card"), frame), plates, 1.0);
                if more.clicked() {
                    counted.set(counted.get() + 1);
                }
            });
        harness.run();
        let favourite_node = harness.get_by_label("Favourite");
        assert_eq!(favourite_node.accesskit_node().toggled(), Some(Toggled::True));
        assert_eq!(favourite_node.rect(), favourite);
        harness.get_by_label("More").click();
        harness.run();
        assert_eq!(clicks.get(), 1);
        harness.key_press(egui::Key::Tab);
        harness.run();
        assert_eq!(harness.ctx.memory(egui::Memory::focused), None, "plates are no tab stops");
    }
}
