//! Every building block of the SDK once, each in the shortest code that makes its picture: a
//! catalogue to look at and to copy from.
//!
//! - **One function, one picture.** Its body is the code that the documentation shows beside it, so
//!   it holds nothing the picture can do without. What it needs of the add-on is in [`Gallery`].
//! - A file is a chapter, and `ALL` at its top says the order and what each is called. A new one is
//!   a function and a line there.
//! - The add-on has a page for each chapter. [`Alone`] has one for each specimen: `backspin preview`
//!   shows those, and the tests hand them over for pictures.
//! - What an add-on can add to the app's window is in [`place`], an add-on of its own.
//!
//! `scripts/catalog.py` makes the pictures and the code for the documentation, and names what the
//! SDK has and nothing here shows.

mod component;
mod dialog;
mod drawing;
mod hand;
mod kit;
mod layout;
mod look;
mod motion;
pub mod place;
mod player;
mod specimen;
mod state;
mod widget;

use backspin::prelude::*;

use component::Note;
pub use specimen::{Chapter, Specimen};

/// What the specimens work on, with something in it from the start.
pub struct Gallery {
    is_on: State<bool>,
    is_off: State<bool>,
    search: State<String>,
    name: State<String>,
    volume: State<f64>,
    days: State<f64>,
    upload: State<f64>,
    stars: State<f64>,
    tab: State<usize>,
    quality: State<usize>,
    color: State<usize>,
    aim: State<[f64; 2]>,
    dragged: State<String>,
    start: State<Span>,
    key: Secret,
    notes: State<Vec<Note>>,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            is_on: State::new(true),
            is_off: State::new(false),
            search: State::new("harb".to_owned()),
            name: State::new("Last stand at the harbor".to_owned()),
            volume: State::new(70.0),
            days: State::new(30.0),
            upload: State::new(20_000_000.0),
            stars: State::new(3.0),
            tab: State::new(0),
            quality: State::new(1),
            color: State::new(1),
            aim: State::new([0.6, 0.4]),
            dragged: State::new("Drag me".to_owned()),
            start: State::new(secs(4)),
            key: Secret::named("key"),
            notes: State::new(component::first_notes()),
        }
    }
}

/// The chapters, in their order.
pub const CHAPTERS: &[Chapter] = &[
    Chapter { id: "widget", title: "Widgets", icon: Icon::SLIDERS_HORIZONTAL, all: widget::ALL },
    Chapter { id: "kit", title: "Kit", icon: Icon::STACK, all: kit::ALL },
    Chapter { id: "component", title: "Components", icon: Icon::COPY, all: component::ALL },
    Chapter {
        id: "dialog",
        title: "Dialogs and stages",
        icon: Icon::ARROW_SQUARE_OUT,
        all: dialog::ALL,
    },
    Chapter { id: "player", title: "Player", icon: Icon::FILM_STRIP, all: player::ALL },
    Chapter { id: "layout", title: "Layout", icon: Icon::SIDEBAR_SIMPLE, all: layout::ALL },
    Chapter { id: "look", title: "Looks", icon: Icon::PALETTE, all: look::ALL },
    Chapter { id: "state", title: "States", icon: Icon::CHECK_SQUARE, all: state::ALL },
    Chapter { id: "motion", title: "Motion", icon: Icon::LIGHTNING, all: motion::ALL },
    Chapter { id: "hand", title: "Hands", icon: Icon::MOUSE, all: hand::ALL },
    Chapter { id: "drawing", title: "Drawings", icon: Icon::PENCIL_SIMPLE, all: drawing::ALL },
];

impl Addon for Gallery {
    fn setup(app: &mut Setup<Self>) {
        for chapter in CHAPTERS {
            app.page(chapter.id, chapter.title, |gallery: &Self| chapter.view(gallery))
                .icon(chapter.icon.clone())
                .group(Group::own("gallery", "Gallery").icon(Icon::PALETTE));
        }
    }
}

/// Handlers, for what is no picture without one; nothing comes of them here.
impl Gallery {
    fn save(&self) {}

    fn picked(&self, _: Picked) {}

    fn typed(&self, _: String) {}

    fn added(&self, _: Vec<ClipId>) {}

    fn dropped(&self, _: String, _: Carried) {}
}

backspin::export!(Gallery);

/// The gallery with a page for every specimen, by its id. An installed add-on could not have so
/// many.
#[derive(Default)]
pub struct Alone;

impl Addon for Alone {
    fn setup(app: &mut Setup<Self>) {
        for chapter in CHAPTERS {
            for specimen in chapter.all {
                let id = specimen.id(chapter);
                app.page(&id, specimen.title, |_: &Self| specimen.view(&inject::<Gallery>()));
            }
        }
    }
}

#[cfg(test)]
mod tests;
