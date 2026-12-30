//! "More" at the end of a replaced area: what other add-ons have in parts of it that the
//! replacement put nowhere. A menu lists it by its titles, and the one that is picked opens over
//! the button: its view, or for what is no view of its own the part of the app it stands in. Two
//! that read the same say whose they are.

use bsp_i18n::t;
use egui::{Align, Layout, Rect, Response, Ui, UiBuilder, vec2};
use ui_theme::theme::icons;
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::menu::{self, Entry};

use super::composed::{LeftOut, SeenIn};
use super::{At, Now, Spot, Stand, composed};
use crate::painter::Painter;
use crate::places::Standing;
use crate::popup;

/// The height of the button with the gap before it.
pub(super) const HEIGHT: f32 = tokens::SPACE_XS + tokens::CONTROL_HEIGHT_SMALL;
/// How wide a part of the app stands in the popover, where the window has room for it.
const PART: f32 = 640.0;

/// What is open: the add-on and its contribution.
type Opened = Option<(String, String)>;

/// Draws the button at the end of `rect`, and what it opens.
pub(super) fn show(ui: &mut Ui, painter: &mut Painter<'_>, stand: &mut Stand<'_>, rect: Rect) {
    let left_out = &stand.own.left_out;
    let titles: Vec<String> = left_out.iter().map(|own| title(own, left_out)).collect();
    let entries: Vec<Entry<'_>> = titles.iter().map(|own| Entry::item(own)).collect();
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
    let is_it = |(own, _): &(&LeftOut, &String)| {
        opened.as_ref().is_some_and(|(addon, id)| {
            (addon, id) == (&own.added.addon, &own.added.contribution.id)
        })
    };
    let shown = left_out.iter().zip(&titles).find(is_it);
    if shown.is_none_or(|own| over(ui, painter, stand, own, &response)) {
        if shown.is_some() {
            ui.memory_mut(|memory| memory.request_focus(response.id));
        }
        opened = None;
    }
    ui.data_mut(|data| data.insert_temp(id, opened));
}

/// What the user knows it by: its title with the add-on's name where another one reads the same.
fn title(own: &LeftOut, all: &[LeftOut]) -> String {
    let name = own.added.addon_name.as_str();
    let title = own.added.contribution.title.as_str();
    if title.is_empty() {
        return name.to_owned();
    }
    let is_same = |other: &&LeftOut| other.added.contribution.title == title;
    let is_alone = all.iter().filter(is_same).count() == 1;
    if is_alone { title.to_owned() } else { format!("{title} \u{b7} {name}") }
}

/// Draws one of them over the button; whether the user closed it.
fn over(
    ui: &Ui,
    painter: &mut Painter<'_>,
    stand: &mut Stand<'_>,
    (own, title): (&LeftOut, &String),
    button: &Response,
) -> bool {
    let ctx = ui.ctx();
    let (added, about) = (&own.added, &own.about);
    let id = button.id.with(("over", &added.addon, &added.contribution.id));
    let frame = popup::Frame { id, title, anchor: button.rect };
    let measuring = frame.measuring(ctx);
    let nest = &stand.own.nest;
    if own.seen_in == SeenIn::Itself {
        let root = nest.root().map(|own| own.area.as_str());
        let spot = Spot { area: &own.area, about, ..stand.at.spot };
        let at = At::lies_in(stand.at, spot);
        let standing = Standing { id: at.id, root, about, now: at.now.time };
        let seen = painter.places.stands_now(added, &standing).filter(|own| own.since.is_none());
        let Some(node) = seen.as_ref().and_then(|own| composed::view(&own.content)) else {
            return true;
        };
        painter.places.is_heard(nest, added, about);
        let width = node.look.width.unwrap_or(popup::WIDTH);
        let mut painter = painter.inside(nest);
        let high = painter.height(&measuring, (added, about), node, width);
        return frame.show(ctx, vec2(width, high), |ui| painter.node(ui, added, about, node));
    }
    let width = PART.min(ctx.content_rect().width() - 4.0 * tokens::SPACE_L);
    if own.seen_in == SeenIn::Apps {
        let mut painter = painter.inside(nest);
        let high = stand.surface.high(&measuring, &mut painter, &own.area, width);
        return frame.show(ctx, vec2(width, high), |ui| {
            let rect = ui.available_rect_before_wrap();
            let rect = rect.with_max_y(rect.top() + high.min(rect.height()));
            stand.surface.draw(ui, &mut painter, &own.area, rect);
        });
    }
    let here = painter.places.here(&own.area).unwrap_or_default();
    let spot = Spot { area: &own.area, about, ..stand.at.spot };
    let at = At { now: Now::of(&measuring), ..At::lies_in(stand.at, spot) };
    let surface = &mut *stand.surface;
    at.stands(&measuring, painter, surface, (&here, width), |measuring, mut own, painter| {
        let high = own.high(measuring, painter, width);
        frame.show(ctx, vec2(width, high), |ui| {
            let rect = ui.available_rect_before_wrap();
            own.draw(ui, painter, rect.with_max_y(rect.top() + high.min(rect.height())));
        })
    })
}
