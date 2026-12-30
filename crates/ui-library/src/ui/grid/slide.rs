//! A group whose clips stand in one line that slides sideways: by a wheel that turns sideways, by
//! Shift and the wheel, and by the arrows over its ends. An arrow stands wherever clips lie
//! beyond that end, also without the pointer: the line may end with a whole tile, and nothing else
//! would say that there are more. The clip with the keyboard slides into view by itself.

use egui::{Id, Pos2, Rect, Ui, Vec2, pos2};
use ui_theme::theme::{icons, motion};

use super::super::layout::{self, Layout};
use super::super::{added, picture};
use crate::logic::groups::Over;
use crate::ui::Page;

/// The arrows' room from the line's ends.
const INSET: f32 = ui_theme::theme::tokens::SPACE_S;

/// Slides the line of section `index` as the user asks, and draws its arrows over the tiles.
pub(super) fn show(ui: &Ui, page: &mut Page<'_>, layout: &Layout, (index, origin): (usize, Pos2)) {
    let Some((rect, needs)) = layout.line_rect(index, origin) else { return };
    let Some(Over::Group { group, .. }) =
        page.derived.sections().get(index).map(|section| &section.over)
    else {
        return;
    };
    let Some(name) = page.derived.group_at(*group).map(added::walls::name_of) else { return };
    let most = (needs - rect.width()).max(0.0);
    let slid = page.state.grid.slid.get(&name).copied().unwrap_or_default();
    let mut to = slid;
    let is_pointed = ui.is_enabled() && ui.rect_contains_pointer(rect);
    if is_pointed {
        to -= ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.x));
    }
    if let Some(focused) = page.state.grid.focused(ui.ctx())
        && let Some(place) = page.derived.place(focused)
        && layout.section_of(place) == Some(index)
        && let Some((tile, _)) = layout.tile_rect(place, origin)
        && ui_widgets::focus::is_visible(ui.ctx())
    {
        to += (tile.right() - rect.right()).max(0.0) - (rect.left() - tile.left()).max(0.0);
    }
    let id = Id::unique(("library line", name));
    // One row of tiles less one, so the last one seen stays in view.
    let step = rect.width() - layout.tile_size().x - layout::GAP;
    let size = Vec2::splat(picture::PLATE);
    let left = Rect::from_min_size(pos2(rect.left() + INSET, rect.center().y - size.y / 2.0), size);
    let right = left.translate(egui::vec2(rect.width() - 2.0 * INSET - size.x, 0.0));
    let arrow = |side: &str, at: Rect, icon, name| {
        picture::plate(ui, id.with(side), at, (icon, false), name).clicked()
    };
    if slid > 0.5 && arrow("left", left, icons::CARET_LEFT, bsp_i18n::t!("group.slide_left")) {
        page.state.grid.sliding.insert(name, slid - step);
    }
    if slid < most - 0.5
        && arrow("right", right, icons::CARET_RIGHT, bsp_i18n::t!("group.slide_right"))
    {
        page.state.grid.sliding.insert(name, slid + step);
    }
    if (to - slid).abs() > f32::EPSILON {
        page.state.grid.sliding.remove(&name);
    } else if let Some(&aim) = page.state.grid.sliding.get(&name) {
        let aim = aim.clamp(0.0, most);
        to = motion::glide(ui.ctx(), id, aim, motion::MEDIUM);
        if (to - aim).abs() < 0.5 {
            to = aim;
            page.state.grid.sliding.remove(&name);
        }
    } else {
        // Keeps the glide's start where the line stands.
        motion::glide(ui.ctx(), id, slid, 0.0);
    }
    let to = to.clamp(0.0, most);
    if (to - slid).abs() > f32::EPSILON {
        page.state.grid.slid.insert(name, to);
        page.state.grid.slid_version += 1;
        ui.ctx().request_repaint();
    }
}
