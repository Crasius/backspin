//! The input overlay's editing, one implementation for the two places that edit an overlay: the
//! clip editor (`ui-editor`, on a clip's picture) and the settings (`ui-settings`, the overlay
//! editor for all games and on a game's page, on a 16:9 picture that plays made-up input).
//!
//! - **The parts are layers of add-ons** ([`layers`]): each says where it stands, what its values
//!   mean and what it is made of, and draws itself ([`drawn`], [`frames`]). The app knows none of
//!   them by name; without one there is nothing to edit.
//! - **One canvas** ([`canvas`]): the picture with the layers on it, each moved and sized the same
//!   way ([`part`]); a layer of pieces (the caps of a keyboard) has a stage of its own, where the
//!   same picture zooms ([`view`]) until the shown ones are large and they are moved, sized, picked
//!   and hidden ([`arrange`], [`pieces`]). Behind the parts for all games stands a drawn sample
//!   scene ([`scene`]).
//! - **One list** ([`list`]) of all that lies over the picture: the layers and the user's own pictures and
//!   videos ([`film`]), which are files. The settings hold theirs as textures ([`stills`]), the editor on the
//!   graphics card. A picked file becomes one in [`adding`].
//! - **Stages as tabs**: Layout, one for each layer of pieces and, in the settings, Background are
//!   always in view as a tab row ([`tray`], the editor's inspector); the stage is kept in
//!   [`Editing`] and a tab, a double-click or Enter on the layer changes it
//!   ([`Editing::set_stage`]).
//! - **The inspector** ([`panel`]): the selected part's values in sections, every row a value of
//!   the overlay, and on top the picked piece's own rows; the editor's inspector and the settings'
//!   card draw it. **The tray** ([`tray`]) under the settings' picture lists the parts, and
//!   inside the pieces picks which of them show.
//! - **Whose overlay** is the caller's ([`Target`]): the clip's own, a game's or the default for
//!   all games. Every change goes through it, and a drag keeps what it was before so Escape puts
//!   it back ([`escape`]); the line that says whether it follows another look is [`whose`].
//! - **What a caller keeps** between frames is [`Editing`]: the drags, the selected part, the
//!   canvas's stage and view and the drawn meshes. Saving is the caller's: the editor writes the
//!   clip's sidecar and tells the app the defaults, the settings commit the page's draft; both
//!   wait for the pointer to come up, so a drag saves once. Nothing waits for a Done: a change
//!   applies at once, and taking it back is [`history`]'s Undo.
//! - The rules of places, sizes and whose overlay a clip shows are pure ([`rules`]), and so are
//!   the snap lines a dragged part lands on ([`snap`]) and the zoom ([`view`]).

pub mod adding;
pub mod arrange;
pub mod canvas;
pub mod demo;
pub mod drawn;
pub mod film;
pub mod frames;
pub mod history;
pub mod layers;
pub mod list;
pub mod panel;
pub mod part;
pub mod picture_file;
pub mod pieces;
mod roll;
pub mod rules;
pub mod scene;
pub mod snap;
pub mod stills;
pub mod tray;
pub mod view;
pub mod whose;

bsp_i18n::catalog!("en", "de", "es");

#[cfg(test)]
mod language_tests;
#[cfg(test)]
mod support;

use std::collections::HashMap;

use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::KeySet;
use bsp_model::clip::overlay::films::Film;
use bsp_model::time::TimeSpan;
use egui::{Id, Vec2};
use ui_view::Pictures;

use layers::Layers;
use pieces::PieceKey;
use rules::Corner;

pub use drawn::Source;
pub use layers::Part;
pub use roll::{Plays, Shapes};

/// The overlay a place edits (crate doc, Whose overlay).
pub trait Target {
    /// What the overlays were before a drag, for Escape to put back.
    type Before: Clone;

    /// The overlay the parts and the rows show.
    fn overlay(&self) -> &InputOverlay;

