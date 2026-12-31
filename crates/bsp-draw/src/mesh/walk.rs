//! The shapes of a drawing as triangles, in their order.
//!
//! - **What is no triangle** comes between them ([`Between`]): words, which the app sets as egui
//!   text and an export with [`crate::raster::GlyphCache`], and what only one of the two can draw
//!   (an icon, a picture, an outline that bends inwards).
//! - **A smooth line** ([`Shape::Ink`]) is a ribbon through its points, with a Catmull-Rom curve
//!   where two of them are more than [`SMOOTH_FROM_PX`] apart; the curve stays in the drawing.
//! - **A cut** ([`Shape::Cut`]) goes on into what is in it: triangles are cut
//!   ([`Mesh::keep`]), a word and the rest are told ([`Cut`]).
//! - **A drawing that is spread** over its room ([`Drawing::is_spread`]) has its points further apart
//!   than its lines are thicker: [`Scales`].
//! - **A part** ([`Shape::Part`]) is only the shapes in it. What makes it one, a look with states, is
//!   the core's to find, and it does for a drawing in a view: there no part comes here. A layer over
//!   the picture has no hands and no core; of a look it has the one ground that
//!   [`Drawing::shade`] makes.
//! - **Frosted glass** ([`Shape::Blur`]) is not drawn: smoothing the picture under it needs the
//!   frame's texture inside the app's paint, which the player does not hand out. What the add-on
//!   lays over it is there.
//!
//! [`Drawing::is_spread`]: backspin_contract::drawing::Drawing::is_spread
//! [`Drawing::shade`]: backspin_contract::drawing::Drawing::shade

use backspin_contract::drawing::{Color, Dot, Face, Outline, Part, Shape, Stroke};
use backspin_contract::view::Fill;

use super::{Line, Mesh, faded, sub, unit_to_byte};

/// Two points further apart than this get a curve between them.
const SMOOTH_FROM_PX: f32 = 2.0;
/// The pieces a curve between two points has at most.
const MAX_PIECES: u16 = 8;

/// How many pixels a unit of a drawing is: from one point to another, across and down, and as the
/// size of something, a line, a letter, a corner. One number is all three.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scales {
    pub across: f32,
    pub down: f32,
    pub size: f32,
}

impl From<f32> for Scales {
    fn from(own: f32) -> Self {
        Self { across: own, down: own, size: own }
    }
}

/// What shows of a shape: its left and top end and its right and bottom end, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Cut {
    /// All of it.
    pub const NONE: Self = Self { min: [f32::NEG_INFINITY; 2], max: [f32::INFINITY; 2] };

    fn and(self, other: Self) -> Self {
        let both = |pick: fn(f32, f32) -> f32, a: [f32; 2], b: [f32; 2]| {
            [pick(a[0], b[0]), pick(a[1], b[1])]
        };
        Self { min: both(f32::max, self.min, other.min), max: both(f32::min, self.max, other.max) }
    }
}

/// A word on its way to the pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Word<'a> {
    pub text: &'a str,
    /// The point the text's capitals are centred on, in pixels of the drawing.
    pub centre: [f32; 2],
    pub text_px: f32,
    /// The room it has; a longer one is drawn smaller.
    pub max_width: f32,
    /// Straight RGBA.
    pub colour: [u8; 4],
    pub face: Face,
    pub is_bold: bool,
    /// Its digits are all as wide.
    pub is_number: bool,
    pub cut: Cut,
}

