//! A [`Drawing`] on the screen: a chart or a map in a view ([`paint`]), a layer over the player's
//! picture ([`Laid`]).
//!
//! - **It keeps its proportions.** The drawing stands as large as its room allows, in the middle
//!   of it; lines, words and corners grow with it.
//! - **It ends at its room.** What a shape has beyond it is cut.
//! - **Its corners are its own.** The rounding a theme gives the app's cards
//!   (`ui_theme::theme::look`) does not reach the shapes: a drawing is a picture, and an export
//!   draws the same one.

mod laid;

use backspin_contract::drawing::{Anchor, Color, Drawing, Face, Shape, Stroke as Line};
use egui::epaint::{Mesh, PathShape, PathStroke, RectShape};
use egui::{
    Align2, Color32, Context, FontFamily, FontId, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2,
};
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::{Palette, icons, tokens::TypeRole};

pub use laid::Laid;

use crate::parts::{Pictures, Shown};
use crate::{limits, look};

/// The line that softens the edge of an outline cut into triangles, in points.
const HAIRLINE: f32 = 0.5;
/// The steps of a quarter circle in a rounded corner.
const ARC: u8 = 8;

/// The height of a layer's picture (`bsp_draw::HIGH`).
const PICTURE: f32 = 360.0;
/// The largest letters on the screen: larger ones would fill the store of the drawn letters.
const LETTERS: f32 = 256.0;

/// What a drawing takes from the app: the colours of its theme and the pictures of its add-on.
pub struct Ink<'a> {
    pub palette: &'a Palette,
    pub addon: &'a str,
    pub pictures: &'a mut dyn Pictures,
}

/// Where a drawing of `size` stands in `room` (module doc), and how much larger than it says.
pub fn place(size: [f32; 2], room: Rect) -> (Rect, f32) {
    let [width, height] = size;
    if !(width > 0.0 && height > 0.0) {
        return (Rect::from_center_size(room.center(), Vec2::ZERO), 0.0);
    }
    let scale = (room.width() / width).min(room.height() / height).max(0.0);
    (Rect::from_center_size(room.center(), vec2(width, height) * scale), scale)
}

/// Paints `drawing` into `room`.
pub fn paint(painter: &Painter, room: Rect, drawing: &Drawing, ink: &mut Ink<'_>) {
    let (rect, scale) = place(drawing.size, room);
    if scale <= 0.0 || !scale.is_finite() || !painter.clip_rect().intersects(rect) {
        return;
    }
    let painter = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    let hand = Hand { painter, rect, size: drawing.size, scale };
    for shape in &drawing.shapes {
        hand.shape(shape, ink);
    }
}

/// The colour of `color` in `palette`.
fn color(color: Color, palette: &Palette) -> Color32 {
    match color {
        Color::Tone(tone) => look::tone(tone, palette).unwrap_or(palette.text_primary),
        Color::Text => palette.text_primary,
        Color::Muted => palette.text_secondary,
        Color::Faint => palette.text_faint,
        Color::Line => palette.line_strong,
        Color::Surface => palette.panel,
        Color::Rgba(red, green, blue, alpha) => {
            Color32::from_rgba_unmultiplied(red, green, blue, alpha)
        }
    }
}

/// `drawing` with every colour as `palette` has it, for where no theme is: an export.
pub fn settled(drawing: &Drawing, palette: &Palette) -> Drawing {
    let mut own = drawing.clone();
    own.shapes.iter_mut().for_each(|shape| settle(shape, palette));
    own
}

