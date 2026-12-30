//! "More" at the end of a replaced area: what other add-ons have in parts of it that the
//! replacement put nowhere. A menu lists it by its titles, and the one that is picked opens over
//! the button: its view, or for what is no view of its own the part of the app it stands in.

use backspin_contract::place::Content;
use bsp_i18n::t;
use egui::{Align, Layout, Rect, Response, Ui, UiBuilder, vec2};
use ui_theme::theme::icons;
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::menu::{self, Entry};

use super::levels::LeftOut;
use super::{At, Now, Spot, Stand};
use crate::painter::Painter;
use crate::popup;

/// The height of the button with the gap before it.
pub(super) const HEIGHT: f32 = tokens::SPACE_XS + tokens::CONTROL_HEIGHT_SMALL;
/// How wide a part of the app stands in the popover, where the window has room for it.
const PART: f32 = 640.0;

/// What is open: the add-on and its contribution.
type Opened = Option<(String, String)>;

/// Draws the button at the end of `rect`, and what it opens.
pub(super) fn show(ui: &mut Ui, painter: &mut Painter<'_>, stand: &mut Stand<'_>, rect: Rect) {
    let levels = stand.levels;
    let left_out = &levels.left_out;
    let entries: Vec<Entry<'_>> = left_out.iter().map(|own| Entry::item(title(own))).collect();
    let layout = Layout::right_to_left(Align::Max);
    let id = ui.scope_id().with(("more", stand.at.spot.area));
    let builder = UiBuilder::new().scope_id(id).max_rect(rect).layout(layout);
    let button = Button::subtle(t!("areas.more")).small().with_icon(icons::DOTS_THREE);
    let response = button.tooltip(t!("areas.more_hint")).show(&mut ui.new_child(builder));
    if response.clicked() {
        menu::toggle_below(ui, &response);
    }
    let mut opened: Opened = ui.data(|data| data.get_temp(id)).flatten();
    if let Some(own) = menu::context_menu(ui, &response, &entries).and_then(|at| left_out.get(at)) {
        opened = Some((own.added.addon.clone(), own.added.contribution.id.clone()));
    }
    let is_it = |own: &&LeftOut| {
        opened.as_ref().is_some_and(|(addon, id)| {
            (addon, id) == (&own.added.addon, &own.added.contribution.id)
        })
    };
    let shown = left_out.iter().find(is_it);
    if shown.is_none_or(|own| over(ui, painter, stand, (own, &response))) {
        if shown.is_some() {
            ui.memory_mut(|memory| memory.request_focus(response.id));
        }
        opened = None;
    }
    ui.data_mut(|data| data.insert_temp(id, opened));
}

/// What the user knows it by.
fn title(own: &LeftOut) -> &str {
    let title = own.added.contribution.title.as_str();
    if title.is_empty() { &own.added.addon_name } else { title }
}

/// Draws one of them over the button; whether the user closed it.
fn over(
    ui: &Ui,
    painter: &mut Painter<'_>,
    stand: &mut Stand<'_>,
    (own, button): (&LeftOut, &Response),
) -> bool {
    let ctx = ui.ctx();
    let id = button.id.with(("over", title(own)));
    let frame = popup::Frame { id, title: title(own), anchor: button.rect };
    let measuring = frame.measuring(ctx);
    if own.is_view {
        let content = painter.places.show(&own.added, own.about.clone());
        let Some(Content::View(node)) = content.as_deref() else { return true };
        let width = node.look.width.unwrap_or(popup::WIDTH);
        let high = painter.height(&measuring, (&own.added, &own.about), node, width);
        return frame.show(ctx, vec2(width, high), |ui| {
            painter.node(ui, &own.added, &own.about, node);
        });
    }
    let here = painter.places.here(&own.area).unwrap_or_default();
    let spot = Spot { area: &own.area, about: &own.about, ..stand.at.spot };
    let at = At::inside(Now::of(&measuring), spot, stand.at.nest.clone());
    let width = PART.min(ctx.content_rect().width() - 4.0 * tokens::SPACE_L);
    at.stands(painter, &mut *stand.surface, &here, |mut own, painter| {
        let high = own.high(&measuring, painter, width);
        frame.show(ctx, vec2(width, high), |ui| {
            let rect = ui.available_rect_before_wrap();
            own.draw(ui, painter, rect.with_max_y(rect.top() + high.min(rect.height())));
        })
    })
}
