//! The note about a clip that was saved (`backspin/saved`), with what add-ons have at it: below its
//! words, about that clip, for as long as the note stands.
//!
//! - Nobody is asked before the library has the clip: until then the note stands by itself.
//! - The note comes by itself while the user does something else, so its views get a key only after
//!   everything in the window had it.
//! - They make the note no higher than [`MOST`]: what is more scrolls in it.

use backspin_contract::link::About;
use egui::{Rect, Ui};
use ui_library::Library;
use ui_view::Painter;
use ui_view::areas::{self, Spot, Surface};
use ui_widgets::feedback::toast::{Around, Said};

use super::contract_id;

const SAVED: &str = "backspin/saved";
/// How high a note is at most with what add-ons have at it.
const MOST: f32 = 240.0;

/// Draws the notes with what add-ons have at them.
pub struct Notes<'a> {
    painter: Painter<'a>,
    library: &'a Library,
}

impl<'a> Notes<'a> {
    pub fn new(painter: Painter<'a>, library: &'a Library) -> Self {
        Self { painter: painter.of_area(SAVED), library }
    }

    /// The last note is gone, and what add-ons had at it is closed.
    pub fn left(&self) {
        self.painter.places.left_area(SAVED);
    }

    /// The clip a note is about and its game, once the library has it.
    fn about(&self, said: &Said<'_>) -> Option<(About, &'a str)> {
        let entry = self.library.entry(said.clip()?)?;
        Some((About::Clip(contract_id(entry.id)), entry.sidecar.game.as_str()))
    }
}

impl Around for Notes<'_> {
    fn height(&mut self, ui: &Ui, said: &mut Said<'_>, width: f32) -> f32 {
        let own = said.height(ui, width);
        let Some((about, game)) = self.about(said) else { return own };
        let spot = Spot { area: SAVED, about: &about, game: Some(game) };
        areas::high(ui, &mut self.painter, &mut Words(said), spot, width).min(own.max(MOST))
    }

    fn draw(&mut self, ui: &mut Ui, said: &mut Said<'_>, rect: Rect) {
        let Some((about, game)) = self.about(said) else { return said.draw(ui, rect) };
        let spot = Spot { area: SAVED, about: &about, game: Some(game) };
        areas::keys(ui, &mut self.painter, &mut Words(said), spot, rect.width());
        areas::show(ui, &mut self.painter, &mut Words(said), spot, rect);
    }
}

/// The note's own words.
struct Words<'s, 't>(&'s mut Said<'t>);

impl Surface for Words<'_, '_> {
    fn high(&mut self, ui: &Ui, _: &mut Painter<'_>, _: &str, width: f32) -> f32 {
        self.0.height(ui, width)
    }

    fn draw(&mut self, ui: &mut Ui, _: &mut Painter<'_>, _: &str, rect: Rect) {
        self.0.draw(ui, rect);
    }
}
