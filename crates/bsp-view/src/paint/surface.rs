//! What a painter is given to draw for a look of the add-on's own: every colour is one of the theme
//! by now, every length in points, every value that moves where it is in this frame.

use backspin_contract::drawing::{Color, Drawing, Hue};
use backspin_contract::view::{Fit, Picture};

use crate::geometry::{Pos, Rect, Size};

/// A colour as it is seen: red, green, blue, and how strong it is, not multiplied into them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const CLEAR: Self = Self([0; 4]);

    /// The same, this strong: 0 is gone, 1 as it is.
    #[must_use]
    pub fn faded(self, strength: f32) -> Self {
        let Self([red, green, blue, alpha]) = self;
        Self([red, green, blue, byte(f32::from(alpha) * strength.clamp(0.0, 1.0))])
    }

    /// Between it and `to`, at a share of the way. One that is gone lends the other no colour.
    #[must_use]
    pub fn toward(self, to: Self, part: f32) -> Self {
        let (Self(own), Self(to)) = (self, to);
        let [from_alpha, to_alpha] = [own, to].map(|[.., alpha]| f32::from(alpha));
        let alpha = from_alpha + (to_alpha - from_alpha) * part;
        if alpha <= 0.0 {
            return Self::CLEAR;
        }
        let mut mixed = [0, 0, 0, byte(alpha)];
        for (mixed, (own, to)) in mixed.iter_mut().zip(own.into_iter().zip(to)).take(3) {
            let own = f32::from(own) * from_alpha * (1.0 - part);
            *mixed = byte((own + f32::from(to) * to_alpha * part) / alpha);
        }
        Self(mixed)
    }

    pub const fn is_clear(self) -> bool {
        matches!(self.0, [.., 0])
    }
}

fn byte(own: f32) -> u8 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte's range")]
    let own = own.clamp(0.0, 255.0).round() as u8;
    own
}

/// A colour of the contract whose ink is `ink`, or the contract's own for the painter to find.
pub(crate) fn inked(own: Color, ink: Rgba) -> Result<Rgba, Color> {
    match own {
        Color::Of(Hue::Ink, strength) => Ok(ink.faded(f32::from(strength) / 255.0)),
        Color::Rgba(red, green, blue, alpha) => Ok(Rgba([red, green, blue, alpha])),
        _ => Err(own),
    }
}

/// One ground of a surface.
#[derive(Clone, Debug, PartialEq)]
pub enum Filled {
    Color(Rgba),
    /// From one side to the other of the box around the form; at 0 degrees to the right, at 90 down.
    Along {
        angle: f32,
        stops: Vec<(f32, Rgba)>,
    },
    /// From a point outwards, `at` in shares of the box, `reach` in shares of its larger side.
    Around {
        at: [f32; 2],
        reach: f32,
        stops: Vec<(f32, Rgba)>,
    },
    /// The way a clock runs around a point, from the top.
    Turning {
        at: [f32; 2],
        stops: Vec<(f32, Rgba)>,
    },
    Picture {
        picture: Picture,
        fit: Fit,
        /// The point that stays in view when it is cut, in shares of the picture.
        focus: [f32; 2],
        opacity: f32,
    },
}

/// The form of a surface.
#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    /// Its corners: top left, top right, bottom right, bottom left; none larger than half of its
    /// smaller side.
    Rect {
        rect: Rect,
        corners: [f32; 4],
    },
    Circle {
        center: Pos,
        radius: f32,
    },
    /// The corners of an area, each part of it by itself. One may be bent inwards.
    Areas(Vec<Vec<Pos>>),
    /// It has no inside: only its line is drawn.
    Open,
}

/// The line of a surface.
#[derive(Clone, Debug, PartialEq)]
pub enum Along {
    /// Inside the edges of a [`Form::Rect`]: how thick at its top, right, bottom and left.
    Sides { width: [f32; 4], color: Rgba },
    /// Along these, half of it at either side of them. One that ends where it began is closed.
    Lines { lines: Vec<Vec<Pos>>, width: f32, is_round: bool, color: Rgba },
}

/// A form with a ground and a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub form: Form,
    /// The box around the form: what the shares of a ground are of.
    pub around: Rect,
    /// One over the other.
    pub fills: Vec<Filled>,
    pub line: Option<Along>,
    /// How far it stands over what is under it: 0 lies flat, 1 is raised, 2 floats; between them on
    /// its way.
    pub shade: f32,
}

/// What is done to all of a node as one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    /// The point it turns and grows around.
    pub around: Pos,
    /// In degrees, the way a clock runs.
    pub turn: f32,
    pub scale: f32,
    /// To the right and down.
    pub shift: [f32; 2],
    /// Of each thing in it by itself.
    pub opacity: f32,
    /// What stands beyond is not seen; before it turns.
    pub cut: Option<Rect>,
}

impl Group {
    pub const fn of(around: Pos) -> Self {
        Self { around, turn: 0.0, scale: 1.0, shift: [0.0; 2], opacity: 1.0, cut: None }
    }