    /// Makes `overlay` the one edited, wherever it goes.
    fn set(&mut self, overlay: InputOverlay);

    fn before(&self) -> Self::Before;

    fn restore(&mut self, before: Self::Before);

    /// Changes the overlay edited as the user asked.
    fn change(&mut self, change: impl FnOnce(&mut InputOverlay))
    where
        Self: Sized,
    {
        let mut overlay = self.overlay().clone();
        change(&mut overlay);
        self.set(overlay);
    }
}

/// What a press on a part holds while the pointer is down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    /// The part, held this far from its centre.
    Move(Vec2),
    /// The handle on this corner.
    Size(Corner),
}

/// A drag of a part.
#[derive(Clone, Debug)]
pub struct PartDrag<B> {
    pub part: Part,
    pub grip: Grip,
    pub before: B,
}

/// What a place keeps of its overlay editing between frames (crate doc); `B` is its target's
/// [`Target::Before`].
pub struct Editing<B> {
    pub drag: Option<PartDrag<B>>,
    /// The input time since which the pointer rests on each part (UI-05).
    pub(crate) rest: HashMap<Part, f64>,
    /// The part selected, which the inspector shows; `None` while the editor's inspector is
    /// closed.
    pub selected: Option<Part>,
    /// The canvas: its stage and its view ([`canvas`]).
    pub canvas: canvas::Canvas,
    /// The piece picked on its layer's stage, and its label as the field holds it.
    pub picked: Option<PieceKey>,
    pub label: String,
    /// A drag of a piece, the piece under the pointer on the last frame, and whether the last
    /// drop was refused (`arrange`, No overlap).
    pub piece_drag: Option<arrange::PieceDrag>,
    pub hovered: Option<PieceKey>,
    pub refused: bool,
    /// The layers as drawn on the picture: a few, one for each that was ever shown.
    drawn: HashMap<Part, drawn::Drawn>,
    pub texts: panel::Texts,
}

impl<B> Default for Editing<B> {
    fn default() -> Self {
        Self {
            drag: None,
            rest: HashMap::new(),
            selected: None,
            canvas: canvas::Canvas::default(),
            picked: None,
            label: String::new(),
            piece_drag: None,
            hovered: None,
            refused: false,
            drawn: HashMap::new(),
            texts: panel::Texts::default(),
        }
    }
}

impl<B> Editing<B> {
    /// Closes the inspector: no part selected, the canvas back at Layout and at Fit at once.
    pub fn close(&mut self) {
        self.selected = None;
        self.drag = None;
        self.step_out();
        self.canvas.camera.set(view::View::FIT);
        self.canvas.is_sheet_open = false;
    }

    /// Selects `part`, as a click on it or on its tile does; the stage stays.
    pub fn select(&mut self, part: Part) {
        self.selected = Some(part);
    }

    /// The stage the canvas and the tray show.
    pub fn stage(&self) -> canvas::Stage {
        self.canvas.stage
    }

    /// The layer whose pieces the canvas is inside of.
    pub fn inside(&self) -> Option<Part> {
        match self.canvas.stage {
            canvas::Stage::Pieces(part) => Some(part),
            canvas::Stage::Layout | canvas::Stage::Background => None,
        }
    }

    /// The layer `part` as drawn on the picture.
    pub(crate) fn drawn(&mut self, part: Part) -> &mut drawn::Drawn {
        self.drawn.entry(part).or_default()
    }

    /// The layer `part` on the last frame drawn, for the walkthroughs.
    pub fn shown(&self, part: Part) -> drawn::LayerShown {
        self.drawn.get(&part).map(drawn::Drawn::shown).unwrap_or_default()
    }

    /// When the drawing of the layer `part` changes while the clip plays, and when the layer comes or goes, as far
    /// as its add-on has drawn. `None` when it needs the page drawn with every picture.
    pub fn changes(&self, part: Part) -> Option<(&[TimeSpan], &[TimeSpan])> {
        let Some(roll) = self.drawn.get(&part).map(drawn::Drawn::roll) else {
            return Some((&[], &[]));
        };
        (!roll.needs_page).then_some((&roll.changes, &roll.turns))
    }

