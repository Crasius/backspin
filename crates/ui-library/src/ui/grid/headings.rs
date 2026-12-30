//! What stands over the clips: a day's line, the line of an add-on's group or the heading that
//! add-on drew itself, their menus, and the sticky day line.
//!
//! Scrolled down, the sticky day line (44 high, the frame colour at .94 over the tiles, a line
//! under it) names the day at the view's top; the pictures under it show through its .06, though
//! nothing under it takes the pointer.

use backspin_contract::place::Place;
use bsp_model::ids::ClipId;
use egui::{Id, Pos2, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};

use super::super::added::heading::Said;
use super::super::layout::{self, Layout};
use super::super::{PAGE_PADDING, Page, View, added};
use super::clip_at;
use crate::logic::derived::Section;
use crate::logic::groups::{Group, Over};
use crate::logic::words;

/// The sticky day line (44 high, the words 12 under its top, the frame at .94).
pub(super) const BAND_HEIGHT: f32 = 44.0;
const BAND_TOP: f32 = 12.0;
const BAND_ALPHA: f32 = 0.94;
/// Between a heading's name and its count (`gap: 10px`).
const HEADING_GAP: f32 = tokens::GAP_10;
/// Where a line's baseline sits in its height, for Inter (ascent over line height, about).
const BASELINE_SHARE: f32 = 0.8;

/// The headings over section `index`: its day's line where it opens a day, and its group's. Whether
/// a menu of theirs stands open.
pub(super) fn show(
    ui: &Ui,
    page: &Page<'_>,
    view: &mut View<'_>,
    (index, layout, origin): (usize, &Layout, Pos2),
) -> bool {
    let Some(section) = page.derived.sections().get(index) else { return false };
    let mut is_open = false;
    if let Some(rect) = layout.day_rect(index, origin) {
        let day = heading(ui, rect, index, (&section.label, &section.count));
        if section.over == Over::Day {
            is_open |= heading_menu(ui, page, &day, (section, None));
        }
    }
    let Over::Group { group, days } = &section.over else { return is_open };
    let group = page.derived.group_at(*group);
    let (Some(group), Some(rect)) = (group, layout.group_rect(index, origin)) else {
        return is_open;
    };
    let count = section.range.len();
    let said = Said::over(page.places, group, || newest_first(page, section.range.clone()), count);
    if page.filter.game.is_some() && said.heading().single_game_view.is_some() {
        return is_open;
    }
    let game = Some(group.game());
    let words = added::heading::Words {
        addon: &said.added.addon,
        heading: &said.heading(),
        days: days.as_deref(),
        count: &words::clips(count),
        has_menu: page.places.is_some_and(|places| added::menu::has_any(places, Some(&said), game)),
    };
    if let Some(width) = layout.shared_width(index) {
        let y = rect.bottom() + layout::GROUP_GAP / 2.0;
        let line = Stroke::new(1.0, theme::palette(ui.ctx()).line);
        ui.painter().hline(rect.left()..=rect.left() + width, y, line);
    }
    let id = Id::unique(("library group", added::walls::name_of(group), section.day));
    let shown = added::heading::show(ui, (id, rect), &words, view.pictures.as_deref_mut());
    if let Some(more) = shown.1.filter(Response::clicked) {
        let below = Response { rect: more.rect, ..shown.0.clone() };
        ui_widgets::controls::menu::toggle_below(ui, &below);
    }
    is_open | (words.has_menu && heading_menu(ui, page, &shown.0, (section, Some(&said))))
}

/// The heading an add-on drew itself over section `index`, on its game's own wall; its height holds
/// for the next frame. A right click beside its buttons opens the group's menu, as on every other
/// heading. Whether that stands open.
pub(super) fn show_own(
    ui: &mut Ui,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    (index, layout, origin): (usize, &Layout, Pos2),
) -> bool {
    let Some((group, said)) = own_said(page, index) else { return false };
    let Some(rect) = layout.group_rect(index, origin) else { return false };
    let heading = said.heading();
    let Some(alone) = heading.single_game_view.as_deref() else { return false };
    let day = page.derived.sections().get(index).map(|section| section.day);
    let id = Id::unique(("library own heading", added::walls::name_of(&group), day));
    let room = Rect::from_min_size(rect.min, vec2(rect.width(), f32::INFINITY));
    // Under what the add-on draws, so a button of its own keeps its clicks.
    let owner = ui.interact(rect, id.with("menu"), Sense::CLICK);
    let of = (&*said.added, &said.about);
    let height = added::views::draw_under(ui, (id, room), (page, view), of, alone);
    if page.state.added.walls.note_height(&group, height) {
        ui.ctx().request_repaint();
    }
    let section = page.derived.sections().get(index);
    section.is_some_and(|section| heading_menu(ui, page, &owner, (section, Some(&said))))
}

