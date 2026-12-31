//! What a view needs of the app to be drawn: its pictures, and what only the page it stands on
//! knows and does.

use backspin_contract::clip::ClipId;
use backspin_contract::view::{Picture, Shows};
use egui::{Context, Id, Response, TextureId, Vec2};

use crate::nodes::clips::order::Order;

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

/// Whose a node is that is a clip, and what it has of its own, in place of what the app does with a
/// clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Own {
    /// The view it is in ([`Parts::stand`]).
    pub view: Id,
    pub has_menu: bool,
    /// It carries something of the add-on's away when it is dragged.
    pub is_carried: bool,
}

/// What a view needs of the page it stands on: its clips, and its wall.
pub trait Parts {
    /// The name of `clip`, `None` when there is no such clip any more: its picture is left out then.
    fn title_of(&self, clip: ClipId) -> Option<String>;

    /// A node that is `clip` was drawn, its own picture or whatever an add-on makes of it
    /// ([`Look::clip`]), and this is what the user did with it. The page does what it does with its
    /// own picture of the clip, but for what the node has itself.
    ///
    /// [`Look::clip`]: backspin_contract::view::Look::clip
    fn touched(&mut self, clip: ClipId, response: &Response, own: Own);

    /// A view with clips was drawn, and this is how they stand in it. `view` is the same in every
    /// frame.
    fn stand(&mut self, _view: Id, _: Order) {}

    /// Whether the user selected `clip`.
    fn is_picked(&self, _: ClipId) -> bool {
        false
    }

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

/// Parts for a place without clips and a wall: a row of the settings, a sheet.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoParts;

impl Parts for NoParts {
    fn title_of(&self, _: ClipId) -> Option<String> {
        None
    }

    fn touched(&mut self, _: ClipId, _: &Response, _: Own) {}

    fn show_on_wall(&mut self, _: &str, _: &Shows) {}

    fn on_wall(&self, _: &str) -> Option<String> {
        None
    }

    fn close(&mut self) {}
}
