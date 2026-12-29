//! A [`Drawing`] on the screen: a chart or a map in a view, a layer over the player's picture.
//!
//! - **It keeps its proportions.** The drawing stands as large as its room allows, in the middle
//!   of it; lines, words and corners grow with it.
//! - **It ends at its room.** What a shape has beyond it is cut.
//! - **Its corners are its own.** The rounding a theme gives the app's cards
//!   (`ui_theme::theme::look`) does not reach the shapes: a drawing is a picture, and an export
//!   draws the same one.

use backspin_contract::drawing::{Anchor, Color, Dot, Drawing, Face, Shape, curve};
use egui::epaint::{Mesh, PathShape, PathStroke, RectShape, Vertex, WHITE_UV};
use egui::{Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::{Palette, icons, tokens::TypeRole};

use crate::parts::{Pictures, Shown};
use crate::{limits, look};

/// The longest straight piece of a curved line, in points.
const PIECE: f32 = 2.0;
/// The width over which the edge of a trail fades, in points.
const FEATHER: f32 = 1.0;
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
    let hand = Hand { painter, rect, scale };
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
            if let Some((_, color)) = line {
                fix(color);
            }
        }
        Shape::Ink { edge, .. } => edge.iter_mut().for_each(|(_, color)| fix(color)),
        Shape::Cut { shapes, .. } => {
            for shape in shapes {
                settle(shape, palette);
            }
        }
        Shape::Picture { .. } => {}
    }
}

/// The painter with the way from the drawing's points to the screen's.
struct Hand {
    painter: Painter,
    rect: Rect,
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

