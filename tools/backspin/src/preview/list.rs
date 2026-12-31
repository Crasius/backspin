//! The views there are, on the left: those of each add-on under its name, then the kit's.

use egui::accesskit::Role;
use egui::{Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::{self, tokens, tokens::TypeRole};
use ui_widgets::elide;
use ui_widgets::focus;
use ui_widgets::layout::row;

use super::desk::Group;

/// Which view is shown: by its group and its name, so it is the same one after a save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Chosen {
    pub group: usize,
    pub name: String,
}

const PAD: f32 = tokens::SPACE_M;

/// Draws the list in the room of `ui`; the view that was picked.
pub(super) fn list(ui: &mut Ui, groups: &[Group], chosen: Option<&Chosen>) -> Option<Chosen> {
    let mut picked = None;
    let area = egui::ScrollArea::vertical().id_salt("views").auto_shrink(false);
    area.show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        ui.add_space(tokens::SPACE_S);
        for (group, own) in groups.iter().enumerate() {
            head(ui, &own.author.name);
            if own.views.is_empty() {
                let words = if own.is_ready { "No views yet" } else { "Building" };
                quiet(ui, words);
            }
            for view in &own.views {
                let is_chosen =
                    chosen.is_some_and(|now| now.group == group && now.name == view.name);
                if line(ui, &view.name, is_chosen) {
                    picked = Some(Chosen { group, name: view.name.clone() });
                }
            }
            ui.add_space(tokens::SPACE_L);
        }
    });
    picked
}

fn head(ui: &mut Ui, words: &str) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    place(ui, words, TypeRole::Section, ink);
}

fn quiet(ui: &mut Ui, words: &str) {
    let ink = theme::palette(ui.ctx()).text_faint;
    place(ui, words, TypeRole::Body, ink);
}

/// Words on the column every name of the list stands in.
fn place(ui: &mut Ui, words: &str, role: TypeRole, ink: egui::Color32) {
    let size = vec2(ui.available_width(), tokens::DETAIL_ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    let inner = rect.shrink2(vec2(PAD + tokens::SPACE_S, 0.0));
    let own = text::line(ui, words, role.font(), ink, inner.width());
    let at = pos2(inner.left(), inner.center().y - own.size().y / 2.0);
    ui.painter().galley(at, own, ink);
}

fn line(ui: &mut Ui, name: &str, is_chosen: bool) -> bool {
    let palette = theme::palette(ui.ctx());
    let size = vec2(ui.available_width(), tokens::DETAIL_ROW);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let plate = rect.shrink2(vec2(PAD, 1.0));
    let response = ui.interact(plate, ui.make_persistent_id(("view", name)), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, is_chosen, name));
    let ground = if is_chosen { palette.raise } else { egui::Color32::TRANSPARENT };
    let fill = row::state_fill(ui, &response, ground);
    ui.painter().rect_filled(plate, tokens::RADIUS_SMALL, fill);
    focus::ring_inside(ui, &response, plate, tokens::RADIUS_SMALL);
    let ink = if is_chosen { palette.text_strong } else { palette.text_control };
    let inner = plate.shrink2(vec2(tokens::SPACE_S, 0.0));
    let words = text::line(ui, name, TypeRole::Body.font(), ink, inner.width());
    let is_cut = words.elided;
    let at = pos2(inner.left(), inner.center().y - words.size().y / 2.0);
    ui.painter().galley(at, words, ink);
    let is_picked = response.clicked();
    if is_cut {
        response.on_hover_text(name);
    }
    is_picked
}

/// The name of what is shown, over the line of a group's own name.
pub(super) fn title(ui: &mut Ui, name: &str, room: f32) {
    let ink = theme::palette(ui.ctx()).text_primary;
    elide::line(ui, name, TypeRole::Heading.font(), ink, room);
}