    /// Forgets where the layers stood, for a frame that may draw none.
    pub fn begin(&mut self) {
        self.drawn.values_mut().for_each(|drawn| (drawn.rect, drawn.is_traced) = (None, false));
    }

    /// Goes to `stage`, as its tab does: a layer's steps into its pieces, Layout and Background step
    /// out of them to Fit with what changed kept.
    pub fn set_stage(&mut self, stage: canvas::Stage) {
        if stage == self.canvas.stage {
            return;
        }
        match stage {
            canvas::Stage::Pieces(part) => self.step_in(part),
            canvas::Stage::Layout | canvas::Stage::Background => {
                self.step_out();
                self.canvas.stage = stage;
            }
        }
    }

    /// Steps into the pieces of `part` (crate doc, Stages as tabs): the layer selected, the view
    /// framing them.
    pub fn step_in(&mut self, part: Part) {
        self.leave_pieces();
        self.selected = Some(part);
        let canvas = &mut self.canvas;
        canvas.stage = canvas::Stage::Pieces(part);
        canvas.visit();
        let fit = canvas.fit.unwrap_or(egui::Rect::ZERO);
        let to = match (canvas.fit, canvas.room, canvas.at_fit.get(&part)) {
            (Some(fit), Some(room), Some(&(board, unit))) => {
                view::View::framing(fit, room, (board, unit * canvas::STEP_MARGIN), unit)
            }
            _ => view::View::FIT,
        };
        canvas.camera.go(to, None, fit, 0.0);
    }

    /// Goes back to Layout at Fit; what changed stays.
    pub fn step_out(&mut self) {
        self.leave_pieces();
        if self.inside().is_some() {
            self.canvas.visit();
        }
        self.canvas.stage = canvas::Stage::Layout;
        self.canvas.fit_view();
    }

    /// Forgets what is in progress inside the pieces.
    fn leave_pieces(&mut self) {
        self.picked = None;
        self.label.clear();
        self.piece_drag = None;
        self.hovered = None;
        self.refused = false;
    }
}

/// What the editing borrows for a frame: whose overlay, what is in progress, the layers and the clip
/// under them, the frame's sliders (the caller keeps the arrows from its own keys while one has the
/// focus) and the input time.
pub struct Ctx<'a, T: Target> {
    pub target: T,
    pub edit: &'a mut Editing<T::Before>,
    pub layers: &'a Layers,
    /// `None` while the clip's input is not read.
    pub source: Option<Source<'a>>,
    /// How a layer goes on without the page (`Roll`); `None` where the page is drawn with every picture.
    pub plays: Option<Plays>,
    /// The user's own pictures and videos ([`film`]).
    pub films: film::Shown<'a>,
    /// The pictures of add-ons a drawing may show.
    pub pictures: &'a mut dyn Pictures,
    pub sliders: &'a mut Vec<Id>,
    pub now: f64,
    /// The keys the capture set holds (the game's "Keys to record"), for the pieces that
    /// stand for a key and their picker to mark the others; `None` marks none.
    pub recorded: Option<KeySet>,
}

