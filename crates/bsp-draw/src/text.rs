//! Words as outlines: Inter in the app's weights, shaped as a browser shapes it.
//!
//! - **Shaping** is `harfrust`'s with the face's own kerning, reading and outlines `skrifa`'s: the
//!   two crates egui draws the app's words with.
//! - **Letters Inter lacks** (a Korean player's name, a sign in a title) come from Windows' own
//!   faces ([`SYSTEM_FACES`]), each read the first time a letter asks for it and only for this one
//!   picture. A letter no face has is left out.
//! - **Another face first** ([`Words::begin_with`]): a layer over a clip may ask for one of
//!   Windows' own, as the player draws it; without the file the words stay in Inter.
//! - **Lines.** A text breaks at its spaces and line breaks; a word wider than the room breaks
//!   anywhere. A text of one line is cut with an ellipsis.

use std::collections::HashMap;
use std::rc::Rc;

use backspin_contract::drawing::Face as FaceName;
use harfrust::font::Blob;
use harfrust::{Buffer, Feature, ShapeOptions, ShaperFont};
use resvg::tiny_skia::{Path, PathBuilder};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};

pub(crate) const INTER: &[u8] = include_bytes!("../../ui-theme/assets/fonts/Inter-Variable.ttf");

/// Windows' faces for what Inter lacks, in the order they are asked: other alphabets, Chinese,
/// Korean, Japanese, signs.
const SYSTEM_FACES: [&str; 5] =
    ["segoeui.ttf", "msyh.ttc", "malgun.ttf", "YuGothR.ttc", "seguisym.ttf"];

/// Where a line's letters stand between its top and its bottom: the share of the free height
/// above the capitals, so a line's words sit in its middle.
const CAPITALS: f32 = 0.727;

/// The most texts kept shaped: a layer's words are few, its counting ones many.
const SHAPED: usize = 512;

/// Figures of one width, as the app shows all of them: a score's columns stand below each other.
const FIGURES: harfrust::Tag = harfrust::Tag::new(b"tnum");

/// How far letters lean over that are slanted, in shares of their height: as egui slants them.
const LEANS: f32 = 0.25;

/// How a text is set: its size and its line's height in points, and its weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Set {
    pub size: f32,
    pub line: f32,
    pub weight: u16,
    /// Between two letters, in shares of the size.
    pub spacing: f32,
    pub is_slanted: bool,
}

impl Set {
    /// Plain letters, of no size yet.
    pub(crate) const PLAIN: Self =
        Self { size: 0.0, line: 0.0, weight: 400, spacing: 0.0, is_slanted: false };
}

/// One letter of a shaped text, in shares of the size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glyph {
    face: usize,
    id: u32,
    /// Where it stands beside its pen.
    offset: [f32; 2],
    pub(crate) advance: f32,
    /// The byte of the text it stands for.
    pub(crate) byte: usize,
}

struct Face {
    bytes: Blob,
    /// The same bytes as `harfrust` reads them; it keeps what it found in them from text to text.
    shaper: Option<harfrust::Font>,
}

impl Face {
    fn new(bytes: impl Into<Blob>) -> Self {
        let bytes = bytes.into();
        Self { shaper: harfrust::Font::new(bytes.clone(), 0), bytes }
    }

    fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.bytes, 0).ok()
    }

    fn has(&self, letter: char) -> bool {
        self.font().is_some_and(|font| font.charmap().map(letter).is_some())
    }
}

/// A line of a broken text: its letters and how wide they are, in shares of the size.
#[derive(Clone, Debug)]
pub(crate) struct Line {
    glyphs: Vec<Glyph>,
    width: f32,
}

/// The faces of one picture and the texts already shaped with them (module doc).
pub(crate) struct Words {
    faces: Vec<Face>,
    /// The next of [`SYSTEM_FACES`] to read.
    next_system: usize,
    /// The faces asked for by name; `None` for a file this PC has not.
    named: HashMap<&'static str, Option<usize>>,
    /// The face every letter is looked for first, and how high its capitals are.
    first: (usize, f32),
    shaped: HashMap<(String, u16, usize), Rc<Vec<Glyph>>>,
}

/// A letter that belongs to the one before it and is drawn with its face.
fn clings(letter: char) -> bool {
    letter.is_whitespace()
        || letter.is_control()
        || matches!(letter, '\u{300}'..='\u{36f}' | '\u{200b}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}')
}

/// The file of a face that is Windows' own, as the app takes it: `None` for Inter. Bahnschrift is
/// one variable file; Segoe UI has no weight of 500, so its regular file stands for it.
pub(crate) const fn file_of(face: FaceName, is_bold: bool) -> Option<&'static str> {
    match face {
        FaceName::App => None,
        FaceName::Narrow => Some("bahnschrift.ttf"),
        FaceName::Plain if is_bold => Some("segoeuib.ttf"),
        FaceName::Plain => Some("segoeui.ttf"),
    }
}

