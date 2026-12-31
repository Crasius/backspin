//! The list of all that lies over the picture, a line each, the topmost first: the layers add-ons draw and the
//! user's own pictures and videos, and under them what the user can add. The clip's section in the editor and
//! the settings' inspector draw the same one.
//!
//! - **A line** has a small picture, the name and the switch, and a click on it selects the part, whose options
//!   the caller shows ([`crate::panel`]).
//! - **The switch says what shows.** A layer an add-on draws needs the overlay's own switch too
//!   ([`LayerOf::is_on`]); switching one on where that is off switches it on, and those that were not seen stay
//!   so.
//! - **What a line cannot show** it says after the name: a layer of keys on a clip that recorded none, whose
//!   switch is dead then, and a picture whose file is missing.
//! - **At most [`MOST`] pictures and videos** lie over a clip: each is a surface of the graphics card.
//! - **Why a picked one did not come** stands under the line that adds one ([`Adding::failure`]).

use std::rc::Rc;

use bsp_i18n::t;
use bsp_model::clip::overlay::films::FilmId;
use egui::accesskit::Role;
use egui::{Color32, Rect, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::Added;
use ui_widgets::controls::toggles;
use ui_widgets::glyph;
use ui_widgets::layout::row::state_fill;

use crate::adding::{Adding, Wants};
use crate::film::{self, Lies, Small};
use crate::layers::LayerOf;
use crate::{Ctx, Part, Target, panel};

/// The most pictures and videos over a clip (ours).
pub const MOST: usize = 8;
/// A line's height.
pub const LINE: f32 = tokens::TRACK_ROW + tokens::SPACE_XS;
/// The small picture before a name.
const PICTURE: Vec2 = vec2(40.0, 24.0);
const GAP: f32 = tokens::GAP_10;

/// One line, as it is drawn.
struct Line {
    part: Part,
    title: String,
    /// What a screen reader calls it.
    opens: String,
    /// Why it does not show whatever its switch says, and whether that one is dead.
    lacks: Option<(String, bool)>,
    is_on: bool,
    shows: Shows,
}

enum Shows {
    Sign(icons::Icon),
    Film(FilmId),
}

/// The list over the whole width of `ui` with its content `side` points in (module doc); the picture or video the
/// user wants to add. `adding` is the one on its way.
pub fn show<T: Target, W>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    adding: &Adding<W>,
    side: f32,
) -> Option<Wants> {
    for lies in film::stack(ctx.layers, &ctx.target.overlay().films).into_iter().rev() {
        let line = match lies {
            Lies::Layer(part) => ctx.layers.get(part).map(|layer| of_layer(ctx, layer)),
            Lies::Film(id) => of_film(ctx, id),
        };
        if let Some(line) = line {
            draw(ui, ctx, &line, side);
        }
    }
    let is_full = ctx.target.overlay().films.iter().count() >= MOST;
    let mut asked = None;
    for kind in ctx.layers.films() {
        if add(ui, kind, (!is_full && !adding.is_busy(), is_full), side) {
            asked = Some(Wants::New(Rc::clone(kind)));
        }
    }
    if let Some(why) = adding.failure(None).filter(|_| !ctx.layers.films().is_empty()) {
        panel::refused(ui, &why.said(), side + PICTURE.x + GAP, side);
    }
    asked
}

fn of_layer<T: Target>(ctx: &Ctx<'_, T>, layer: &LayerOf) -> Line {
    let words = &layer.layer().words;
    let has_keys = ctx.source.is_none_or(|own| own.input.has_keys);
    let lacks = (!words.no_keys.is_empty() && !has_keys).then(|| (words.no_keys.clone(), true));
    let icon = layer.added.contribution.icon.as_ref();
    Line {
        part: layer.part,
        title: layer.title().to_owned(),
        opens: words.customize.clone(),
        is_on: lacks.is_none() && layer.is_on(ctx.target.overlay()),
        lacks,
        shows: Shows::Sign(icon.and_then(|own| icons::Icon::named(&own.0)).unwrap_or(icons::STACK)),
    }
}

/// None while the add-on it was laid with is switched off.
fn of_film<T: Target>(ctx: &Ctx<'_, T>, id: FilmId) -> Option<Line> {
    let film = ctx.target.overlay().films.get(id).filter(|own| !ctx.layers.hides(own.addon()))?;
    let is_gone = matches!(ctx.films.screens.small(id), Small::Gone);
    Some(Line {
        part: Part::of_film(id),
        title: film.title.clone(),
        opens: t!("list.edit", title = film.title.as_str()),
        lacks: is_gone.then(|| (t!("list.gone").to_owned(), false)),
        is_on: film.on,
        shows: Shows::Film(id),
    })
}

