//! An add-on's own drawing: its shapes in the space it gets, as large as fits and in the middle.

use backspin_contract::drawing::{Anchor, Color, Dot, Drawing, Face, Shape, curve};
use resvg::tiny_skia::{Path, PathBuilder};

use crate::canvas::{Ink, Rect, dark, faded, tone};
use crate::layout::Drawer;
use crate::text::{Set, Words};

/// The height of a drawing's line of words, in shares of its size.
const LINE: f32 = 1.3;

fn ink(color: Color) -> Ink {
    match color {
        Color::Tone(own) => tone(own).unwrap_or(dark::TEXT),
        Color::Text => dark::TEXT,
        Color::Muted => dark::MUTED,
        Color::Faint => dark::FAINT,
        Color::Line => dark::LINE,
        Color::Surface => dark::PANEL,
        Color::Rgba(red, green, blue, alpha) => [red, green, blue, alpha],
    }
}

/// From a drawing's points to the picture's.
#[derive(Clone, Copy)]
struct Place {
    at: [f32; 2],
    scale: f32,
}

impl Place {
    fn point(self, [x, y]: [f32; 2]) -> [f32; 2] {
        [self.at[0] + x * self.scale, self.at[1] + y * self.scale]
    }

    fn rect(self, at: [f32; 2], size: [f32; 2]) -> Rect {
        Rect::new(self.point(at), size.map(|side| side * self.scale))
    }

    fn path(self, points: &[[f32; 2]], is_closed: bool) -> Option<Path> {
        let mut path = PathBuilder::new();
        let mut points = points.iter().map(|point| self.point(*point));
        let [x, y] = points.next()?;
        path.move_to(x, y);
        for [x, y] in points {
            path.line_to(x, y);
        }
        if is_closed {
            path.close();
        }
        path.finish()
    }
}