/// What is in the file `file` of Windows' font folder.
pub(crate) fn system_bytes(file: &str) -> Option<Vec<u8>> {
    let folder = std::env::var_os("WINDIR").map(std::path::PathBuf::from)?;
    std::fs::read(folder.join("Fonts").join(file)).ok()
}

fn system_face(file: &str) -> Option<Face> {
    Some(Face::new(system_bytes(file)?))
}

impl Words {
    pub(crate) fn new() -> Self {
        let inter = Face::new(INTER);
        Self {
            faces: vec![inter],
            next_system: 0,
            named: HashMap::new(),
            first: (0, CAPITALS),
            shaped: HashMap::new(),
        }
    }

    /// From here on words are set in the file `file` of Windows' font folder; in Inter without one.
    pub(crate) fn begin_with(&mut self, file: Option<&'static str>) {
        let known = file.map(|file| (file, self.named.get(file).copied()));
        let index = match known {
            None => None,
            Some((_, Some(index))) => index,
            Some((file, None)) => {
                let read = system_face(file).filter(|face| face.font().is_some());
                let index = read.map(|face| {
                    self.faces.push(face);
                    self.faces.len() - 1
                });
                self.named.insert(file, index);
                index
            }
        };
        let capitals = index.and_then(|index| {
            let font = self.faces.get(index)?.font()?;
            font.metrics(Size::new(1.0), LocationRef::default()).cap_height
        });
        self.first = (index.unwrap_or(0), capitals.unwrap_or(CAPITALS));
    }

    /// The face that has `letter`, reading Windows' faces until one does.
    fn face_of(&mut self, letter: char) -> Option<usize> {
        if self.faces.get(self.first.0).is_some_and(|face| face.has(letter)) {
            return Some(self.first.0);
        }
        if let Some(known) = self.faces.iter().position(|face| face.has(letter)) {
            return Some(known);
        }
        while let Some(file) = SYSTEM_FACES.get(self.next_system) {
            self.next_system += 1;
            let Some(face) = system_face(file) else { continue };
            let is_it = face.has(letter);
            self.faces.push(face);
            if is_it {
                return Some(self.faces.len() - 1);
            }
        }
        None
    }

    /// `text` as letters in one line, with the room `set` leaves between them.
    pub(crate) fn spaced(&mut self, text: &str, set: Set) -> Rc<Vec<Glyph>> {
        let shaped = self.shape(text, set.weight);
        if set.spacing == 0.0 {
            return shaped;
        }
        let further = |own: &Glyph| Glyph { advance: own.advance + set.spacing, ..*own };
        Rc::new(shaped.iter().map(further).collect())
    }

    /// `text` as letters in one line, whatever breaks it holds.
    fn shape(&mut self, text: &str, weight: u16) -> Rc<Vec<Glyph>> {
        let key = (text.to_owned(), weight, self.first.0);
        if let Some(shaped) = self.shaped.get(&key) {
            return Rc::clone(shaped);
        }
        // Stretches of one face each.
        let mut runs: Vec<(Option<usize>, usize, usize)> = Vec::new();
        for (at, letter) in text.char_indices() {
            let end = at + letter.len_utf8();
            let last = runs.last().map(|run| run.0);
            let face = match last {
                Some(face) if clings(letter) => face,
                _ => self.face_of(letter),
            };
            match runs.last_mut() {
                Some(run) if run.0 == face => run.2 = end,
                _ => runs.push((face, at, end)),
            }
        }
        let mut glyphs = Vec::with_capacity(text.len());
        for (face, from, to) in runs {
            let Some(index) = face else { continue };
            let (Some(face), Some(run)) = (self.faces.get(index), text.get(from..to)) else {
                continue;
            };
            shape_run(face, (index, weight), (run, from), &mut glyphs);
        }
        let glyphs = Rc::new(glyphs);
        if self.shaped.len() >= SHAPED {
            self.shaped.clear();
        }
        self.shaped.insert(key, Rc::clone(&glyphs));
        glyphs
    }

    /// `text` in lines of at most `room` points, in one line when `is_one`.
    pub(crate) fn lines(&mut self, text: &str, set: Set, room: f32, is_one: bool) -> Vec<Line> {
        let room = room / set.size.max(1.0);
        let mut lines = Vec::new();
        for paragraph in text.lines() {
            let glyphs = self.spaced(paragraph, set);
            if is_one {
                let whole = Line::of(glyphs.to_vec());
                let line = if whole.width <= room { whole } else { self.cut(&glyphs, set, room) };
                return vec![line];
            }
            broken(paragraph, &glyphs, room, &mut lines);
        }
        lines
    }