fn draw<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, line: &Line, side: f32) {
    let palette = theme::palette(ui.ctx());
    let is_selected = ctx.edit.selected == Some(line.part);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::click());
    response
        .widget_info(|| WidgetInfo::selected(Role::Button, true, is_selected, line.opens.as_str()));
    let fill = if is_selected { palette.selection } else { Color32::TRANSPARENT };
    plate(ui, &response, (rect, side), fill);
    let inner = rect.shrink2(vec2(side, 0.0));
    let switch_size = tokens::SWITCH_COMPACT;
    let middle = pos2(inner.right() - switch_size.x / 2.0, inner.center().y);
    let place = Rect::from_center_size(middle, switch_size);
    let small =
        Rect::from_min_size(pos2(inner.left(), inner.center().y - PICTURE.y / 2.0), PICTURE);
    picture(ui, ctx, &line.shows, small);

    let left = small.right() + GAP;
    let room = place.left() - GAP - left;
    let ink = if line.is_on { palette.text_primary } else { palette.text_secondary };
    let title = text::line(ui, &line.title, TypeRole::Body.font(), ink, room);
    let mut is_cut = title.elided;
    let width = title.size().x;
    let middle = inner.center().y;
    ui.painter().galley(pos2(left, middle - title.size().y / 2.0), title, ink);
    if let Some((words, _)) = &line.lacks {
        let from = left + width + GAP;
        let ink = palette.text_secondary;
        let words = text::line(ui, words, TypeRole::Small.font(), ink, place.left() - GAP - from);
        is_cut |= words.elided;
        ui.painter().galley(pos2(from, middle - words.size().y / 2.0), words, ink);
    }

    let mut is_on = line.is_on;
    let is_dead = line.lacks.as_ref().is_some_and(|(_, is_dead)| *is_dead);
    let is_switched = ui_widgets::within(ui, place, |ui| {
        if is_dead {
            toggles::switch_disabled(ui, false, &line.title);
            return false;
        }
        toggles::switch_compact(ui, &mut is_on, &line.title).changed()
    });
    if is_switched {
        switch(ctx, line.part, is_on);
    } else if response.clicked() {
        ctx.edit.select(line.part);
        ui.ctx().request_repaint();
    }
    if is_cut {
        let lacks = line.lacks.as_ref().map(|(words, _)| format!("\n{words}"));
        response.on_hover_text(format!("{}{}", line.title, lacks.unwrap_or_default()));
    }
}

/// The plate of a line that is `rect` with its content `side` points in.
fn plate(ui: &Ui, response: &egui::Response, (rect, side): (Rect, f32), fill: Color32) {
    let lit = rect.shrink2(vec2((side - tokens::SPACE_S).max(0.0), 0.0));
    ui.painter().rect_filled(lit, tokens::RADIUS_CONTROL, state_fill(ui, response, fill));
    ui_widgets::focus::ring_inside(ui, response, lit, tokens::RADIUS_CONTROL);
}

fn picture<T: Target>(ui: &Ui, ctx: &Ctx<'_, T>, shows: &Shows, rect: Rect) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    let sign = |icon| glyph::paint(ui, icon, rect.center(), tokens::ICON_LARGE, ink);
    let id = match shows {
        Shows::Sign(icon) => {
            sign(*icon);
            return;
        }
        Shows::Film(id) => *id,
    };
    // One with clear parts may be as light as the panel.
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, ui_widgets::picture::PALETTE.deep);
    let Small::There(texture) = ctx.films.screens.small(id) else {
        sign(icons::IMAGE);
        return;
    };
    let size = texture.resolution_vec2();
    let scale = (rect.size() / size).min_elem();
    let at = Rect::from_center_size(rect.center(), size * scale);
    let picture = egui::Image::new((texture.id(), at.size()));
    picture.corner_radius(tokens::RADIUS_SMALL).paint_at(ui, at);
}

/// Switches `part` (module doc, The switch says what shows).
fn switch<T: Target>(ctx: &mut Ctx<'_, T>, part: Part, is_on: bool) {
    let layers = ctx.layers;
    ctx.target.change(|overlay| {
        let Some(layer) = layers.get(part) else {
            let id = film::of(&overlay.films, part).map(|film| film.id);
            if let Some(film) = id.and_then(|id| overlay.films.get_mut(id)) {
                film.on = is_on;
            }
            return;
        };
        if is_on && !overlay.on {
            overlay.on = true;
            for own in layers {
                own.look_mut(overlay).on = false;
            }
        }
        layer.look_mut(overlay).on = is_on;
    });
}

/// The line that adds one of `kind`, which waits unless it `is_free`; whether the user took it.
fn add(ui: &mut Ui, kind: &Added, (is_free, is_full): (bool, bool), side: f32) -> bool {
    let palette = theme::palette(ui.ctx());
    let sense = if is_free { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), sense);
    let title = kind.contribution.title.as_str();
    let name = t!("list.add", kind = title);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, is_free, name.as_str()));
    if is_free {
        plate(ui, &response, (rect, side), Color32::TRANSPARENT);
    }
    let inner = rect.shrink2(vec2(side, 0.0));
    let ink = palette.text_primary;
    let ink = if is_free { ink } else { ink.gamma_multiply(tokens::DISABLED_ALPHA) };
    let sign = pos2(inner.left() + PICTURE.x / 2.0, inner.center().y);
    glyph::paint(ui, icons::PLUS, sign, tokens::ICON_INLINE, ink);
    let left = inner.left() + PICTURE.x + GAP;
    let galley = text::line(ui, title, TypeRole::Body.font(), ink, inner.right() - left);
    ui.painter().galley(pos2(left, inner.center().y - galley.size().y / 2.0), galley, ink);
    let is_taken = response.clicked();
    if is_full {
        response.on_hover_text(t!("list.full", most = MOST));
    }
    is_taken
}
