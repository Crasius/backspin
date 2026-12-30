//! Where the pictures of a player by hand go ([`Surface`]): the walkthroughs' recorders and nothing at
//! all ([`Nowhere`]). A shipped player shows its pictures on a film (`ui_shell::film`).

use egui::{Painter, Rect};

use crate::render::Picture;

pub trait Surface {
    /// A frame draws the player at `rect`; `picture` is a new one.
    fn show(&mut self, painter: &Painter, rect: Rect, picture: Option<Picture>);
    /// The clip closed: nothing of it shows any more.
    fn clear(&mut self) {}
}

/// Shows nothing.
pub struct Nowhere;

impl Surface for Nowhere {
    fn show(&mut self, _painter: &Painter, _rect: Rect, _picture: Option<Picture>) {}
}