    /// The first `most` of `lines`, the last of them with an ellipsis where there were more.
    pub(crate) fn at_most(&mut self, lines: &mut Vec<Line>, most: usize, set: Set, room: f32) {
        if lines.len() > most.max(1) {
            lines.truncate(most.max(1));
            if let Some(last) = lines.last_mut() {
                *last = self.cut(&last.glyphs, set, room / set.size.max(1.0));
            }
        }
    }

    /// As many of `glyphs` as fit into `room` before an ellipsis.
    fn cut(&mut self, glyphs: &[Glyph], set: Set, room: f32) -> Line {
        let dots = self.spaced("…", set);
        let left = room - dots.iter().map(|glyph| glyph.advance).sum::<f32>();
        let mut width = 0.0;
        let fits = glyphs.iter().take_while(|glyph| {
            width += glyph.advance;
            width <= left
        });
        Line::of(fits.copied().chain(dots.iter().copied()).collect())
    }

    /// The size of `lines` in points.
    #[expect(clippy::cast_precision_loss, reason = "the lines of a picture")]
    pub(crate) fn size(lines: &[Line], set: Set) -> [f32; 2] {
        let width = lines.iter().map(|line| line.width).fold(0.0, f32::max) * set.size;
        [width, lines.len() as f32 * set.line]
    }

    /// How far below the top of a line its letters stand: with the capitals in its middle.
    pub(crate) fn baseline(&self, set: Set) -> f32 {
        f32::midpoint(set.line, set.size * self.first.1)
    }

    /// The outline of `lines` with their top left corner at `at`, each moved right by `beside`
    /// of the room of `width` it leaves (0 for the left edge, a half for the middle).
    #[expect(clippy::cast_precision_loss, reason = "the lines of a picture")]
    pub(crate) fn outline(
        &self,
        lines: &[Line],
        set: Set,
        (at, width, beside): ([f32; 2], f32, f32),
    ) -> Option<Path> {
        let mut path = PathBuilder::new();
        for (number, line) in lines.iter().enumerate() {
            let left = at[0] + (width - line.width * set.size) * beside;
            let top = at[1] + number as f32 * set.line;
            let base = top + self.baseline(set);
            self.write(&line.glyphs, set, [left, base], &mut path);
        }
        path.finish()
    }

    /// Adds letters to `path`, the first one with its foot at a place.
    pub(crate) fn write<'g>(
        &self,
        glyphs: impl IntoIterator<Item = &'g Glyph>,
        set: Set,
        [mut pen, base]: [f32; 2],
        path: &mut PathBuilder,
    ) {
        for glyph in glyphs {
            let origin = [pen + glyph.offset[0] * set.size, base - glyph.offset[1] * set.size];
            self.letter(glyph, set, origin, path);
            pen += glyph.advance * set.size;
        }
    }

    fn letter(&self, glyph: &Glyph, set: Set, origin: [f32; 2], path: &mut PathBuilder) {
        let Some(font) = self.faces.get(glyph.face).and_then(Face::font) else { return };
        let location = font.axes().location([("wght", f32::from(set.weight))]);
        let Some(shape) = font.outline_glyphs().get(GlyphId::new(glyph.id)) else { return };
        let leans = if set.is_slanted { LEANS } else { 0.0 };
        let settings = DrawSettings::unhinted(Size::new(set.size), &location);
        if let Err(error) = shape.draw(settings, &mut Pen { path, origin, leans }) {
            tracing::debug!("draw: a letter has no outline: {error}");
        }
    }
}

/// Appends the letters of `run`, which starts at byte `from` of its text.
#[expect(clippy::cast_precision_loss, reason = "font units, a few thousand")]
fn shape_run(
    face: &Face,
    (index, weight): (usize, u16),
    (run, from): (&str, usize),
    glyphs: &mut Vec<Glyph>,
) {
    let Some(font) = &face.shaper else { return };
    let font = font.instance_builder().variations([("wght", f32::from(weight))]).build();
    let em = f32::from(font.units_per_em().max(1));
    let mut line = Buffer::new();
    line.push_str(run);
    line.guess_segment_properties();
    // The figures alone: the same feature sets signs beside them, a hyphen too, as wide as one.
    let digits = run.char_indices().filter(|(_, letter)| letter.is_ascii_digit());
    let figures: Vec<Feature> = digits.map(|(at, _)| Feature::new(FIGURES, 1, at..=at)).collect();
    let options = ShapeOptions::new().features(&figures);
    if let Err(error) = harfrust::shape(&ShaperFont::new(&font), &mut line, options) {
        tracing::debug!("draw: a text has no letters: {error}");
        return;
    }
    for (info, place) in line.glyph_infos().iter().zip(line.glyph_positions()) {
        glyphs.push(Glyph {
            face: index,
            id: info.glyph_id,
            offset: [place.x_offset as f32 / em, place.y_offset as f32 / em],
            advance: place.x_advance as f32 / em,
            byte: from + info.cluster as usize,
        });
    }
}