/// What comes between triangles (module doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Between<'a> {
    Word(Word<'a>),
    Other(&'a Shape, Cut),
}

/// Adds the `shapes` of a drawing of `size` to `mesh`, each of its units `scale` pixels long;
/// `colour` turns a colour of the drawing into straight RGBA. `each` gets what is no triangle, with
/// the triangles before it.
pub fn walk<'a>(
    mesh: &mut Mesh,
    (size, shapes): ([f32; 2], &'a [Shape]),
    scale: impl Into<Scales>,
    colour: &dyn Fn(Color) -> [u8; 4],
    each: &mut dyn FnMut(&mut Mesh, Between<'a>),
) {
    Way::new(mesh, (size, scale.into()), colour, each).walk(shapes);
}

/// What [`walk`] gives between the triangles of the same drawing, without making those.
pub fn without_triangles<'a>(
    (size, shapes): ([f32; 2], &'a [Shape]),
    scale: impl Into<Scales>,
    each: &mut dyn FnMut(Between<'a>),
) {
    let (mesh, each) = (&mut Mesh::default(), &mut |_: &mut Mesh, own: Between<'a>| each(own));
    let way = Way::new(mesh, (size, scale.into()), &|_| [0; 4], each);
    Way { has_triangles: false, ..way }.walk(shapes);
}

struct Way<'a, 'w> {
    mesh: &'w mut Mesh,
    scales: Scales,
    /// That of a size.
    scale: f32,
    /// The drawing's size in pixels.
    room: [f32; 2],
    colour: &'w dyn Fn(Color) -> [u8; 4],
    each: &'w mut dyn FnMut(&mut Mesh, Between<'a>),
    has_triangles: bool,
}

impl<'a, 'w> Way<'a, 'w> {
    fn new(
        mesh: &'w mut Mesh,
        (size, scales): ([f32; 2], Scales),
        colour: &'w dyn Fn(Color) -> [u8; 4],
        each: &'w mut dyn FnMut(&mut Mesh, Between<'a>),
    ) -> Self {
        let room = [size[0] * scales.across, size[1] * scales.down];
        Self { mesh, scales, scale: scales.size, room, colour, each, has_triangles: true }
    }

    fn walk(mut self, shapes: &'a [Shape]) {
        for shape in shapes {
            self.shape(shape, Cut::NONE);
        }
    }

    fn px(&self, at: [f32; 2]) -> [f32; 2] {
        [at[0] * self.scales.across, at[1] * self.scales.down]
    }

    /// The two corners of a rectangle.
    fn corners(&self, at: [f32; 2], size: [f32; 2]) -> ([f32; 2], [f32; 2]) {
        (self.px(at), self.px([at[0] + size[0], at[1] + size[1]]))
    }

    fn shape(&mut self, shape: &'a Shape, cut: Cut) {
        let first = self.mesh.indices.len();
        match shape {
            Shape::Cut { at, size, shapes } => {
                let (min, max) = self.corners(*at, *size);
                let cut = cut.and(Cut { min, max });
                for shape in shapes {
                    self.shape(shape, cut);
                }
            }
            Shape::Part(own) => {
                if self.has_triangles {
                    self.ground(own);
                    self.cut(first, cut);
                }
                for shape in &own.shapes {
                    self.shape(shape, cut);
                }
            }
            Shape::Word { center, text, size, most, color, face, is_bold, is_number } => {
                let word = Word {
                    text,
                    centre: self.px(*center),
                    text_px: size * self.scale,
                    max_width: most * self.scale,
                    colour: (self.colour)(*color),
                    face: *face,
                    is_bold: *is_bold,
                    is_number: *is_number,
                    cut,
                };
                (self.each)(self.mesh, Between::Word(word));
            }
            _ if !is_triangles(shape) => (self.each)(self.mesh, Between::Other(shape, cut)),
            _ if self.has_triangles => {
                self.triangles(shape);
                self.cut(first, cut);
            }
            _ => {}
        }
    }

    /// The ground of a rectangle that runs straight down, as a ribbon with a node at each stop.
    fn ground(&mut self, part: &Part) {
        let Some(Outline::Rect { at: [x, y], size: [width, height] }) = part.outline else {
            return;
        };
        let paint = part.look.paint.as_deref();
        for fill in paint.and_then(|own| own.fill.as_ref()).into_iter().flatten() {
            let Fill::Along { angle, stops } = fill else { continue };
            if (angle - 90.0).abs() > f32::EPSILON {
                continue;
            }
            for stop in stops {
                let at = self.px([x + width / 2.0, y + height * stop.at]);
                self.mesh.node(at, width * self.scales.across / 2.0, (self.colour)(stop.color));
            }
            self.mesh.ribbon(false);
        }
    }

    /// Cuts the triangles from index `first` on.
    fn cut(&mut self, first: usize, cut: Cut) {
        for (axis, line) in [Line::Upright, Line::Level].into_iter().enumerate() {
            for (at, toward) in [(cut.min[axis], 1.0), (cut.max[axis], -1.0)] {
                if at.is_finite() {
                    self.mesh.keep(first, (line, at), toward);
                }
            }
        }
    }

    /// The triangles of `shape`, which [`is_triangles`].
    fn triangles(&mut self, shape: &Shape) {
        let scale = self.scale;
        match shape {
            Shape::Line { points, width, color } => {
                self.line(points, (*width, *color), (1.0, 1.0));
            }
            Shape::Trail { points, width, color, from, to } => {
                self.line(points, (*width, *color), (*from, *to));
            }
            Shape::Polygon { points, fill } => {
                let colour = (self.colour)(*fill);
                for point in points {
                    self.mesh.node(self.px(*point), 0.0, colour);
                }
                self.mesh.fill();
            }
            Shape::Rect { at, size, round, fill, line } => {
                let (min, max) = self.corners(*at, *size);
                if let Some(colour) = self.seen(*fill) {
                    self.mesh.plate(min, max, round * scale, colour);
                }
                if let Some((width, colour)) = self.stroke(*line) {
                    self.mesh.frame(min, max, round * scale, width, colour);
                }
            }
            Shape::Circle { at, radius, fill, line, dashes } => {
                let (centre, radius) = (self.px(*at), radius * scale);
                if let Some(colour) = self.seen(*fill) {
                    self.mesh.disc(centre, radius, colour);
                }
                if let Some((width, colour)) = self.stroke(*line) {
                    self.mesh.circle(centre, radius, width / 2.0, colour, *dashes);
                }
            }
            Shape::Ink { points } => self.ink(points),
            Shape::Glow { at, size, round, reach, color } => {
                let (min, max) = self.corners(*at, *size);
                if let Some(colour) = self.seen(Some(*color)) {
                    self.mesh.halo(min, max, round * scale, reach * scale, colour);
                }
            }
            _ => {}
        }
    }

    /// The colour, unless nothing of it would show.
    fn seen(&self, color: Option<Color>) -> Option<[u8; 4]> {
        color.map(self.colour).filter(|own| own[3] > 0)
    }

    /// The width in pixels and the colour of a line around a shape.
    fn stroke(&self, line: Option<Stroke>) -> Option<(f32, [u8; 4])> {
        let line = line?;
        Some((line.width * self.scale, self.seen(Some(line.color))?))
    }

    /// A line whose strength runs from `from` to `to` over its length.
    fn line(&mut self, points: &[[f32; 2]], (width, color): (f32, Color), (from, to): (f32, f32)) {
        let whole = (self.colour)(color);
        let apart = |a: &[f32; 2], b: &[f32; 2]| {
            let [x, y] = sub(*b, *a);
            x.hypot(y)
        };
        let length: f32 = points.iter().zip(points.iter().skip(1)).map(|(a, b)| apart(a, b)).sum();
        let (mut behind, mut before) = (0.0, None);
        for point in points {
            behind += before.map_or(0.0, |before| apart(before, point));
            before = Some(point);
            let strength = from + (to - from) * behind / length.max(f32::EPSILON);
            self.mesh.node(self.px(*point), width * self.scale / 2.0, faded(whole, strength));
        }
        self.mesh.ribbon(false);
    }

    /// A line of changing width and colour (module doc).
    fn ink(&mut self, points: &[Dot]) {
        for (index, point) in points.iter().enumerate() {
            if let Some(before) = index.checked_sub(1) {
                self.bend(points, before);
            }
            self.mesh.node(self.px(point.at), point.width * self.scale / 2.0, point.color);
        }
        self.mesh.ribbon(false);
    }

    /// The curve from the point `at` to the next, without the two.
    fn bend(&mut self, points: &[Dot], at: usize) {
        let (Some(from), Some(to)) = (points.get(at), points.get(at + 1)) else { return };
        let (start, here) = (self.px(from.at), self.px(to.at));
        let apart = (here[0] - start[0]).hypot(here[1] - start[1]);
        if apart <= SMOOTH_FROM_PX {
            return;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive count clamped to MAX_PIECES"
        )]
        let pieces = (apart / SMOOTH_FROM_PX).ceil().min(f32::from(MAX_PIECES)) as u16;
        let pos = |index: usize| points.get(index).map(|point| self.px(point.at));
        let lead_in = at.checked_sub(1).and_then(pos).unwrap_or(start);
        let lead_out = pos(at + 2).unwrap_or(here);
        let half = |dot: &Dot| dot.width * self.scale / 2.0;
        let (from_half, to_half) = (half(from), half(to));
        for step in 1..pieces {
            let t = f32::from(step) / f32::from(pieces);
            let colour = std::array::from_fn(|channel| {
                let (a, b) = (from.color[channel], to.color[channel]);
                unit_to_byte((f32::from(a) + (f32::from(b) - f32::from(a)) * t) / 255.0)
            });
            let [x, y] = curve([lead_in, start, here, lead_out], t);
            let inside = [x.clamp(0.0, self.room[0]), y.clamp(0.0, self.room[1])];
            self.mesh.node(inside, from_half + (to_half - from_half) * t, colour);
        }
    }
}

/// Whether [`Way::triangles`] draws `shape`: the frosted glass too, of which it draws nothing.
fn is_triangles(shape: &Shape) -> bool {
    match shape {
        Shape::Polygon { points, .. } => is_convex(points),
        Shape::Line { .. }
        | Shape::Trail { .. }
        | Shape::Rect { .. }
        | Shape::Circle { .. }
        | Shape::Ink { .. }
        | Shape::Glow { .. }
        | Shape::Blur { .. } => true,
        Shape::Cut { .. }
        | Shape::Word { .. }
        | Shape::Text { .. }
        | Shape::Icon { .. }
        | Shape::Picture { .. }
        | Shape::Part(_) => false,
    }
}

/// A point on the Catmull-Rom curve from the second point to the third, with the first before and
/// the last after.
fn curve([lead_in, from, to, lead_out]: [[f32; 2]; 4], t: f32) -> [f32; 2] {
    let axis = |p0: f32, p1: f32, p2: f32, p3: f32| {
        let (t2, t3) = (t * t, t * t * t);
        0.5 * (2.0 * p1
            + (p2 - p0) * t
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
            + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3)
    };
    [axis(lead_in[0], from[0], to[0], lead_out[0]), axis(lead_in[1], from[1], to[1], lead_out[1])]
}

/// Whether the outline through `points` turns one way only.
pub(super) fn is_convex(points: &[[f32; 2]]) -> bool {
    let after = |by: usize| points.iter().copied().cycle().skip(by);
    let (mut left, mut right) = (false, false);
    for ((a, b), c) in points.iter().copied().zip(after(1)).zip(after(2)) {
        let (into, out) = (sub(b, a), sub(c, b));
        let turn = into[0] * out[1] - into[1] * out[0];
        left |= turn < 0.0;
        right |= turn > 0.0;
    }
    !(left && right)
}

#[cfg(test)]
mod tests {
    use backspin_contract::drawing::Drawing;

    use super::*;

    const INK: Color = Color::Rgba(10, 20, 30, 200);

    fn plain(color: Color) -> [u8; 4] {
        match color {
            Color::Rgba(red, green, blue, alpha) => [red, green, blue, alpha],
            _ => [255; 4],
        }
    }

    fn built(drawing: &Drawing, scale: f32) -> (Mesh, usize) {
        let (mut mesh, mut between) = (Mesh::default(), 0);
        walk(&mut mesh, (drawing.size, &drawing.shapes), scale, &plain, &mut |_, _| between += 1);
        (mesh, between)
    }

    #[test]
    fn a_trail_fades_from_its_first_point_to_its_last() {
        let points = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
        let trail = |points| Shape::Trail { points, width: 4.0, color: INK, from: 0.0, to: 1.0 };
        let (mesh, _) = built(&Drawing::new(10.0, 10.0).shape(trail(points.clone())), 1.0);
        let middle = mesh.vertices.iter().skip(1).step_by(4);
        let strength: Vec<u8> = middle.map(|vertex| vertex.colour[3]).collect();
        assert_eq!(strength, [0, 100, 200], "a point that is there twice counts once");
        let one = Drawing::new(10.0, 10.0).shape(trail(points[..1].to_vec()));
        assert_eq!(built(&one, 1.0).0.indices, [] as [u32; 0]);
    }

    /// Regression: 48 surfaces lay over each other and were seen as stripes.
    #[test]
    fn a_shade_gets_darker_without_a_step_in_a_layer_too() {
        let drawing = Drawing::new(10.0, 40.0).shade([0.0, 8.0], [10.0, 32.0], 0.9);
        let (mesh, _) = built(&drawing, 2.0);
        let middle: Vec<_> = mesh.vertices.iter().skip(1).step_by(4).collect();
        assert_eq!((middle[0].pos[1], middle[0].colour), (16.0, [0; 4]));
        let last = middle[middle.len() - 1];
        assert_eq!((last.pos[1], last.colour), (80.0, [0, 0, 0, 230]));
        assert!(middle.is_sorted_by(|up, down| up.colour[3] < down.colour[3]));
    }

    #[test]
    fn what_is_in_a_cut_shows_in_it_alone_and_a_word_is_told_its_room() {
        let word = Shape::Word {
            center: [10.0, 10.0],
            text: "W".to_owned(),
            size: 8.0,
            most: 20.0,
            color: INK,
            face: Face::App,
            is_bold: false,
            is_number: false,
        };
        let plate =
            Shape::Rect { at: [0.0; 2], size: [20.0; 2], round: 0.0, fill: Some(INK), line: None };
        let cut = Shape::Cut { at: [-9.0, 5.0], size: [14.0, 50.0], shapes: vec![plate, word] };
        let drawing = Drawing::new(20.0, 20.0).shape(cut);
        let mut mesh = Mesh::default();
        let mut words = Vec::new();
        walk(&mut mesh, (drawing.size, &drawing.shapes), 2.0, &plain, &mut |_, between| {
            words.push(between);
        });
        let used: Vec<[f32; 2]> =
            mesh.indices.iter().map(|index| mesh.vertices[*index as usize].pos).collect();
        assert!(!used.is_empty() && used.iter().all(|[x, y]| *x <= 10.51 && *y >= 9.49));
        let [Between::Word(word)] = words.as_slice() else { panic!("{words:?}") };
        assert_eq!((word.centre, word.text_px, word.max_width), ([20.0, 20.0], 16.0, 40.0));
        assert_eq!(word.cut, Cut { min: [-18.0, 10.0], max: [10.0, 110.0] });
        let mut alone = Vec::new();
        without_triangles((drawing.size, &drawing.shapes), 2.0, &mut |own| alone.push(own));
        let without_colour = Between::Word(Word { colour: [0; 4], ..*word });
        assert_eq!(alone, [without_colour], "the same without the triangles");
    }

    #[test]
    fn what_is_no_triangle_comes_between_them_and_what_nobody_would_see_is_left_out() {
        let bent = vec![[0.0, 0.0], [2.0, 3.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        assert!(!is_convex(&bent) && is_convex(&bent[2..]));
        let clear = Color::Rgba(1, 2, 3, 0);
        let drawing = Drawing::new(9.0, 9.0)
            .shape(Shape::Polygon { points: bent, fill: INK })
            .text([0.0; 2], "7", 5.0, INK)
            .rect([0.0; 2], [4.0; 2], 0.0, clear)
            .circle([3.0; 2], 2.0, clear)
            .shape(Shape::Blur { at: [0.0; 2], size: [4.0; 2], round: 1.0 });
        let (mesh, between) = built(&drawing, 1.0);
        assert_eq!((mesh.indices.as_slice(), between), ([].as_slice(), 2));
    }
}
