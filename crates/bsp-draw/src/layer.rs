//! A layer of an add-on as pixels over a frame of an export.
//!
//! - **What is painted** is the part of the frame the shapes reach, on even pixels and of an even
//!   size, so that its blocks of two by two are the frame's colour blocks. What lies beyond the
//!   drawing is cut.
//! - **A drawing like the one before** is painted no second time: a keyboard nobody types on
//!   costs nothing.
//! - A picture inside a layer has no place in an export yet: its letters stand there.

use backspin_contract::drawing::{Drawing, Shape};
use backspin_contract::view::Picture;

use crate::canvas::{Canvas, Rect};
use crate::layout::Drawer;
use crate::reel::Stands;
use crate::{Image, Pictures};

/// A painted layer: its pixels are premultiplied, red, green, blue and alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Painted {
    /// Its top left corner on the frame, an even pixel.
    pub origin: [u32; 2],
    pub image: Image,
}

struct NoPictures;

impl Pictures for NoPictures {
    fn picture(&self, _: &Picture) -> Option<Image> {
        None
    }
}

/// Paints one layer, frame after frame (module doc).
pub struct Painter {
    drawer: Drawer<'static>,
    shown: Option<(Drawing, Stands)>,
    painted: Option<Painted>,
    count: u64,
}

impl Default for Painter {
    fn default() -> Self {
        let drawer = Drawer::new(Canvas::empty(), &NoPictures);
        Self { drawer, shown: None, painted: None, count: 0 }
    }
}

impl Painter {
    /// `drawing`, asked for on a picture of `whole` points, on a frame of `frame` pixels; `None`
    /// when nothing of it shows.
    pub fn paint(
        &mut self,
        (drawing, stands): (&Drawing, Stands),
        whole: [f32; 2],
        frame: [u32; 2],
    ) -> Option<&Painted> {
        let is_same =
            self.shown.as_ref().is_some_and(|shown| shown.0 == *drawing && shown.1 == stands);
        if !is_same {
            self.shown = Some((drawing.clone(), stands));
            self.painted = stand((drawing, stands), whole, frame)
                .and_then(|room| self.fresh(drawing, room, frame));
            self.count += u64::from(self.painted.is_some());
        }
        self.painted.as_ref()
    }

    /// How many pictures were painted, those that stayed the same not among them.
    pub const fn count(&self) -> u64 {
        self.count
    }

    fn fresh(&mut self, drawing: &Drawing, room: Rect, frame: [u32; 2]) -> Option<Painted> {
        let scale = room.size[0] / drawing.size[0];
        let [least, most] = reach(&drawing.shapes)?;
        // A pixel more at every side: a shape's edge is soft.
        let low = |axis: usize| {
            even((room.at[axis] + least[axis].max(0.0) * scale).floor() - 1.0, frame[axis])
        };
        let high = |axis: usize| {
            let end = room.at[axis] + most[axis].min(drawing.size[axis]) * scale;
            even(end.ceil() + 2.0, frame[axis])
        };
        let origin = [low(0), low(1)];
        let size = [high(0).checked_sub(origin[0])?, high(1).checked_sub(origin[1])?];
        if size.contains(&0) {
            return None;
        }
        self.drawer.canvas.restart(size)?;
        #[expect(clippy::cast_precision_loss, reason = "a frame's sides")]
        let corner = origin.map(|at| at as f32);
        let room = Rect::new([room.at[0] - corner[0], room.at[1] - corner[1]], room.size);
        let is_beyond =
            [0, 1].iter().any(|&axis| least[axis] < 0.0 || most[axis] > drawing.size[axis]);
        if is_beyond {
            let before = self.drawer.canvas.window(room);
            self.drawer.shapes(drawing, room);
            self.drawer.canvas.window_ends(before);
        } else {
            self.drawer.shapes(drawing, room);
        }
        Some(Painted { origin, image: self.drawer.canvas.premultiplied() })
    }
}

/// Where `drawing` stands on a frame of `frame` pixels ([`crate::reel`]).
fn stand((drawing, stands): (&Drawing, Stands), whole: [f32; 2], frame: [u32; 2]) -> Option<Rect> {
    let [width, height] = drawing.size;
    if !(width > 0.0 && height > 0.0) {
        return None;
    }
    #[expect(clippy::cast_precision_loss, reason = "a frame's sides")]
    let frame = frame.map(|side| side as f32);
    if width >= whole[0] && height >= whole[1] {
        return Some(Rect::new([0.0; 2], frame));
    }
    let size = drawing.size.map(|side| side * stands.point * frame[1]);
    let at = [0, 1].map(|axis| stands.middle[axis] * frame[axis] - size[axis] / 2.0);
    Some(Rect::new(at, size))
}

/// `at` as an even pixel of a side of `side`, both ends included.
fn even(at: f32, side: u32) -> u32 {
    #[expect(clippy::cast_precision_loss, reason = "a frame's side")]
    let most = side as f32;
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped here")]
    let at = at.clamp(0.0, most) as u32;
    at / 2 * 2
}