impl Drawer<'_> {
    pub(crate) fn shapes(&mut self, drawing: &Drawing, rect: Rect) {
        let [width, height] = drawing.size;
        let scale = (rect.size[0] / width).min(rect.size[1] / height);
        if !scale.is_finite() || scale <= 0.0 {
            return;
        }
        let centre = rect.centre();
        let at = [centre[0] - width * scale / 2.0, centre[1] - height * scale / 2.0];
        for shape in &drawing.shapes {
            self.shape(shape, Place { at, scale });
        }
    }

    fn shape(&mut self, shape: &Shape, place: Place) {
        let scale = place.scale;
        match shape {
            Shape::Line { points, width, color } => {
                self.line(place.path(points, false).as_ref(), (width * scale, ink(*color)), false);
            }
            Shape::Trail { points, width, color, from, to } => {
                let count = points.len().saturating_sub(1);
                for (at, part) in points.windows(2).enumerate() {
                    #[expect(clippy::cast_precision_loss, reason = "a share of a line")]
                    let along = (at as f32 + 0.5) / count as f32;
                    let ink = faded(ink(*color), from + (to - from) * along);
                    self.line(place.path(part, false).as_ref(), (width * scale, ink), true);
                }
            }
            Shape::Polygon { points, fill } => {
                self.canvas.fill(place.path(points, true).as_ref(), ink(*fill));
            }
            Shape::Rect { at, size, round, fill, line } => {
                self.surface(place.rect(*at, *size), round * scale, *fill, line_of(*line, scale));
            }
            Shape::Circle { at, radius, fill, line } => {
                let corner = [at[0] - radius, at[1] - radius];
                let rect = place.rect(corner, [radius * 2.0; 2]);
                self.surface(rect, radius * scale, *fill, line_of(*line, scale));
            }
            Shape::Text { at, text, size, color, align } => {
                self.label((text, size * scale), place.point(*at), *align, ink(*color));
            }
            Shape::Ink { points, edge } => self.ink(points, *edge, place),
            Shape::Glow { at, size, round, reach, color } => {
                self.glow(place.rect(*at, *size), round * scale, (reach * scale, ink(*color)));
            }
            Shape::Cut { at, size, shapes } => {
                let before = self.canvas.window(place.rect(*at, *size));
                for shape in shapes {
                    self.shape(shape, place);
                }
                self.canvas.window_ends(before);
            }
            Shape::Word { center, text, size, most, color, face, is_bold } => {
                let own = (text.as_str(), if *is_bold { 700 } else { 500 });
                let sizes = (size * scale, most * scale);
                self.words.begin_with(file_of(*face, *is_bold));
                self.word(own, sizes, place.point(*center), ink(*color));
                self.words.begin_with(None);
            }
            Shape::Icon { at, size, icon, color } => {
                self.canvas.icon(&icon.0, place.rect(*at, [*size; 2]), ink(*color));
            }
            Shape::Picture { at, size, picture, round } => {
                self.placed((picture, ""), place.rect(*at, *size), round * scale);
            }
        }
    }

    fn label(&mut self, (text, size): (&str, f32), [x, y]: [f32; 2], align: Anchor, ink: Ink) {
        // Of letters higher than two pictures nothing could be read.
        if !(size > 0.0 && size <= 2.0 * crate::HIGH) {
            return;
        }
        let set = Set { size, line: size * LINE, weight: 400 };
        let lines = self.words.lines(text, set, f32::INFINITY, false);
        let [width, height] = Words::size(&lines, set);
        let (beside, above) = match align {
            Anchor::LeftTop => (0.0, 0.0),
            Anchor::CenterTop => (0.5, 0.0),
            Anchor::RightTop => (1.0, 0.0),
            Anchor::LeftMiddle => (0.0, 0.5),
            Anchor::Center => (0.5, 0.5),
            Anchor::RightMiddle => (1.0, 0.5),
        };
        let corner = [x - width * beside, y - height * above];
        let path = self.words.outline(&lines, set, (corner, width, beside));
        self.canvas.fill(path.as_ref(), ink);
    }

    /// A line of changing width and colour, in short pieces; its edge first.
    fn ink(&mut self, points: &[Dot], edge: Option<(f32, Color)>, place: Place) {
        let scale = place.scale;
        let drawn = curve(points, 2.0 / scale);
        let edge = edge.map(|(beyond, color)| (2.0 * beyond, Some(ink(color))));
        for (wider, own) in edge.into_iter().chain([(0.0, None)]) {
            for [from, to] in drawn.array_windows::<2>() {
                let alpha = f32::midpoint(from.color[3].into(), to.color[3].into()) / 255.0;
                let [red, green, blue, _] = to.color;
                let ink = faded(own.unwrap_or([red, green, blue, 255]), alpha);
                let width = (f32::midpoint(from.width, to.width) + wider) * scale;
                let path = place.path(&[from.at, to.at], false);
                self.line(path.as_ref(), (width, ink), true);
            }
        }
    }

    /// Light around `rect`, in rings of a point that grow fainter.
    fn glow(&mut self, rect: Rect, round: f32, (reach, ink): (f32, Ink)) {
        for ring in (0_u8..64).map(f32::from).take_while(|ring| *ring < reach) {
            let ink = faded(ink, 1.0 - (ring + 0.5) / reach);
            self.canvas.edge(rect.shrunk(-ring - 1.0), round + ring + 1.0, (1.0, ink));
        }
    }

    /// A word on a key: the middle of its capitals at a point, as wide as `most` at the most.
    fn word(
        &mut self,
        (text, weight): (&str, u16),
        (size, most): (f32, f32),
        [x, y]: [f32; 2],
        ink: Ink,
    ) {
        if !(size > 0.0 && size <= 2.0 * crate::HIGH) {
            return;
        }
        let set = Set { size, line: size * LINE, weight };
        let lines = self.words.lines(text, set, f32::INFINITY, true);
        let part = (most / Words::size(&lines, set)[0].max(f32::EPSILON)).clamp(0.0, 1.0);
        let set = Set { size: size * part, line: set.line * part, weight };
        let [width, height] = Words::size(&lines, set);
        let corner = [x - width / 2.0, y - height / 2.0];
        let path = self.words.outline(&lines, set, (corner, width, 0.5));
        self.canvas.fill(path.as_ref(), ink);
    }

    fn surface(&mut self, rect: Rect, round: f32, fill: Option<Color>, line: Option<(f32, Ink)>) {
        if let Some(fill) = fill {
            self.canvas.rect(rect, round, ink(fill));
        }
        if let Some(line) = line {
            self.canvas.edge(rect, round, line);
        }
    }
}

/// The file of a face that is Windows' own, as the player takes it.
const fn file_of(face: Face, is_bold: bool) -> Option<&'static str> {
    match face {
        Face::App => None,
        Face::Bahnschrift => Some("bahnschrift.ttf"),
        Face::SegoeUi if is_bold => Some("segoeuib.ttf"),
        Face::SegoeUi => Some("segoeui.ttf"),
    }
}

fn line_of(line: Option<(f32, Color)>, scale: f32) -> Option<(f32, Ink)> {
    line.map(|(width, color)| (width * scale, ink(color)))
}