    /// Whether it leaves everything as it is.
    pub fn is_none(&self) -> bool {
        *self == Self::of(self.around)
    }

    /// Where a point of it is seen.
    pub fn at(&self, own: Pos) -> Pos {
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let (x, y) = ((own.x - self.around.x) * self.scale, (own.y - self.around.y) * self.scale);
        let [right, down] = self.shift;
        Pos::new(
            x.mul_add(cos, -y * sin) + self.around.x + right,
            x.mul_add(sin, y * cos) + self.around.y + down,
        )
    }

    /// The point of it that is seen there: the other way around.
    pub fn back(&self, seen: Pos) -> Pos {
        let [right, down] = self.shift;
        let (sin, cos) = (-self.turn).to_radians().sin_cos();
        let (x, y) = (seen.x - right - self.around.x, seen.y - down - self.around.y);
        let scale = if self.scale.abs() < 1e-4 { 1e-4 } else { self.scale };
        Pos::new(
            x.mul_add(cos, -y * sin) / scale + self.around.x,
            x.mul_add(sin, y * cos) / scale + self.around.y,
        )
    }
}

/// Where a drawing stands: the way from its units to points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub rect: Rect,
    /// The drawing's own size.
    pub size: [f32; 2],
    /// How much larger its points stand apart, across and down.
    pub across: f32,
    pub down: f32,
    /// How much larger its lines, letters, icons and corners are.
    pub scale: f32,
}

impl Frame {
    /// `drawing` in `room`: as large as fits, in the middle of it, or spread over all of it. `None`
    /// for one without a size.
    pub fn of(drawing: &Drawing, room: Rect) -> Option<Self> {
        let [width, height] = drawing.size;
        let [across, down] = [room.width() / width, room.height() / height];
        let is_there = |own: f32| own.is_finite() && own > 0.0;
        if !(is_there(across) && is_there(down)) {
            return None;
        }
        if drawing.is_spread {
            return Some(Self { rect: room, size: drawing.size, across, down, scale: 1.0 });
        }
        let scale = across.min(down);
        let rect = Rect::around(room.center(), Size::new(width, height).times(scale));
        Some(Self { rect, size: drawing.size, across: scale, down: scale, scale })
    }

    pub fn at(&self, [x, y]: [f32; 2]) -> Pos {
        Pos::new(self.rect.min.x + x * self.across, self.rect.min.y + y * self.down)
    }

    /// The units of the drawing at a point.
    pub fn back(&self, at: Pos) -> [f32; 2] {
        [(at.x - self.rect.min.x) / self.across, (at.y - self.rect.min.y) / self.down]
    }

    pub fn room(&self, at: [f32; 2], [width, height]: [f32; 2]) -> Rect {
        Rect::sized(self.at(at), Size::new(width * self.across, height * self.down))
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::drawing::Drawing;

    use super::{Frame, Group, Rgba};
    use crate::geometry::{Pos, Rect, Size};

    #[test]
    fn a_colour_on_its_way_to_nothing_stays_the_same_colour() {
        let red = Rgba([200, 0, 0, 255]);
        assert_eq!(red.toward(Rgba::CLEAR, 0.5), Rgba([200, 0, 0, 128]));
        assert_eq!(red.toward(Rgba([0, 100, 0, 255]), 0.25), Rgba([150, 25, 0, 255]));
        assert_eq!(Rgba::CLEAR.toward(Rgba::CLEAR, 0.5), Rgba::CLEAR);
        assert_eq!(red.faded(0.5).faded(0.0), Rgba([200, 0, 0, 0]));
    }

    #[test]
    fn what_a_group_does_to_a_point_goes_back() {
        let around = Pos::new(10.0, 10.0);
        let group = Group { turn: 90.0, scale: 2.0, shift: [5.0, 0.0], ..Group::of(around) };
        let seen = group.at(Pos::new(20.0, 10.0));
        assert!((seen.x - 15.0).abs() < 1e-3 && (seen.y - 30.0).abs() < 1e-3, "{seen:?}");
        let back = group.back(seen);
        assert!((back.x - 20.0).abs() < 1e-3 && (back.y - 10.0).abs() < 1e-3, "{back:?}");
        assert!(Group::of(around).is_none() && !group.is_none());
    }

    #[test]
    fn a_drawing_is_fitted_or_spread() {
        let room = Rect::sized(Pos::new(0.0, 0.0), Size::new(300.0, 100.0));
        let own = Drawing::new(100.0, 100.0);
        let fitted = Frame::of(&own, room).map(|own| (own.at([50.0, 0.0]), own.scale));
        assert_eq!(fitted, Some((Pos::new(150.0, 0.0), 1.0)));
        let spread = Frame::of(&Drawing { is_spread: true, ..own }, room);
        let spread =
            spread.map(|own| (own.at([50.0, 50.0]), own.scale, own.back(Pos::new(30.0, 10.0))));
        assert_eq!(spread, Some((Pos::new(150.0, 50.0), 1.0, [10.0, 10.0])));
        assert_eq!(Frame::of(&Drawing::new(0.0, 9.0), room), None);
    }
}