/// The box around all of `shapes`, as its two corners; `None` when there is nothing in them.
fn reach(shapes: &[Shape]) -> Option<[[f32; 2]; 2]> {
    let mut whole: Option<[[f32; 2]; 2]> = None;
    let mut add = |points: &mut dyn Iterator<Item = [f32; 2]>, beyond: f32| {
        for [x, y] in points {
            let [low, high] = whole.unwrap_or([[x, y]; 2]);
            whole = Some([
                [low[0].min(x - beyond), low[1].min(y - beyond)],
                [high[0].max(x + beyond), high[1].max(y + beyond)],
            ]);
        }
    };
    let corners = |at: [f32; 2], size: [f32; 2]| [at, [at[0] + size[0], at[1] + size[1]]];
    // Wider than the words of any face.
    #[expect(clippy::cast_precision_loss, reason = "a line of words")]
    let words = |text: &str, size: f32| (text.chars().count() as f32 * size * 1.2).max(size * 1.5);
    for shape in shapes {
        match shape {
            Shape::Line { points, width, .. } | Shape::Trail { points, width, .. } => {
                add(&mut points.iter().copied(), *width);
            }
            Shape::Polygon { points, .. } => add(&mut points.iter().copied(), 0.0),
            // A line around a shape lies inside it.
            Shape::Rect { at, size, .. }
            | Shape::Cut { at, size, .. }
            | Shape::Picture { at, size, .. } => add(&mut corners(*at, *size).into_iter(), 0.0),
            Shape::Circle { at, radius, .. } => add(&mut std::iter::once(*at), *radius),
            Shape::Ink { points, edge } => {
                let widest = points.iter().map(|dot| dot.width).fold(0.0, f32::max);
                let around = edge.map_or(0.0, |(width, _)| width);
                // The curve swings a little beyond its points.
                let beyond = 2.0 * widest + around + 8.0;
                add(&mut points.iter().map(|dot| dot.at), beyond);
            }
            Shape::Glow { at, size, reach, .. } => {
                add(&mut corners(*at, *size).into_iter(), reach + 1.0);
            }
            Shape::Word { center: at, text, size, .. } | Shape::Text { at, text, size, .. } => {
                add(&mut std::iter::once(*at), words(text, *size));
            }
            Shape::Icon { at, size, .. } => {
                add(&mut corners(*at, [*size; 2]).into_iter(), 0.0);
            }
        }
    }
    whole
}

#[cfg(test)]
mod tests {
    use backspin_contract::drawing::{Color, Dot};

    use super::*;

    const WHOLE: [f32; 2] = [1920.0, 1080.0];

    #[test]
    fn a_layer_is_painted_where_it_stands_and_only_as_far_as_it_reaches() {
        let red = Color::Rgba(255, 0, 0, 255);
        let corner = Stands { middle: [0.75, 0.25], point: 0.001 };
        let small = Drawing::new(200.0, 100.0).rect([0.0, 0.0], [200.0, 100.0], 0.0, red);
        let mut painter = Painter::default();
        let painted = painter.paint((&small, corner), WHOLE, [1000, 500]).unwrap();
        // 100 pixels wide and 50 high around 750, 125.
        assert_eq!(painted.origin, [698, 98]);
        assert_eq!([painted.image.width, painted.image.height], [104, 54]);
        let pixel = |x: u32, y: u32| {
            let [x, y] = [x - painted.origin[0], y - painted.origin[1]];
            let at = usize::try_from((y * painted.image.width + x) * 4).unwrap();
            painted.image.pixels[at..at + 4].to_vec()
        };
        assert_eq!(pixel(750, 125), [255, 0, 0, 255]);
        assert_eq!(pixel(698, 98), [0, 0, 0, 0], "clear around it");
        painter.paint((&small, corner), WHOLE, [1000, 500]);
        assert_eq!(painter.count(), 1, "the same again");

        // As large as the picture: it covers the frame, but only its shape is painted.
        let whole = Drawing::new(1920.0, 1080.0).circle([960.0, 540.0], 54.0, red);
        let painted = painter.paint((&whole, corner), WHOLE, [1920, 1080]).unwrap();
        assert!(painted.image.width < 120 && painted.image.height < 120);
        let empty = Drawing::new(1920.0, 1080.0);
        assert_eq!(painter.paint((&empty, corner), WHOLE, [1920, 1080]), None);
    }

    /// A line of many short pieces, half clear: where two of them met there was a stripe.
    #[test]
    fn a_line_of_changing_width_is_one_even_surface() {
        let dot = |at: u8| Dot {
            at: [10.0 + 2.3 * f32::from(at), 50.0],
            width: 20.0,
            color: [200, 100, 50, 128],
        };
        let points = (0..30).map(dot).collect();
        let drawing = Drawing::new(100.0, 100.0).shape(Shape::Ink { points, edge: None });
        let mut painter = Painter::default();
        let shown = (&drawing, Stands::default());
        let Painted { origin, image } = painter.paint(shown, [100.0; 2], [100; 2]).unwrap();
        let row = usize::try_from((50 - origin[1]) * image.width).unwrap() * 4;
        let from = usize::try_from(20 - origin[0]).unwrap() * 4;
        let middle = &image.pixels[row + from..row + from + 40 * 4];
        assert!(middle.chunks(4).all(|pixel| pixel == [100, 50, 25, 128]), "{middle:?}");
    }
}