    fn stroke(&self, line: Option<(f32, Color)>, palette: &Palette) -> Stroke {
        line.map_or(Stroke::NONE, |(width, own)| {
            Stroke::new(width * self.scale, color(own, palette))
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
            Shape::Trail { points, width, color: own, from, to } => {
                let (width, own) = (width * self.scale, color(*own, palette));
                self.painter.add(trail(&self.all(points), width, own, (*from, *to)));
            }
            Shape::Polygon { points, fill } => {
                self.polygon(&self.all(points), color(*fill, palette));
            }
            Shape::Rect { at, size, round, fill, line } => {
                let path = rounded(self.room(*at, *size), round * self.scale);
                let stroke = self.stroke(*line, palette);
                self.painter.add(PathShape::convex_polygon(path, filled(*fill), stroke));
            }
            Shape::Circle { at, radius, fill, line } => {
                let stroke = self.stroke(*line, palette);
                self.painter.circle(self.at(*at), radius * self.scale, filled(*fill), stroke);
            }
            Shape::Ink { points, edge } => {
                let edge = edge.map(|(beyond, own)| (beyond * self.scale, color(own, palette)));
                self.ink(points, edge);
            }
            Shape::Glow { at, size, round, reach, color: own } => {
                let (round, reach) = (round * self.scale, reach * self.scale);
                self.painter.add(glow(self.room(*at, *size), round, (reach, color(*own, palette))));
            }
            Shape::Cut { at, size, shapes } => {
                let clip = self.painter.clip_rect().intersect(self.room(*at, *size));
                let hand = Hand { painter: self.painter.with_clip_rect(clip), ..*self };
                for shape in shapes {
                    hand.shape(shape, ink);
                }
            }
            Shape::Word { center, text, size, most, color: own, face, is_bold } => {
                let Some(size) = self.letters(*size) else { return };
                let font = FontId::new(size, self.family(*face, *is_bold));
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

    fn ink(&self, points: &[Dot], edge: Option<(f32, Color32)>) {
        let drawn = curve(points, PIECE / self.scale);
        let line = |wider: f32, own: Option<Color32>| {
            let point = |dot: &Dot| {
                let [red, green, blue, alpha] = dot.color;
                let color = own.map_or_else(
                    || Color32::from_rgba_unmultiplied(red, green, blue, alpha),
                    |own| own.gamma_multiply_u8(alpha),
                );
                (self.at(dot.at), dot.width * self.scale + wider, color)
            };
            strip(drawn.iter().map(point).collect())
        };
        if let Some((beyond, color)) = edge {
            self.painter.add(line(2.0 * beyond, Some(color)));
        }
        self.painter.add(line(0.0, None));
    }

    /// The size of letters on the screen; `None` for what an export does not draw either
    /// (`bsp-draw`): none, or higher than two pictures.
    fn letters(&self, size: f32) -> Option<f32> {
        (size > 0.0 && size <= 2.0 * PICTURE).then(|| (size * self.scale).min(LETTERS))
    }

    fn family(&self, face: Face, is_bold: bool) -> FontFamily {
        let (weight, axis) =
            if is_bold { (TextWeight::Bold, 700) } else { (TextWeight::Medium, 500) };
        // Segoe UI has no weight between its two files.
        let file = match face {
            Face::App => None,
            Face::Bahnschrift => Some("bahnschrift.ttf"),
            Face::SegoeUi if is_bold => Some("segoeuib.ttf"),
            Face::SegoeUi => Some("segoeui.ttf"),
        };
        let own = file.and_then(|file| fonts::system_face(self.painter.ctx(), file, axis));
        own.unwrap_or_else(|| fonts::family(weight))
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
        let edge = PathStroke::new(FEATHER / 2.0, fill);
        self.painter.add(PathShape::closed_line(points.to_vec(), edge));
    }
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

/// A line of `width` along `points` whose strength runs from `from` to `to` over its length. One
/// strip with soft edges, so that no joint is darker than the line.
fn trail(points: &[Pos2], width: f32, color: Color32, (from, to): (f32, f32)) -> Mesh {
    let whole: f32 = points.iter().zip(points.iter().skip(1)).map(|(a, b)| a.distance(*b)).sum();
    let mut gone = 0.0;
    let mut before: Option<Pos2> = None;
    let drawn = points.iter().map(|&point| {
        gone += before.map_or(0.0, |before| before.distance(point));
        before = Some(point);
        let strength = (from + (to - from) * gone / whole.max(f32::EPSILON)).clamp(0.0, 1.0);
        (point, width, color.gamma_multiply(strength))
    });
    strip(drawn.collect())
}

/// A line through points, each with the line's width and colour there: one strip with soft edges.
fn strip(mut path: Vec<(Pos2, f32, Color32)>) -> Mesh {
    let mut mesh = Mesh::default();
    path.dedup_by(|next, last| next.0.distance_sq(last.0) < 1e-4);
    if path.len() < 2 {
        return mesh;
    }
    let mut before: Option<Pos2> = None;
    for (at, &(point, width, color)) in path.iter().enumerate() {
        let (inner, outer) =
            ((width - FEATHER).max(0.0) / 2.0, width.max(FEATHER) / 2.0 + FEATHER / 2.0);
        // A line thinner than the feather is as wide as it, and as much fainter.
        let thin = (width / FEATHER).min(1.0);
        let into = before.map(|before| (point - before).normalized());
        let out = path.get(at + 1).map(|after| (after.0 - point).normalized());
        let first = into.or(out).unwrap_or_default();
        let along = (first + out.or(into).unwrap_or_default()).normalized();
        // The outside of a sharp bend is cut off at twice the width.
        let across = along.rot90() / first.dot(along).max(0.5);
        let own = color.gamma_multiply(thin);
        let none = Color32::TRANSPARENT;
        for (off, color) in [(-outer, none), (-inner, own), (inner, own), (outer, none)] {
            mesh.vertices.push(Vertex { pos: point + across * off, uv: WHITE_UV, color });
        }
        before = Some(point);
    }
    let rows = u32::try_from(path.len()).unwrap_or(0);
    for row in 1..rows {
        for column in 0..3 {
            let (above, below) = ((row - 1) * 4 + column, row * 4 + column);
            mesh.add_triangle(above, above + 1, below);
            mesh.add_triangle(above + 1, below + 1, below);
        }
    }
    mesh
}

/// Light around `rect`: `color` at its edge, clear `reach` outside it.
fn glow(rect: Rect, round: f32, (reach, color): (f32, Color32)) -> Mesh {
    let mut mesh = Mesh::default();
    // A corner of any size, so that both outlines have the same points.
    let round = round.max(0.01);
    let ends = rounded(rect, round).into_iter().zip(rounded(rect.expand(reach), round + reach));
    for (near, far) in ends {
        mesh.colored_vertex(near, color);
        mesh.colored_vertex(far, Color32::TRANSPARENT);
    }
    let count = u32::try_from(mesh.vertices.len()).unwrap_or(0);
    for near in (0..count).step_by(2) {
        let next = (near + 2) % count;
        mesh.add_triangle(near, near + 1, next);
        mesh.add_triangle(near + 1, next + 1, next);
    }
    mesh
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

    #[test]
    fn a_trail_fades_from_its_first_point_to_its_last() {
        let points = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0)];
        let mesh = trail(&points, 4.0, Color32::WHITE, (0.0, 1.0));
        let middle = mesh.vertices.iter().skip(1).step_by(4);
        let strength: Vec<u8> = middle.map(|vertex| vertex.color.a()).collect();
        assert_eq!(strength, [0, 128, 255], "a point that is there twice counts once");
        assert!(trail(&points[..1], 4.0, Color32::WHITE, (0.0, 1.0)).is_empty());
    }
}
