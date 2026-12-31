//! The clips that play in views ([`Players`]): who shows them, and what the app's own controls need of
//! them.
//!
//! A place without them is fine: there the time that goes by plays a clip over its still (`bsp_view`). So it
//! does where they say nothing of it ([`Players::now`]), as in the preview an author has of an add-on.

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::view::{Played, PlayerNow, Steer};
use egui::{CornerRadius, Id, Painter, Rect, TextureId, Ui};
use ui_widgets::controls::filmstrip::AtPlayhead;

use crate::places::Run;

/// Whose player it is.
#[derive(Clone, Copy, Debug)]
pub struct Whose<'a> {
    /// What the add-on shows there and about what: the same in every frame, and in all parts of one view.
    pub view: Id,
    /// Its name in the view.
    pub key: &'a str,
    /// What the view says of it.
    pub own: &'a Played,
    /// The run of the add-on whose answer the view is ([`Places::run_of`](crate::Places::run_of)). What the
    /// user still sees of one that is over plays nothing.
    pub run: Option<Run>,
}

/// What stands in the place of a film.
#[derive(Clone, Debug, PartialEq)]
pub enum Film {
    /// Its picture.
    Shown,
    /// The clip's picture at this time, or the clip's own one.
    Still(Option<Span>),
    /// It does not play, and this is why.
    Fails(String),
}

/// How loud the user hears clips: one level for all of the app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// 0 to 1.
    pub volume: f32,
    pub is_muted: bool,
}

/// A clip's row of pictures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strip {
    /// From the clip's start to its end, `None` while one loads.
    pub cells: Vec<Option<TextureId>>,
    /// The width of each over its height.
    pub aspect: f32,
}

/// Paints on a painter, cut at a rect, what goes with the playhead, wherever that is while the page stands
/// (`ui_widgets::controls::filmstrip::Strip::follow`).
pub type Playhead = Box<dyn Fn(&Painter, Rect, AtPlayhead)>;

/// The players of the app, for the views it draws.
pub trait Players {
    /// How this one is in the frame. What [`Players::steer`] had it do is so from then on. `None` where no
    /// clip plays: the time that goes by takes it on.
    fn now(&mut self, whose: Whose<'_>) -> Option<PlayerNow>;

    /// The view changes when this one's time passes one of `at`, in seconds, and for as long as it plays else
    /// not: nobody draws the page before.
    fn watches(&mut self, whose: Whose<'_>, at: Vec<f64>);

    /// Has it do something.
    fn steer(&mut self, whose: Whose<'_>, to: Steer);

    /// Draws its film into `rect`, and says what is there now.
    fn film(&mut self, ui: &mut Ui, whose: Whose<'_>, rect: Rect, corners: CornerRadius) -> Film;

    /// What its film waits for, in the user's words, for whoever draws its picture.
    fn waits(&self, whose: Whose<'_>) -> Option<String>;

    /// Why it does not play, for whoever draws its controls.
    fn fault(&self, whose: Whose<'_>) -> Option<String>;

    /// The pictures of `clip`, made once somebody asks for them.
    fn strip(&mut self, clip: ClipId) -> Strip;

    /// What draws the playhead of this one along a row so many `pixels` wide. None where it stands until the
    /// page is drawn.
    fn playhead(&mut self, whose: Whose<'_>, pixels: f32) -> Option<Playhead>;

    fn level(&self) -> Level;
    fn set_level(&mut self, level: Level);

    /// A view ([`Whose::view`]) was drawn in this frame: its players stay.
    fn drawn(&mut self, view: Id);
}