/// Breaks the letters of `text` into lines of at most `room` (module doc, Lines).
fn broken(text: &str, glyphs: &[Glyph], room: f32, lines: &mut Vec<Line>) {
    let is_space = |glyph: &Glyph| {
        let rest = text.get(glyph.byte..).unwrap_or("");
        rest.starts_with(|letter: char| letter.is_whitespace())
    };
    let (mut start, mut width) = (0, 0.0);
    // The letter after the last space of this line, where the next line may start.
    let mut after_space = None;
    for (at, glyph) in glyphs.iter().enumerate() {
        if is_space(glyph) {
            width += glyph.advance;
            after_space = Some(at + 1);
            continue;
        }
        if width + glyph.advance > room && at > start {
            let next = after_space.filter(|next| *next > start).unwrap_or(at);
            let taken = glyphs.get(start..next).unwrap_or_default();
            let kept = taken.iter().rposition(|glyph| !is_space(glyph)).map_or(0, |last| last + 1);
            lines.push(Line::of(taken.get(..kept).unwrap_or_default().to_vec()));
            (start, after_space) = (next, None);
            width = glyphs.get(start..at).unwrap_or_default().iter().map(|g| g.advance).sum();
        }
        width += glyph.advance;
    }
    lines.push(Line::of(glyphs.get(start..).unwrap_or_default().to_vec()));
}

impl Line {
    fn of(glyphs: Vec<Glyph>) -> Self {
        Self { width: glyphs.iter().map(|glyph| glyph.advance).sum(), glyphs }
    }
}

/// Puts a letter's outline, whose y runs up, into a picture's path, whose y runs down.
struct Pen<'a> {
    path: &'a mut PathBuilder,
    origin: [f32; 2],
    leans: f32,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.origin[0] + x + y * self.leans, self.origin[1] - y)
    }
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.line_to(x, y);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let ((cx, cy), (x, y)) = (self.at(cx, cy), self.at(x, y));
        self.path.quad_to(cx, cy, x, y);
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let ((ax, ay), (bx, by), (x, y)) = (self.at(ax, ay), self.at(bx, by), self.at(x, y));
        self.path.cubic_to(ax, ay, bx, by, x, y);
    }

    fn close(&mut self) {
        self.path.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SET: Set = Set { size: 20.0, line: 26.0, ..Set::PLAIN };

    #[test]
    fn a_text_breaks_at_its_spaces_and_one_line_is_cut_with_an_ellipsis() {
        let mut words = Words::new();
        let whole = words.lines("Triple kill with the last bullet", SET, 1_000.0, false);
        let [width, height] = Words::size(&whole, SET);
        assert!(
            (width - 290.0).abs() < 40.0 && (height - 26.0).abs() < 0.01,
            "{width} by {height}"
        );
        let lines = words.lines("Triple kill with the last bullet", SET, width / 2.0, false);
        assert!((2..=3).contains(&lines.len()), "{}", lines.len());
        assert!(Words::size(&lines, SET)[0] <= width / 2.0);
        // No letter is lost, only the spaces the lines end with.
        let letters: usize = lines.iter().map(|line| line.glyphs.len()).sum();
        assert_eq!(letters, whole[0].glyphs.len() - (lines.len() - 1));
        let long = words.lines("Donaudampfschifffahrt", SET, 60.0, false);
        assert!(long.len() > 2 && Words::size(&long, SET)[0] <= 60.0, "a word breaks anywhere");
        let one = words.lines("Triple kill with the last bullet", SET, 100.0, true);
        assert_eq!(one.len(), 1);
        assert!(Words::size(&one, SET)[0] <= 100.0);
        assert_eq!(words.lines("One\nTwo\n\nThree", SET, 500.0, false).len(), 4);
    }

    #[test]
    fn a_letter_inter_lacks_comes_from_another_face_and_none_stops_the_picture() {
        let mut words = Words::new();
        let lines = words.lines("Faker 이상혁 \u{e123}", SET, 500.0, false);
        let faces: Vec<usize> = lines[0].glyphs.iter().map(|glyph| glyph.face).collect();
        assert_eq!(faces[..6], [0; 6]);
        // On a Windows without any of the faces the letters are left out.
        assert!(faces.len() == 7 || faces[6..].iter().any(|face| *face > 0), "{faces:?}");
        assert!(words.outline(&lines, SET, ([0.0, 0.0], 500.0, 0.0)).is_some());
    }
}
