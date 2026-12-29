//! An add-on's own drawing on a view's picture: its shapes in the space it gets, as large as fits
//! and in the middle. Its triangles are the app's ([`crate::mesh`]).

use backspin_contract::drawing::{Anchor, Color, Drawing, Shape};
use backspin_contract::view::Picture;
use resvg::tiny_skia::{Path, PathBuilder};

use crate::canvas::{Ink, Rect, dark, tone};
use crate::mesh::{Between, Cut, Mesh, Word, walk};
use crate::painter::Drawer;
use crate::text::{self, Set, Words};

/// The height of a drawing's line of words, in shares of its size.
const LINE: f32 = 1.3;

pub(crate) fn ink(color: Color) -> Ink {
    match color {
        Color::Tone(own) => tone(own).unwrap_or(dark::TEXT),
        Color::Text => dark::TEXT,
        Color::Muted => dark::MUTED,
        Color::Faint => dark::FAINT,
        Color::Line => dark::LINE_STRONG,
        Color::Surface => dark::PANEL,
        Color::Rgba(red, green, blue, alpha) => [red, green, blue, alpha],
    }
}

/// From a drawing's points to the picture's.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub(crate) at: [f32; 2],
    pub(crate) scale: f32,
}

impl Place {
    fn point(self, [x, y]: [f32; 2]) -> [f32; 2] {
        [self.at[0] + x * self.scale, self.at[1] + y * self.scale]
    }

    fn rect(self, at: [f32; 2], size: [f32; 2]) -> Rect {
        Rect::new(self.point(at), size.map(|side| side * self.scale))
    }

    fn path(self, points: &[[f32; 2]]) -> Option<Path> {
        let mut path = PathBuilder::new();
        let mut points = points.iter().map(|point| self.point(*point));
        let [x, y] = points.next()?;
        path.move_to(x, y);
        for [x, y] in points {
            path.line_to(x, y);
        }
        path.close();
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
        let place = Place { at, scale };
        // The mesh is in pixels, words and the rest in points.
        let pixels = self.canvas.scale();
        let mut mesh = Mesh::default();
        walk(
            &mut mesh,
            (drawing.size, &drawing.shapes),
            scale * pixels,
            &ink,
            &mut |mesh, between| {
                self.canvas.mesh(mesh, at);
                mesh.clear();
                match between {
                    Between::Word(word) => self.word(&word, place, pixels),
                    Between::Other(shape, cut) => {
                        let to_points = |at: [f32; 2]| at.map(|at| at / pixels);
                        let cut = Cut { min: to_points(cut.min), max: to_points(cut.max) };
                        self.other((shape, cut), place);
                    }
                }
            },
        );
        self.canvas.mesh(&mesh, at);
    }

    /// What no triangles draw: a text, an icon, a picture, an outline that bends inwards. `cut` is
    /// told in the picture's points from the drawing's corner.
    pub(crate) fn other(&mut self, (shape, cut): (&Shape, Cut), place: Place) {
        let is_cut = cut != Cut::NONE;
        let before = is_cut.then(|| {
            let size = [cut.max[0] - cut.min[0], cut.max[1] - cut.min[1]];
            let at = [place.at[0] + cut.min[0], place.at[1] + cut.min[1]];
            self.canvas.window(Rect::new(at, size.map(|side| side.max(0.0))))
        });
        let scale = place.scale;
        match shape {
            Shape::Polygon { points, fill } => {
                self.canvas.fill(place.path(points).as_ref(), ink(*fill));
            }
            Shape::Text { at, text, size, color, align } => {
                self.label((text, size * scale), place.point(*at), *align, ink(*color));
            }
            Shape::Icon { at, size, icon, color } => {
                self.canvas.icon(&icon.0, place.rect(*at, [*size; 2]), ink(*color));
            }
            Shape::Picture { at, size, picture, round } => {
                let name = if let Picture::Letters(name) = picture { name } else { "" };
                self.placed((picture, name), place.rect(*at, *size), round * scale);
            }
            _ => {}
        }
        if let Some(before) = before {
            self.canvas.window_ends(before);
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

    /// A word on a key: the middle of its capitals at a point, as wide as its room at the most.
    fn word(&mut self, word: &Word<'_>, place: Place, pixels: f32) {
        let size = word.text_px / pixels;
        if !(size > 0.0 && size <= 2.0 * crate::HIGH) {
            return;
        }
        let to_points = |[x, y]: [f32; 2]| [place.at[0] + x / pixels, place.at[1] + y / pixels];
        let is_cut = word.cut != Cut::NONE;
        let before = is_cut.then(|| {
            let (min, max) = (to_points(word.cut.min), to_points(word.cut.max));
            let size = [(max[0] - min[0]).max(0.0), (max[1] - min[1]).max(0.0)];
            self.canvas.window(Rect::new(min, size))
        });
        self.words.begin_with(text::file_of(word.face, word.is_bold));
        let weight = if word.is_bold { 700 } else { 500 };
        let set = Set { size, line: size * LINE, weight };
        let lines = self.words.lines(word.text, set, f32::INFINITY, true);
        let most = word.max_width / pixels;
        let part = (most / Words::size(&lines, set)[0].max(f32::EPSILON)).clamp(0.0, 1.0);
        let set = Set { size: size * part, line: set.line * part, weight };
        let [width, height] = Words::size(&lines, set);
        let [x, y] = to_points(word.centre);
        let corner = [x - width / 2.0, y - height / 2.0];
        let path = self.words.outline(&lines, set, (corner, width, 0.5));
        self.canvas.fill(path.as_ref(), word.colour);
        self.words.begin_with(None);
        if let Some(before) = before {
            self.canvas.window_ends(before);
        }
    }
}