fn settle(shape: &mut Shape, palette: &Palette) {
    let fix = |own: &mut Color| {
        if !matches!(own, Color::Rgba(..)) {
            let [red, green, blue, alpha] = color(*own, palette).to_srgba_unmultiplied();
            *own = Color::Rgba(red, green, blue, alpha);
        }
    };
    match shape {
        Shape::Line { color, .. }
        | Shape::Trail { color, .. }
        | Shape::Polygon { fill: color, .. }
        | Shape::Glow { color, .. }
        | Shape::Word { color, .. }
        | Shape::Text { color, .. }
        | Shape::Icon { color, .. } => fix(color),
        Shape::Rect { fill, line, .. } | Shape::Circle { fill, line, .. } => {
            fill.iter_mut().for_each(fix);
            line.iter_mut().map(|own| &mut own.color).for_each(fix);
        }
        Shape::Cut { shapes, .. } => {
            for shape in shapes {
                settle(shape, palette);
            }
        }
        Shape::Ink { .. } | Shape::Blur { .. } | Shape::Picture { .. } => {}
    }
}

/// The painter with the way from the drawing's points to the screen's.
struct Hand {
    painter: Painter,
    rect: Rect,
    /// The drawing's own size.
    size: [f32; 2],
    scale: f32,
}

impl Hand {
    fn at(&self, [x, y]: [f32; 2]) -> Pos2 {
        self.rect.min + vec2(x, y) * self.scale
    }

    fn room(&self, at: [f32; 2], [width, height]: [f32; 2]) -> Rect {
        Rect::from_min_size(self.at(at), vec2(width, height) * self.scale)
    }

    fn all(&self, points: &[[f32; 2]]) -> Vec<Pos2> {
        points.iter().map(|point| self.at(*point)).collect()
    }

    fn stroke(&self, line: Option<Line>, palette: &Palette) -> Stroke {
        line.map_or(Stroke::NONE, |own| {
            Stroke::new(own.width * self.scale, color(own.color, palette))
        })
    }

    fn shape(&self, shape: &Shape, ink: &mut Ink<'_>) {
        let palette = ink.palette;
        let filled =
            |fill: Option<Color>| fill.map_or(Color32::TRANSPARENT, |own| color(own, palette));
        match shape {
            Shape::Line { points, width, color: own } => {
                let stroke = PathStroke::new(width * self.scale, color(*own, palette));
                self.painter.add(PathShape::line(self.all(points), stroke));
            }
            Shape::Polygon { points, fill } => {
                self.polygon(&self.all(points), color(*fill, palette));
            }
            Shape::Rect { at, size, round, fill, line } => {
                let path = rounded(self.room(*at, *size), round * self.scale);
                let stroke = self.stroke(*line, palette);
                self.painter.add(PathShape::convex_polygon(path, filled(*fill), stroke));
            }
            Shape::Circle { at, radius, fill, line, dashes: 0 } => {
                let stroke = self.stroke(*line, palette);
                self.painter.circle(self.at(*at), radius * self.scale, filled(*fill), stroke);
            }
            Shape::Trail { .. }
            | Shape::Circle { .. }
            | Shape::Ink { .. }
            | Shape::Glow { .. }
            | Shape::Blur { .. } => {
                let room = (self.rect.min, self.size, self.scale);
                let per_point = self.painter.pixels_per_point();
                self.painter.add(laid::triangles(room, per_point, shape, ink));
            }
            Shape::Cut { at, size, shapes } => {
                let clip = self.painter.clip_rect().intersect(self.room(*at, *size));
                let hand = Hand { painter: self.painter.with_clip_rect(clip), ..*self };
                for shape in shapes {
                    hand.shape(shape, ink);
                }
            }
            Shape::Word { center, text, size, most, color: own, face, is_bold, .. } => {
                let Some(size) = self.letters(*size) else { return };
                let font = FontId::new(size, family(self.painter.ctx(), *face, *is_bold));
                self.word(self.at(*center), (text, font), most * self.scale, color(*own, palette));
            }
            Shape::Text { at, text, size, color: own, align } => {
                let Some(size) = self.letters(*size) else { return };
                // Whole half points: a drawing that is sized needs no new glyphs in every frame.
                let size = (size * 2.0).round().max(2.0) / 2.0;
                let font = TypeRole::Body.font_at(size);
                self.painter.text(self.at(*at), anchor(*align), text, font, color(*own, palette));
            }
            Shape::Icon { at, size, icon, color: own } => {
                let (icon, size) = (look::icon(icon), size * self.scale);
                icons::paint(&self.painter, icon, self.at(*at), size, color(*own, palette));
            }
            Shape::Picture { at, size, picture, round } => {
                let rect = self.room(*at, *size);
                let ctx = self.painter.ctx();
                let shown = ink.pictures.picture(ctx, ink.addon, picture, rect.size());
                if let Shown::Ready(texture, size) = shown {
                    let round = egui::CornerRadius::from(round * self.scale);
                    let shape = RectShape::filled(rect, round, Color32::WHITE);
                    self.painter.add(shape.with_texture(texture, cover(size, rect.size())));
                }
            }
        }
    }