/// The group over section `index` and its words, where it has a heading of its own.
fn own_said(page: &Page<'_>, index: usize) -> Option<(Group, Said)> {
    let section = page.derived.sections().get(index)?;
    let Over::Group { group, .. } = &section.over else { return None };
    let group = page.derived.group_at(*group)?;
    if page.filter.game.is_none() || group.own().heading.single_game_view.is_none() {
        return None;
    }
    let clips = || newest_first(page, section.range.clone());
    Some((group.clone(), Said::over(page.places, group, clips, section.range.len())))
}

/// The clips at `places` of the wall as an add-on is asked about them.
fn newest_first(
    page: &Page<'_>,
    places: std::ops::Range<usize>,
) -> Vec<backspin_contract::clip::ClipId> {
    let mut clips = page.derived.order().get(places).unwrap_or_default().to_vec();
    clips.sort_unstable();
    let ids = clips.into_iter().filter_map(|index| page.model.shown().get(index));
    ids.map(|entry| backspin_contract::clip::ClipId(entry.id.as_u128())).collect()
}

/// The menu of the heading `owner` of `section`; whether it stands open.
fn heading_menu(
    ui: &Ui,
    page: &Page<'_>,
    owner: &Response,
    (section, group): (&Section, Option<&Said>),
) -> bool {
    let Some(places) = page.places else { return false };
    if !owner.secondary_clicked() && !ui_widgets::controls::menu::is_open(ui, owner) {
        return false;
    }
    let clips: Vec<ClipId> =
        section.range.clone().filter_map(|place| clip_at(page, place)).collect();
    let (place, model) = (Place::GroupMenu, page.model);
    let is_saving = clips.iter().any(|clip| model.is_pending(*clip));
    let target = added::menu::Target { places, place, model, clips: &clips, at: None, is_saving };
    added::menu::heading(ui, owner, group, &target)
}

/// A day's heading: its name in 15/600 and its count in 13 px secondary, on one baseline 10
/// apart; a screen reader moves through the wall by its days.
fn heading(ui: &Ui, rect: Rect, section: usize, (label, count): (&str, &str)) -> Response {
    let response = ui.interact(rect, Id::unique(("library day", section)), Sense::CLICK);
    let spoken = format!("{label}, {count}");
    // The widget info gives the node its bounds; a heading is named by its label.
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &spoken));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_label(spoken);
    });
    day_line(ui, rect, (label, count));
    response
}

/// A day's name and count from `rect`'s top left, the count on the name's baseline 10 after it.
fn day_line(ui: &Ui, rect: Rect, (name, count): (&str, &str)) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let palette = theme::palette(ui.ctx());
    let name = text::line(ui, name, TypeRole::Heading.font(), palette.text_primary, rect.width());
    let left = rect.left() + name.size().x + HEADING_GAP;
    let room = (rect.right() - left).max(0.0);
    let count = text::line(ui, count, TypeRole::Body.font(), palette.text_secondary, room);
    // Same family: the baseline sits at the same share of each line's height.
    let down = (name.size().y - count.size().y) * BASELINE_SHARE;
    ui.painter().galley(rect.min, name, palette.text_primary);
    ui.painter().galley(pos2(left, rect.top() + down), count, palette.text_secondary);
}

/// The sticky day line over the wall's top while scrolled down, naming day `day`.
pub(super) fn band(ui: &Ui, wall: Rect, page: &Page<'_>, day: Option<usize>) {
    let Some(section) = day.and_then(|day| page.derived.sections().get(day)) else {
        return;
    };
    let palette = theme::palette(ui.ctx());
    let rect = Rect::from_min_size(wall.min, vec2(wall.width(), BAND_HEIGHT));
    ui.painter().rect_filled(rect, 0, palette.frame.gamma_multiply(BAND_ALPHA));
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, palette.line));
    let line = layout::line_box(TypeRole::Heading.size());
    let words = Rect::from_min_size(
        pos2(rect.left() + PAGE_PADDING, rect.top() + BAND_TOP),
        vec2(rect.width() - 2.0 * PAGE_PADDING, line),
    );
    day_line(ui, words, (&section.label, &section.count));
}
