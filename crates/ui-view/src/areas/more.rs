//! "More" at the end of a replaced area: what other add-ons have in parts of it that the
//! replacement shows nowhere, and parts of its own that it left out. A menu lists it by its titles,
//! and the one that is picked opens over the button as it was found out with the area
//! ([`super::composed`]): its view, or for what is no view of its own the part of the app it stands
//! in. One there is no room for rests, and says so. Rows that read the same say whose they are, and
//! those of one add-on where they stand. The menu holds its rows as every other does
//! ([`crate::menu`]): who answers while it is open moves nothing in it, and what is gone by the
//! time it is picked opens nothing else.
//!
//! It belongs to the replacement: while that is only painted, the button rests and nothing is open.

use backspin_contract::area::is_the_apps;
use bsp_i18n::t;
use egui::{Align, Id, Layout, Rect, Response, Ui, UiBuilder, vec2};
use ui_theme::theme::icons;
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::menu::toggle_below;

use super::composed::{LeftOut, Level, Opens};
use super::{At, Next, Spot, Stand, Walk, ask_view, draw_view};
use crate::limits::{self, Refused};
use crate::menu::{self, Line, Whose};
use crate::painter::{Painter, Paints};
use crate::popup;
use crate::stage::eid;

/// The height of the button with the gap before it.
pub(super) const HEIGHT: f32 = tokens::SPACE_XS + tokens::CONTROL_HEIGHT_SMALL;
/// How wide a part of the app stands in the popover, where the window has room for it.
const PART: f32 = 640.0;

/// One of them, with the area it stands in and which part it is there, as a row of the menu says it.
type Name = (Whose, Where);
type Where = (String, Option<usize>);

/// What is open: the add-on, its contribution and where that stands. It stays open while what it is
/// about becomes something else.
type Place = ([String; 2], Where);
type Opened = Option<Place>;

/// How wide a part of the app stands in the popover now.
pub(super) fn width(ui: &Ui) -> f32 {
    PART.min(ui.ctx().content_rect().width() - 4.0 * tokens::SPACE_L)
}

fn id(stand: &Stand<'_>) -> Id {
    eid(stand.at.id).with("more")
}

fn name_of(own: &LeftOut) -> Name {
    (own.added.whose(own.subject.0.clone()), (own.area.clone(), own.part))
}

fn place_of(own: &LeftOut) -> Place {
    let whose = [&own.added.addon, &own.added.contribution.id].map(Clone::clone);
    (whose, (own.area.clone(), own.part))
}

/// Its row in the menu.
fn row(own: &LeftOut, all: &[LeftOut]) -> Line<Name> {
    let line = Line::new(title(own, all), name_of(own));
    match own.opens {
        Opens::Refused => line.because(&limits::words(&Refused::Large, &own.added.addon_name)),
        _ => line,
    }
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
    let row = |own| row(own, left_out);
    let held = menu::held(ui, &response, || [left_out.iter().map(row).collect::<Vec<_>>()]);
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
    let at = at(stand.at, own);
    match &own.opens {
        Opens::Itself(level) => {
            let look = (at.now.palette, at.id_of(level));
            let width = wide(level);
            ask_view(ui, &mut painter.borrowed(), (level, look), width, |d, node, id| {
                walk.view(ui, d, (node, id), width);
            });
        }
        Opens::Part(level) => {
            let mut stand = Stand { at: &at, ..stand.then(Next::Surface) };
            stand.walk_view(ui, painter, (level, part_wide(ui, level)), walk);
        }
        Opens::Area(own) => {
            Stand::new(&mut *stand.surface, &at, own).walk(ui, painter, width(ui), walk);
        }
        Opens::Apps | Opens::Refused => {}
    }
}

/// Where it stands in the popover. A part of the replacement is a view of its own there.
fn at<'s>(at: &'s At<'_>, own: &'s LeftOut) -> At<'s> {
    let (about, game) = &own.subject;
    let at = At::lies_in(at, Spot { area: &own.area, about, game: game.as_deref() });
    let id = own.part.map_or(at.id, |part| at.id.with(("part", part)));
    At { id, ..at }
}

/// How wide a view is in the popover.
fn wide(level: &Level) -> f32 {
    level.node().and_then(|node| node.look.width).unwrap_or(popup::WIDTH)
}

/// The same for a part of the replacement, which may be all the app has there.
fn part_wide(ui: &Ui, level: &Level) -> f32 {
    if level.has_original { width(ui) } else { wide(level) }
}

/// What the user knows it by: its title, with the add-on's name where another one reads the same and
/// the area it stands in where that is of the same add-on.
fn title(own: &LeftOut, all: &[LeftOut]) -> String {
    let (name, title) = (own.added.addon_name.as_str(), own.title.as_str());
    let is_same = |other: &&LeftOut| other.title == title;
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
    if !is_the_apps(name) {
        return last.to_owned();
    }
    let words = match last {
        "player" => t!("areas.player"),
        "trim" => t!("areas.trim"),
        "picture" => t!("areas.picture"),
        "timeline" => t!("areas.timeline"),
        "controls" => t!("areas.controls"),
        "details" => t!("areas.details"),
        "actions" => t!("areas.actions"),
        "clips" => t!("areas.clips"),
        "rail" => t!("areas.rail"),
        "empty" => t!("areas.empty"),
        "filters" => t!("areas.filters"),
        "selection" => t!("areas.selection"),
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
    let at = at(stand.at, own);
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
        Opens::Part(level) => {
            let width = part_wide(ui, level);
            let mut stand = Stand { at: &at, ..stand.then(Next::Surface) };
            let high = stand.view_high(&measuring, painter, level, width);
            frame.show(ctx, vec2(width, high), |ui| {
                stand.view(ui, painter, level, room(ui, high));
            })
        }
        // Its row opens nothing.
        Opens::Refused => true,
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
