//! The head's View button: how the wall looks, beside what it shows (`crate::ui::filters`). Its popup
//! holds the clips or the match history (`crate::ui::collections::history`) where an add-on knows one, the clip size (General > Library > Tile size, as Ctrl+wheel steps it) and, where the wall
//! stands by matches, whether each match is one line (`crate::ui::grid::line`). Both show at once behind
//! the popup and are saved as the settings they are.

use bsp_i18n::t;
use bsp_model::settings::{LibraryGroups, TileSize};
use egui::{Align, Id, Layout, Popup, PopupCloseBehavior, RichText, Ui, vec2};
use ui_theme::pointer;
use ui_theme::theme::style::popup_frame;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::dropdown::HeadButton;
use ui_widgets::controls::tabs::{self, Segments};
use ui_widgets::controls::{slider, toggles};

use crate::ui::collections::history;
use crate::ui::layout::float;
use crate::ui::{Action, Page};

/// The popup's inner width: "Partidas en una línea" with its switch, and a slider with its words
/// (our own).
const WIDTH: f32 = 380.0;

/// The button and its popup while open; what the user chose waits for the page ([`Page`]'s state).
pub(super) fn button(ui: &mut Ui, page: &mut Page<'_>) {
    let library = page.state.library;
    let is_history = history::is_open(page);
    let has_history = page.history.count() > 0;
    let mut picked = usize::from(is_history);
    let mut chosen = Vec::new();
    let id = Id::unique("library look");
    let is_open = Popup::is_id_open(ui.ctx(), id);
    let words = (t!("look.button"), t!("look.name"));
    let owner = HeadButton::new(icons::SLIDERS_HORIZONTAL, words).lit(is_open).show(ui);
    let palette = theme::palette(ui.ctx());
    let shown = Popup::from_toggle_button_response(&owner)
        .id(id)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .frame(popup_frame(&palette).inner_margin(tokens::SPACE_M))
        .show(|ui| {
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing = vec2(tokens::SPACE_S, tokens::SPACE_XS);
            if has_history {
                row(ui, t!("look.shows"), |ui| {
                    let names = [t!("wall.name"), t!("history.title")];
                    tabs::segmented(ui, Segments::Row, &names, &mut picked);
                });
            }
            if is_history {
                return;
            }
            row(ui, t!("look.size"), |ui| {
                let at = TileSize::ALL.iter().position(|size| *size == library.tile_size);
                let mut value = float(at.unwrap_or(2));
                let last = float(TileSize::ALL.len() - 1);
                let name = |value: f32| size_at(value).label().to_owned();
                slider::slider(ui, &mut value, (0.0..=last, 1.0), t!("look.size"), name);
                if size_at(value) != library.tile_size {
                    chosen.push(Action::TileSize(size_at(value)));
                }
            });
            if library.groups == LibraryGroups::Match {
                row(ui, t!("look.line"), |ui| {
                    let mut is_line = library.match_line;
                    if toggles::switch(ui, &mut is_line, t!("look.line")).changed()
                        || is_line != library.match_line
                    {
                        chosen.push(Action::MatchLine(is_line));
                    }
                });
            }
        });
    if let Some(shown) = shown
        && pointer::closes_popup(ui.ctx(), shown.response.rect, Some(owner.rect))
    {
        Popup::close_id(ui.ctx(), id);
    }
    page.state.looks.append(&mut chosen);
    if (picked == 1) != is_history {
        page.state.history.set_open(picked == 1);
        ui.ctx().request_repaint();
    }
}

/// One choice: its words at the left, its control at the right.
fn row(ui: &mut Ui, words: &str, control: impl FnOnce(&mut Ui)) {
    let palette = theme::palette(ui.ctx());
    let size = vec2(ui.available_width(), tokens::ROW_CONTROL);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.label(RichText::new(words).font(TypeRole::Label.font()).color(palette.text_primary));
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
}

/// The size at the slider's `value`.
fn size_at(value: f32) -> TileSize {
    let sizes = TileSize::ALL.iter().enumerate();
    let nearest = sizes
        .min_by(|(a, _), (b, _)| (float(*a) - value).abs().total_cmp(&(float(*b) - value).abs()));
    nearest.map_or(TileSize::Medium, |(_, size)| *size)
}
