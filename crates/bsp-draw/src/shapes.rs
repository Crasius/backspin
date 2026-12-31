//! An add-on's own drawing on a view's picture: its shapes where the core says it stands. Its
//! triangles are the app's ([`crate::mesh`]).

use backspin_contract::drawing::{Anchor, Color, Hue, Shape};
use backspin_contract::view::Picture;
use bsp_view::{Frame, Rgba};
use resvg::tiny_skia::{Path, PathBuilder};

use crate::canvas::{Ink, Rect, dark, faded, tone};
use crate::mesh::{Between, Cut, Mesh, Scales, Word, walk};
use crate::painter::{Drawer, area};
use crate::text::{self, Set, Words};

/// The height of a drawing's line of words, in shares of its size.
const LINE: f32 = 1.3;

/// A colour of an add-on in the dark theme; `own` is that of the words around it.
pub(crate) fn ink(color: Color, own: Ink) -> Ink {
    let (hue, strength) = match color {
        Color::Tone(own) => (Hue::Tone(own), 255),
        Color::Text => (Hue::Text, 255),
        Color::Muted => (Hue::Muted, 255),
        Color::Faint => (Hue::Faint, 255),
        Color::Line => (Hue::Line, 255),
        Color::Surface => (Hue::Surface, 255),
        Color::Rgba(red, green, blue, alpha) => return [red, green, blue, alpha],
        Color::Pair(dark, _) => return dark,
        Color::Of(hue, strength) => (hue, strength),
    };
    let hue = match hue {
        Hue::Tone(own) => tone(own).unwrap_or(dark::TEXT),
        Hue::Ink => own,
        Hue::Text | Hue::OnPicture => dark::TEXT,
        Hue::Muted => dark::MUTED,
        Hue::Faint => dark::FAINT,
        Hue::Line => dark::LINE_STRONG,
        Hue::Edge => dark::EDGE,
        Hue::Ground => dark::GROUND,
        Hue::Surface => dark::PANEL,
        Hue::Control => dark::BUTTON,
        Hue::Field => dark::FIELD,
        Hue::Hover => dark::HOVER,
        Hue::Pressed => dark::PRESSED,
        Hue::OnAccent => dark::ON_ACCENT,
        Hue::Scrim => dark::SCRIM,
    };
    faded(hue, f32::from(strength) / 255.0)
}

/// From a drawing's points to the picture's.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub(crate) at: [f32; 2],
    pub(crate) scales: Scales,
}

impl Place {
    fn point(self, [x, y]: [f32; 2]) -> [f32; 2] {
        [self.at[0] + x * self.scales.across, self.at[1] + y * self.scales.down]
    }

    fn rect(self, at: [f32; 2], size: [f32; 2]) -> Rect {
        Rect::new(self.point(at), [size[0] * self.scales.across, size[1] * self.scales.down])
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
    /// The shapes of a drawing that stands in `frame`, and ends there.
    pub(crate) fn shapes(&mut self, shapes: &[Shape], frame: &Frame, own: Rgba) {
        let at = [frame.rect.min.x, frame.rect.min.y];
        let Frame { across, down, scale: size, .. } = *frame;
        let place = Place { at, scales: Scales { across, down, size } };
        let before = self.canvas.window(area(frame.rect));
        // The mesh is in pixels, words and the rest in points.
        let pixels = self.canvas.per_point();
        let scales = Scales { across: across * pixels, down: down * pixels, size: size * pixels };
        let mut mesh = Mesh::default();
        walk(
            &mut mesh,
            (frame.size, shapes),
            scales,
            &|color| ink(color, own.0),
            &mut |mesh, between| {
                self.canvas.mesh(mesh, at);
                mesh.clear();
                match between {
                    Between::Word(word) => self.word(&word, place, pixels),
                    Between::Other(shape, cut) => {
                        let to_points = |at: [f32; 2]| at.map(|at| at / pixels);
                        let cut = Cut { min: to_points(cut.min), max: to_points(cut.max) };
                        self.other((shape, cut), place, own.0);
                    }
                }
            },
        );
        self.canvas.mesh(&mesh, at);
        self.canvas.window_ends(before);
    }

    /// What no triangles draw: a text, an icon, a picture, an outline that bends inwards. `cut` is
    /// told in the picture's points from the drawing's corner.
    pub(crate) fn other(&mut self, (shape, cut): (&Shape, Cut), place: Place, own: Ink) {
        let is_cut = cut != Cut::NONE;
        let before = is_cut.then(|| {
            let size = [cut.max[0] - cut.min[0], cut.max[1] - cut.min[1]];
            let at = [place.at[0] + cut.min[0], place.at[1] + cut.min[1]];
            self.canvas.window(Rect::new(at, size.map(|side| side.max(0.0))))
        });
        let scale = place.scales.size;
        let ink = |color| ink(color, own);
        match shape {
            Shape::Polygon { points, fill } => {
                self.canvas.fill(place.path(points).as_ref(), ink(*fill));
            }
            Shape::Text { at, text, size, color, align } => {
                self.label((text, size * scale), place.point(*at), *align, ink(*color));
            }
            Shape::Icon { at, size, icon, color } => {
                self.canvas.icon(
                    &icon.0,
                    Rect::new(place.point(*at), [size * scale; 2]),
                    ink(*color),
                );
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
        let set = Set { size, line: size * LINE, ..Set::PLAIN };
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
        let set = Set { size, line: size * LINE, weight, ..Set::PLAIN };
        let lines = self.words.lines(word.text, set, f32::INFINITY, true);
        let most = word.max_width / pixels;
        let part = (most / Words::size(&lines, set)[0].max(f32::EPSILON)).clamp(0.0, 1.0);
        let set = Set { size: size * part, line: set.line * part, ..set };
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
