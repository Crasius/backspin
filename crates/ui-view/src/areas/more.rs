//! "More" at the end of a replaced area: what other add-ons have in parts of it that the
//! replacement put nowhere. A menu lists it by its titles, and the one that is picked opens over
//! the button as it was found out with the area ([`super::composed`]): its view, or for what is no
//! view of its own the part of the app it stands in. Rows that read the same say whose they are, and
//! those of one add-on where they stand. The menu holds its rows as every other does
//! ([`crate::menu`]): who answers while it is open moves nothing in it, and what is gone by the
//! time it is picked opens nothing else.
//!
//! It belongs to the replacement: while that is only painted, the button rests and nothing is open.

use bsp_i18n::t;
use egui::{Align, Id, Layout, Rect, Response, Ui, UiBuilder, vec2};
use ui_theme::theme::icons;
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::menu::toggle_below;

use super::composed::{LeftOut, Opens};
use super::{Stand, Walk, ask_view, draw_view};
use crate::menu::{self, Line, Whose};
use crate::painter::{Painter, Paints};
use crate::popup;
use crate::stage::eid;

/// The height of the button with the gap before it.
pub(super) const HEIGHT: f32 = tokens::SPACE_XS + tokens::CONTROL_HEIGHT_SMALL;
/// How wide a part of the app stands in the popover, where the window has room for it.
const PART: f32 = 640.0;

/// One of them, and the area it stands in, as a row of the menu says it.
type Name = (Whose, String);

/// What is open: the add-on, its contribution and the area that stands in. It stays open while what
/// it is about becomes something else.
type Opened = Option<[String; 3]>;

/// How wide a part of the app stands in the popover now.
pub(super) fn width(ui: &Ui) -> f32 {
    PART.min(ui.ctx().content_rect().width() - 4.0 * tokens::SPACE_L)
}

fn id(stand: &Stand<'_>) -> Id {
    eid(stand.at.id).with("more")
}

fn name_of(own: &LeftOut) -> Name {
    (own.added.whose(own.about.clone()), own.area.clone())
}

fn place_of(own: &LeftOut) -> [String; 3] {
    [&own.added.addon, &own.added.contribution.id, &own.area].map(Clone::clone)
}

/// Draws the button at the end of `rect`, and what it opens.
pub(super) fn show(
    ui: &mut Ui,
    painter: &mut Painter<'_>,
    stand: &mut Stand<'_>,
    (rect, is_resting): (Rect, bool),
) {
    let (id, left_out) = (id(stand), &stand.own.left_out);
    let is_resting = is_resting || painter.paints != Paints::All;
    let layout = Layout::right_to_left(Align::Max);
    let builder = UiBuilder::new().scope_id(id).max_rect(rect).layout(layout);
    let mut line = ui.new_child(builder);
    if is_resting {
        line.visuals_mut().disabled_alpha = 1.0;
        line.disable();
    }
    let button = Button::subtle(t!("areas.more")).small().with_icon(icons::DOTS_THREE);
    let response = button.tooltip(t!("areas.more_hint")).show(&mut line);
    if is_resting {
        return;
    }
    if response.clicked() {
        toggle_below(ui, &response);
    }
    let line = |own| Line::new(title(own, left_out), name_of(own));
    let held = menu::held(ui, &response, || [left_out.iter().map(line).collect::<Vec<_>>()]);
    let picked = held.and_then(|held| menu::show(ui, &response, &*held.what));
    let mut opened: Opened = ui.data(|data| data.get_temp(id)).flatten();
    if let Some(name) = picked {
        match left_out.iter().find(|own| name_of(own) == name) {
            Some(own) => opened = Some(place_of(own)),
            None => painter.places.says_gone(&name.0.addon),
        }
    }
    let shown = left_out.iter().find(|own| opened.as_ref() == Some(&place_of(own)));
    if shown.is_none_or(|own| over(ui, painter, stand, own, &response)) {
        if shown.is_some() {
            ui.memory_mut(|memory| memory.request_focus(response.id));
        }
        opened = None;
    }
    ui.data_mut(|data| data.insert_temp(id, opened));
}