impl<T: Target> Ctx<'_, T> {
    /// The box on `picture` of the other layer nearest `part` that shows: what a drag of it snaps
    /// to.
    pub(crate) fn other_rect(&self, part: Part, picture: egui::Rect) -> Option<egui::Rect> {
        let overlay = self.target.overlay();
        let rect = |own: &layers::LayerOf| {
            let look = own.look(overlay);
            let extent = if own.pieces().is_some() {
                let layout = &self.edit.drawn.get(&own.part)?.layout;
                (!layout.pieces.is_empty()).then(|| own.board(layout.width, layout.height))?
            } else {
                own.square()
            };
            own.is_on(overlay).then(|| rules::part_rect(look.place, extent, picture))
        };
        let films = &overlay.films;
        let here = film::of(films, part).map(|own| rules::film_rect(own, picture));
        let here = here.or_else(|| self.edit.drawn.get(&part)?.rect).unwrap_or(picture).center();
        let away = |other: &egui::Rect| other.center().distance_sq(here);
        let layers = self.layers.iter().filter(|own| own.part != part).filter_map(rect);
        let is_other = |own: &&Film| {
            Part::of_film(own.id) != part && film::is_there(own, self.layers, self.films.at)
        };
        let films = films.iter().filter(is_other).map(|own| rules::film_rect(own, picture));
        layers.chain(films).min_by(|a, b| away(a).total_cmp(&away(b)))
    }

    /// The overlays as they are, for a drag to go back to.
    pub(crate) fn before(&self) -> T::Before {
        self.target.before()
    }
}

/// Escape, one step back and never a loss: closes the shortcut sheet or gives a drag up (a piece's
/// too), else goes back to Layout from another stage, else back to Fit; whether it did one of them.
/// Leaving the page or closing the inspector after that is the caller's.
pub fn escape<T: Target>(edit: &mut Editing<T::Before>, target: &mut T) -> bool {
    if std::mem::take(&mut edit.canvas.is_sheet_open) {
        return true;
    }
    if let Some(before) = edit.drag.take().map(|drag| drag.before) {
        target.restore(before);
        return true;
    }
    if edit.piece_drag.take().is_some() {
        return true;
    }
    if edit.stage() != canvas::Stage::Layout {
        edit.step_out();
        return true;
    }
    if !edit.canvas.camera.aim().is_fit() {
        edit.canvas.fit_view();
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Stage;
    use crate::support::{Edit, One, keys, layers, mouse};

    /// Escape's rungs in order: the sheet or a drag, then back to Layout from Keys or Background,
    /// then Fit, then nothing left for it: the caller leaves.
    #[test]
    fn escape_goes_one_step_back_per_press() {
        let mut target = One(InputOverlay::default());
        let mut edit = Edit::default();
        edit.set_stage(Stage::Pieces(keys()));
        edit.canvas.is_sheet_open = true;
        let before = target.before();
        let layers = layers();
        let pad = layers.get(mouse()).unwrap();
        target.change(|overlay| pad.look_mut(overlay).on = false);
        let grip = Grip::Move(Vec2::ZERO);
        edit.drag = Some(PartDrag { part: mouse(), grip, before });

        assert!(escape(&mut edit, &mut target), "the sheet");
        assert!(!edit.canvas.is_sheet_open);
        assert!(escape(&mut edit, &mut target), "the drag");
        assert_eq!(target.0, InputOverlay::default(), "the drag is given up");
        assert_eq!(edit.stage(), Stage::Pieces(keys()), "the drag's rung keeps the stage");
        assert!(escape(&mut edit, &mut target), "the keys");
        assert_eq!(edit.stage(), Stage::Layout);

        edit.set_stage(Stage::Background);
        assert!(escape(&mut edit, &mut target), "the background");
        assert_eq!(edit.stage(), Stage::Layout);

        edit.canvas.camera.set(view::View { zoom: 2.0, ..view::View::FIT });
        assert!(escape(&mut edit, &mut target), "the zoom");
        assert!(edit.canvas.camera.aim().is_fit());
        assert!(!escape(&mut edit, &mut target), "nothing left: the caller leaves");
    }

    /// A click on the Mouse tile or the pad inside the keys selects it and stays in the keys.
    #[test]
    fn selecting_a_part_keeps_the_stage() {
        let mut edit = Edit::default();
        edit.set_stage(Stage::Pieces(keys()));
        edit.select(mouse());
        assert_eq!((edit.stage(), edit.selected), (Stage::Pieces(keys()), Some(mouse())));
        edit.set_stage(Stage::Layout);
        assert_eq!(edit.selected, Some(mouse()));
    }
}
