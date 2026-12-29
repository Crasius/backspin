//! A picture: a clip's is 16 by 9, every other one square.

use backspin_contract::view::{Kind, Look, Node, Picture as Source};

use super::{Here, Nature, Widget};
use crate::geometry::Size;
use crate::id::Id;
use crate::plain::Parts;
use crate::stage::{Paint, Role, Round, Stage};
use crate::view::View;

/// Its side where the view gives none.
const SIDE: f32 = 40.0;
/// Up to this side it has the small corners.
const SMALL: f32 = 32.0;

pub(crate) struct Picture<'a>(pub &'a Source);

impl Picture<'_> {
    const fn is_wide(&self) -> bool {
        match self.0 {
            Source::Clip(_) | Source::ClipAt { .. } => true,
            Source::Asset(_) | Source::Kept(_) | Source::Game(_) | Source::Letters(_) => false,
        }
    }

    /// Its size in a room `room` wide, where its look gives none or one side.
    fn size(&self, sides: [Option<f32>; 2], room: f32) -> Size {
        let is_wide = self.is_wide();
        let ratio = if is_wide { 16.0 / 9.0 } else { 1.0 };
        let size = match sides {
            [Some(width), Some(height)] => Size::new(width, height),
            [Some(width), None] => Size::new(width, width / ratio),
            [None, Some(height)] => Size::new(height * ratio, height),
            [None, None] if is_wide && room.is_finite() => Size::new(room, (room / ratio).floor()),
            [None, None] if is_wide => Size::new(4.0 * SIDE, 4.0 * SIDE / ratio),
            [None, None] => Size::square(SIDE),
        };
        if size.x > room { size.times(room / size.x) } else { size }
    }
}

impl Widget for Picture<'_> {
    fn nature(&self, node: &Node) -> Nature {
        // A clip's takes the whole width it can get, when the view gives it no size.
        let is_block = self.is_wide() && node.look.width.is_none() && node.look.height.is_none();
        Nature { is_block, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        _: &S::Floor,
        (node, _): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        self.size(view.sides(node), f32::INFINITY).x
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        _: &S::Floor,
        (node, _): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        self.size(view.sides(node), width).y
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let (look, rect) = (&here.node.look, here.rect);
        let name = match self.0 {
            Source::Letters(name) if look.hint.is_empty() => name,
            _ => &look.hint,
        };
        if !name.is_empty() {
            view.stage.says(on, rect, Role::Picture, name);
        }
        let round = if let Some(own) = here.corners {
            Round::Own(own)
        } else if look.is_round {
            Round::Full
        } else if rect.height() <= SMALL {
            Round::Tile
        } else {
            Round::Control
        };
        let name = if let Source::Letters(letters) = self.0 { letters } else { name };
        view.stage.paint(on, Paint::Picture { picture: self.0, rect, round, name });
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Picture(self.0.clone()), Vec::new()))
    }
}
