//! The user's own pictures and videos on the picture (`bsp_model::clip::overlay::films`): each one a part like
//! a layer of an add-on, moved and sized by the same hand ([`part`]), in its own proportions.
//!
//! - **One stack.** Films and layers lie over each other in the order the user gave them ([`stack`]).
//! - **What it shows** is the caller's to paint ([`Screens`]), who holds the files.
//! - **Out of its time** or switched off, only the selected one is there: as an outline, so that it can
//!   still be placed. A look for a game or for all games is no clip and has no time ([`Shown::at`]).

use bsp_model::clip::overlay::Place;
use bsp_model::clip::overlay::films::{Film, FilmId, Films, Over};
use bsp_model::time::TimeSpan;
use egui::{Painter, Rect, Response, TextureHandle, Ui};

use crate::layers::Layers;
use crate::part::{self, Hand};
use crate::{Ctx, Part, Target, rules};

/// Who has the pictures of the films (module doc).
pub trait Screens {
    /// Paints the one `film` shows now at `rect`, with corners of `radius`; nothing while there is none.
    fn paint(&mut self, painter: &Painter, film: &Film, rect: Rect, radius: f32);

    /// The small one of `film`, for its line.
    fn small(&self, film: FilmId) -> Small<'_>;
}

/// The small picture of a film.
pub enum Small<'a> {
    Reading,
    There(&'a TextureHandle),
    /// Its file is missing or does not read.
    Gone,
}

/// What the films show.
pub struct Shown<'a> {
    /// The clip's time on the screen and how long it is, where there is a clip.
    pub at: Option<(TimeSpan, TimeSpan)>,
    pub screens: &'a mut dyn Screens,
}

/// One of all that lies over the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lies {
    Layer(Part),
    Film(FilmId),
}

/// All that lies over the picture, the lowest first (`Films::stack`).
pub fn stack(layers: &Layers, films: &Films) -> Vec<Lies> {
    let parts: Vec<Part> = layers.iter().map(|own| own.part).collect();
    let lies = |over: Over<'_>| match over {
        Over::Drawn(at) => Lies::Layer(parts[at]),
        Over::Film(film) => Lies::Film(film.id),
    };
    films.stack(&layers.names()).into_iter().map(lies).collect()
}

/// The film that is `part`.
pub fn of(films: &Films, part: Part) -> Option<&Film> {
    films.iter().find(|film| Part::of_film(film.id) == part)
}

/// Whether `film` is on the picture `at` that time of a clip ([`Shown::at`]).
pub fn is_there(film: &Film, layers: &Layers, at: Option<(TimeSpan, TimeSpan)>) -> bool {
    let is_now = at.is_none_or(|(at, length)| {
        film.shows_in(length).is_some_and(|[from, to]| (from..to).contains(&at))
    });
    film.on && is_now && !layers.hides(film.addon())
}

/// The film `id` on `picture`, handled by the user when `is_live` (module doc; [`part`]); its response then.
pub fn show<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    id: FilmId,
    picture: Rect,
    is_live: bool,
) -> Option<Response> {
    let film = ctx.target.overlay().films.get(id)?.clone();
    let part = Part::of_film(id);
    let is_there = is_there(&film, ctx.layers, ctx.films.at);
    let is_edited = is_live && ctx.edit.selected == Some(part);
    if !is_there && !is_edited {
        return None;
    }
    let extent = rules::film_extent(&film);
    let paint = |ui: &mut Ui, ctx: &mut Ctx<'_, T>, rect: Rect| {
        if is_there {
            let radius = rules::film_radius(&film, rect);
            ctx.films.screens.paint(&ui.painter_at(picture), &film, rect, radius);
        }
    };
    if !is_live {
        paint(ui, ctx, rules::part_rect(film.place, extent, picture));
        return None;
    }
    Some(part::interact(ui, ctx, (Hand::Film(&film), extent), (film.place, picture), paint))
}

/// Puts the film `id` of `target` at `place`.
pub(crate) fn put<T: Target>(target: &mut T, id: FilmId, place: Place) {
    target.change(|overlay| {
        if let Some(film) = overlay.films.get_mut(id) {
            film.place = place;
        }
    });
}