    /// The size of letters on the screen; `None` for what an export does not draw either
    /// (`bsp-draw`): none, or higher than two pictures.
    fn letters(&self, size: f32) -> Option<f32> {
        (size > 0.0 && size <= 2.0 * PICTURE).then(|| (size * self.scale).min(LETTERS))
    }

    /// `text` with the middle of its capitals at `center`, smaller when it is wider than `most`.
    fn word(&self, center: Pos2, (text, mut font): (&str, FontId), most: f32, color: Color32) {
        let set = |font: &FontId| self.painter.layout_no_wrap(text.to_owned(), font.clone(), color);
        let mut words = set(&font);
        if words.size().x > most && most > 0.0 {
            font.size *= most / words.size().x;
            words = set(&font);
        }
        let middle = vec2(words.size().x / 2.0, fonts::optical_center(&self.painter, &font));
        self.painter.galley(center - middle, words, color);
    }

    /// A filled polygon of any outline that does not cross itself.
    fn polygon(&self, points: &[Pos2], fill: Color32) {
        if is_convex(points) {
            self.painter.add(PathShape::convex_polygon(points.to_vec(), fill, Stroke::NONE));
            return;
        }
        // More take longer than a frame; what comes from an add-on was looked at already.
        if points.len() > limits::OUTLINE {
            return;
        }
        let mut mesh = Mesh::default();
        for &pos in points {
            mesh.colored_vertex(pos, fill);
        }
        for [a, b, c] in ears(points) {
            mesh.add_triangle(a, b, c);
        }
        self.painter.add(mesh);
        // The mesh has hard edges; a hairline in the same colour softens them.
        let edge = PathStroke::new(HAIRLINE, fill);
        self.painter.add(PathShape::closed_line(points.to_vec(), edge));
    }
}

/// The letters of a word; the app's where this PC has not the ones asked for.
fn family(ctx: &Context, face: Face, is_bold: bool) -> FontFamily {
    let (weight, axis) = if is_bold { (TextWeight::Bold, 700) } else { (TextWeight::Medium, 500) };
    // Segoe UI has no weight between its two files.
    let file = match face {
        Face::App => None,
        Face::Narrow => Some("bahnschrift.ttf"),
        Face::Plain if is_bold => Some("segoeuib.ttf"),
        Face::Plain => Some("segoeui.ttf"),
    };
    let own = file.and_then(|file| fonts::system_face(ctx, file, axis));
    own.unwrap_or_else(|| fonts::family(weight))
}

const fn anchor(align: Anchor) -> Align2 {
    match align {
        Anchor::LeftTop => Align2::LEFT_TOP,
        Anchor::CenterTop => Align2::CENTER_TOP,
        Anchor::RightTop => Align2::RIGHT_TOP,
        Anchor::LeftMiddle => Align2::LEFT_CENTER,
        Anchor::Center => Align2::CENTER_CENTER,
        Anchor::RightMiddle => Align2::RIGHT_CENTER,
    }
}