/// Goes with `walk` through what is open.
pub(super) fn go(ui: &Ui, painter: &mut Painter<'_>, stand: &mut Stand<'_>, walk: &mut Walk<'_>) {
    let opened: Opened = ui.data(|data| data.get_temp(id(stand))).flatten();
    let Some(opened) = opened else { return };
    let Some(own) = stand.own.left_out.iter().find(|own| place_of(own) == opened) else { return };
    let at = stand.at.leaves_out(&own.area, &own.about);
    match &own.opens {
        Opens::Itself(level) => {
            let look = (at.now.palette, at.id_of(level));
            let width = wide(level);
            ask_view(ui, &mut painter.borrowed(), (level, look), width, |d, node, id| {
                walk.view(ui, d, (node, id), width);
            });
        }
        Opens::Area(own) => {
            Stand::new(&mut *stand.surface, &at, own).walk(ui, painter, width(ui), walk);
        }
        Opens::Apps => {}
    }
}

/// How wide a view is in the popover.
fn wide(level: &super::Level) -> f32 {
    level.node().and_then(|node| node.look.width).unwrap_or(popup::WIDTH)
}

/// What the user knows it by: its title, with the add-on's name where another one reads the same and
/// the area it stands in where that is of the same add-on.
fn title(own: &LeftOut, all: &[LeftOut]) -> String {
    let name = own.added.addon_name.as_str();
    let title = own.added.contribution.title.as_str();
    let is_same = |other: &&LeftOut| other.added.contribution.title == title;
    let of_it = all.iter().filter(is_same).filter(|other| other.added.addon == own.added.addon);
    let mut words = vec![title];
    if title.is_empty() || all.iter().filter(is_same).count() > 1 {
        words.push(name);
    }
    let place = area(&own.area);
    if of_it.count() > 1 {
        words.push(&place);
    }
    words.retain(|own| !own.is_empty());
    words.join(" \u{b7} ")
}

/// What the user calls the area `name`. One of an add-on has no words but its name.
pub(super) fn area(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    let words = match name {
        "backspin/player/picture" => t!("areas.picture"),
        "backspin/player/timeline" => t!("areas.timeline"),
        "backspin/player/controls" => t!("areas.controls"),
        "backspin/player/details" => t!("areas.details"),
        "backspin/player/actions" => t!("areas.actions"),
        _ => last,
    };
    words.to_owned()
}

/// Draws one of them over the button; whether the user closed it.
fn over(
    ui: &Ui,
    painter: &mut Painter<'_>,
    stand: &mut Stand<'_>,
    own: &LeftOut,
    button: &Response,
) -> bool {
    let ctx = ui.ctx();
    let title = title(own, &stand.own.left_out);
    let id = button.id.with(("over", place_of(own)));
    let frame = popup::Frame { id, title: &title, anchor: button.rect };
    let measuring = frame.measuring(ctx);
    let at = stand.at.leaves_out(&own.area, &own.about);
    // As high as it is, or as the window lets it be.
    let room = |ui: &Ui, high: f32| {
        let rect = ui.available_rect_before_wrap();
        rect.with_max_y(rect.top() + high.min(rect.height()))
    };
    match &own.opens {
        Opens::Itself(level) => {
            let (width, look) = (wide(level), (at.now.palette, at.id_of(level)));
            let mut painter = painter.borrowed();
            let high = ask_view(&measuring, &mut painter, (level, look), width, |d, node, id| {
                d.high(&measuring, node, id, width)
            });
            frame.show(ctx, vec2(width, high), |ui| {
                draw_view(ui, &mut painter, (level, &at), room(ui, high));
            })
        }
        Opens::Area(own) => {
            let mut own = Stand::new(&mut *stand.surface, &at, own);
            let high = own.high(&measuring, painter, width(ui));
            frame.show(ctx, vec2(width(ui), high), |ui| own.draw(ui, painter, room(ui, high)))
        }
        Opens::Apps => {
            let mut painter = painter.inside(&stand.own.nest);
            let high = stand.surface.high(&measuring, &mut painter, &own.area, width(ui));
            frame.show(ctx, vec2(width(ui), high), |ui| {
                stand.surface.draw(ui, &mut painter, &own.area, room(ui, high));
            })
        }
    }
}
