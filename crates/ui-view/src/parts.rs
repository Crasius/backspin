//! What a view needs of the app to be drawn: its pictures, and the parts only the app has.

use backspin_contract::clip::ClipId;
use backspin_contract::view::{Picture, Shows};
use egui::{Context, TextureId, Ui, Vec2};

/// How a picture stands this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shown {
    /// The texture and its size in pixels.
    Ready(TextureId, Vec2),
    /// On its way; whoever loads it asks for a repaint when it is there.
    Loading,
    /// There is none.
    Missing,
}

/// The pictures of the app: an add-on's own, the clips' and the games'. Loaded off the frame and
/// kept while they are drawn.
pub trait Pictures {
    /// `picture` of `addon`, to be drawn `size` points large. Called in every frame that shows it.
    fn picture(&mut self, ctx: &Context, addon: &str, picture: &Picture, size: Vec2) -> Shown;
}

/// The line over an add-on's own for everything there is ([`Parts::everything`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Everything {
    pub label: String,
    /// What a screen reader says of it.
    pub name: String,
    pub count: String,
    /// It stands there now.
    pub is_shown: bool,
    /// It takes the keyboard in this frame: the line that had it is gone.
    pub takes_focus: bool,
}

/// The app's own parts a view can hold.
pub trait Parts {
    /// Clips as the library shows them, from the top left of `ui` and as wide as it.
    fn clips(&mut self, ui: &mut Ui, clips: &[ClipId], in_one_line: bool);

    /// The height [`Self::clips`] takes at `width`.
    fn clips_height(
        &mut self,
        ctx: &Context,
        clips: &[ClipId],
        in_one_line: bool,
        width: f32,
    ) -> f32;

    /// The player with `clip`, filling `ui`.
    fn player(&mut self, ui: &mut Ui, clip: ClipId);

    /// Puts clips on the wall: a node of `addon` with [`Shows`] was clicked.
    fn show_on_wall(&mut self, addon: &str, shows: &Shows);

    /// The [`Shows::key`] of what the wall shows of `addon` right now: its node is lit, and Shift
    /// takes clips that are dropped somewhere else out of it.
    fn on_wall(&self, addon: &str) -> Option<String>;

    /// The app's own first line over the lines of a [`Kind::Shelf`], where it has one.
    ///
    /// [`Kind::Shelf`]: backspin_contract::view::Kind::Shelf
    fn everything(&self) -> Option<Everything> {
        None
    }

    /// Its line was clicked: whatever narrows the wall goes.
    fn show_everything(&mut self) {}

    /// How many clips the wall shows now, in the app's words, for what stands over it.
    fn shown_count(&self) -> String {
        String::new()
    }

    /// Closes what the view stands in, when it is a sheet or a popover: a picker's Enter.
    fn close(&mut self);
}

/// Pictures for a place that has none to give: every one is missing.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoPictures;

impl Pictures for NoPictures {
    fn picture(&mut self, _: &Context, _: &str, _: &Picture, _: Vec2) -> Shown {
        Shown::Missing
    }
}

/// Parts for a place where none can stand: a row of the settings, a sheet.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoParts;

impl Parts for NoParts {
    fn clips(&mut self, _: &mut Ui, _: &[ClipId], _: bool) {}

    fn clips_height(&mut self, _: &Context, _: &[ClipId], _: bool, _: f32) -> f32 {
        0.0
    }

    fn player(&mut self, _: &mut Ui, _: ClipId) {}

    fn show_on_wall(&mut self, _: &str, _: &Shows) {}

    fn on_wall(&self, _: &str) -> Option<String> {
        None
    }

    fn close(&mut self) {}
}