/// The part of a texture of `size` that fills `room` without changing its proportions.
fn cover(size: Vec2, room: Vec2) -> Rect {
    let size = size.max(Vec2::splat(1.0));
    let scale = (room / size).max_elem().max(f32::EPSILON);
    let part = room / (size * scale);
    Rect::from_center_size(pos2(0.5, 0.5), part.min(Vec2::splat(1.0)))
}

/// The outline of `rect` with corners of `round`.
fn rounded(rect: Rect, round: f32) -> Vec<Pos2> {
    let round = round.min(rect.size().min_elem() / 2.0);
    if round <= 0.0 {
        return vec![rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    }
    let inner = rect.shrink(round);
    let corners = [inner.left_top(), inner.right_top(), inner.right_bottom(), inner.left_bottom()];
    let mut path = Vec::with_capacity(4 * (usize::from(ARC) + 1));
    for (quarter, centre) in (2_u8..).zip(corners) {
        for step in 0..=ARC {
            let turn = f32::from(quarter) + f32::from(step) / f32::from(ARC);
            path.push(centre + Vec2::angled(turn * std::f32::consts::FRAC_PI_2) * round);
        }
    }
    path
}

/// Which way the corner `a`, `b`, `c` turns.
fn turn(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    let (into, out) = (b - a, c - b);
    into.x * out.y - into.y * out.x
}

fn is_convex(points: &[Pos2]) -> bool {
    let after = |by: usize| points.iter().copied().cycle().skip(by);
    let (mut left, mut right) = (false, false);
    for ((a, b), c) in points.iter().copied().zip(after(1)).zip(after(2)) {
        let turn = turn(a, b, c);
        left |= turn < 0.0;
        right |= turn > 0.0;
    }
    !(left && right)
}

/// The triangles of a polygon: one corner after another that has no other point in it is cut off.
fn ears(points: &[Pos2]) -> Vec<[u32; 3]> {
    let next = points.iter().cycle().skip(1);
    let area: f32 = points.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum();
    let way = area.signum();
    let mut left: Vec<(u32, Pos2)> = (0_u32..).zip(points.iter().copied()).collect();
    let mut triangles = Vec::with_capacity(points.len().saturating_sub(2));
    while left.len() > 2 {
        // The first corner stands last in turn: rotating brings each to the front.
        let ear = (0..left.len()).find_map(|_| {
            left.rotate_left(1);
            let &[a, b, c, ref others @ ..] = left.as_slice() else { return None };
            let holds = |&(_, p): &(u32, Pos2)| {
                [(a, b), (b, c), (c, a)].iter().all(|(from, to)| turn(from.1, to.1, p) * way >= 0.0)
            };
            let is_ear = turn(a.1, b.1, c.1) * way > 0.0 && !others.iter().any(holds);
            is_ear.then_some([a.0, b.0, c.0])
        });
        // An outline that crosses itself has no ear left: what is cut so far stands.
        let Some(ear) = ear else { break };
        triangles.push(ear);
        left.remove(1);
    }
    triangles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_keeps_its_proportions_in_the_middle_of_its_room() {
        let room = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 100.0));
        let (rect, scale) = place([50.0, 50.0], room);
        assert_eq!((rect, scale), (Rect::from_center_size(room.center(), vec2(100.0, 100.0)), 2.0));
        assert!(place([0.0, 50.0], room).1 <= 0.0, "nothing to draw");
    }

    /// The area under a line of a chart, which bends inwards.
    #[test]
    fn a_polygon_that_bends_inwards_is_filled_and_no_more() {
        let points =
            [[0.0, 0.0], [2.0, 3.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]].map(|[x, y]| pos2(x, y));
        assert!(!is_convex(&points));
        let triangles = ears(&points);
        let at = |own: u32| points[usize::try_from(own).unwrap()];
        let filled: f32 =
            triangles.iter().map(|&[a, b, c]| turn(at(a), at(b), at(c)).abs() / 2.0).sum();
        assert_eq!(triangles.len(), 3);
        assert!((filled - 10.0).abs() < 1e-4, "{filled}");
    }
}
