//! A layer over the picture, laid out once and painted while it stands as it is.
//!
//! - **The triangles of an export.** Every shape comes from `bsp_draw::mesh::walk`, at the pixels
//!   of the screen, so what the user sees is what the file has, and a soft edge is one pixel wide.
//!   They are handed to the painter as they are.
//! - **Words** are egui text: in the app's letters, or in a face of this PC, the app's where that
//!   is missing. They are centred on their capitals and drawn smaller where the room is too narrow.
//! - **It is not cut at its own size**: a drawing says itself where it ends ([`Shape::Cut`]), and
//!   light may reach out of it. The caller's clip is the picture.
//! - **Without the page** ([`Laid::of`]): while a clip plays, a drawing can be laid out where no pass of egui
//!   runs. Triangles need none. A letter's picture is made in a pass alone, so one lays the words of
//!   the drawings to come out before ([`Letters`]). What only a pass can paint, an icon, a picture or a
//!   text, has no way around it ([`needs_page`]).
//! - **Cost.** Laying out is the dear part; whoever shows a layer keeps the [`Laid`] and lays out
//!   again when the drawing, its room, the pixels of a point or the theme change.
//!
//! [`Shape::Cut`]: backspin_contract::drawing::Shape::Cut

use std::collections::HashMap;
use std::sync::Arc;

use backspin_contract::drawing::{Color, Drawing, Face, Shape};
use bsp_draw::mesh::{self, Between, Cut, Word};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::text::LayoutJob;
use egui::{Color32, FontId, Galley, Painter, Pos2, Rect, pos2, vec2};
use ui_theme::text::top_aligned;
use ui_theme::theme::{Palette, fonts};

use bsp_view::Frame;

use super::{Hand, Ink, family};
use crate::look;
use crate::stage::area;

/// The most sizes of words whose middles are remembered while a layer is laid out.
const MIDDLES: usize = 32;

/// A drawing on the screen (module doc).
#[derive(Clone, Default)]
pub struct Laid {
    parts: Vec<Part>,
    pub triangles: usize,
}

#[derive(Clone)]
enum Part {
    Triangles(Arc<Mesh>),
    Word {
        at: Pos2,
        galley: Arc<Galley>,
        ink: Color32,
        clip: Rect,
    },
    /// What the walk has no triangles for.
    Other(Box<Shape>, Rect),
}

/// From the pixels of a drawing to the points of the screen.
#[derive(Clone, Copy)]
struct Way {
    origin: Pos2,
    per_point: f32,
}

impl Way {
    fn at(self, [x, y]: [f32; 2]) -> Pos2 {
        self.origin + vec2(x, y) / self.per_point
    }

    fn clip(self, cut: Cut) -> Rect {
        Rect::from_min_max(self.at(cut.min), self.at(cut.max))
    }
}

/// `mesh`, whose pixels count from the point `origin`, as egui's, and empty after it.
pub(crate) fn mesh(own: &mut mesh::Mesh, origin: Pos2, per_point: f32) -> Mesh {
    taken(own, Way { origin, per_point })
}

/// `mesh` as egui's, and empty after it.
fn taken(mesh: &mut mesh::Mesh, way: Way) -> Mesh {
    let mut own = Mesh::default();
    own.vertices.extend(mesh.vertices.iter().map(|vertex| {
        let [red, green, blue, alpha] = vertex.colour;
        Vertex {
            pos: way.at(vertex.pos),
            uv: WHITE_UV,
            color: Color32::from_rgba_unmultiplied(red, green, blue, alpha),
        }
    }));
    own.indices.extend_from_slice(&mesh.indices);
    mesh.clear();
    own
}

/// The colour of a drawing as the mesh has it: straight, and one it says itself untouched.
fn straight(own: Color, (palette, words): (&Palette, Color32)) -> [u8; 4] {
    match own {
        Color::Rgba(red, green, blue, alpha) => [red, green, blue, alpha],
        own => look::drawn(own, palette, words).to_srgba_unmultiplied(),
    }
}

/// The letters of a word, without a colour, and how far below their top the middle of its capitals is.
#[derive(Clone)]
struct Set {
    galley: Arc<Galley>,
    middle: f32,
}

/// What the letters of a word depend on beside its text.
#[derive(Clone, Copy, PartialEq)]
struct Kind {
    text_px: f32,
    max_width: f32,
    face: Face,
    is_bold: bool,
}

impl Kind {
    fn of(word: &Word<'_>) -> Self {
        let Word { text_px, max_width, face, is_bold, .. } = *word;
        Self { text_px, max_width, face, is_bold }
    }
}

/// Lays words out in a pass of the page.
struct Setter<'a> {
    painter: &'a Painter,
    middles: Vec<(FontId, f32)>,
}

impl<'a> Setter<'a> {
    const fn new(painter: &'a Painter) -> Self {
        Self { painter, middles: Vec::new() }
    }

    fn set(&mut self, word: &Word<'_>) -> Set {
        let (painter, per_point) = (self.painter, self.painter.pixels_per_point());
        let set = |font: &FontId| {
            let format = top_aligned(font.clone(), Color32::PLACEHOLDER);
            let mut job = LayoutJob::single_section(word.text.to_owned(), format);
            job.break_on_newline = false;
            painter.layout_job(job)
        };
        let family = family(painter.ctx(), word.face, word.is_bold);
        let mut font = FontId::new(word.text_px / per_point, family);
        let mut galley = set(&font);
        let room = word.max_width / per_point;
        if galley.size().x > room && room > 0.0 {
            font.size *= room / galley.size().x;
            galley = set(&font);
        }
        let known = self.middles.iter().find(|(own, _)| *own == font).map(|(_, middle)| *middle);
        let middle = known.unwrap_or_else(|| {
            let middle = fonts::optical_center(painter, &font);
            if self.middles.len() < MIDDLES {
                self.middles.push((font, middle));
            }
            middle
        });
        Set { galley, middle }
    }
}

/// The letters of the words of drawings as a pass of the page laid them out (module doc, Without the page).
/// As good as that pass: egui may give the next one other letters.
#[derive(Clone, Default)]
pub struct Letters(HashMap<String, Vec<(Kind, Set)>>);

impl Letters {
    /// Adds those of `drawings` that stand `width` wide on the page of `painter`.
    pub fn add<'d>(
        &mut self,
        painter: &Painter,
        width: f32,
        drawings: impl IntoIterator<Item = &'d Drawing>,
    ) {
        let mut setter = Setter::new(painter);
        for drawing in drawings {
            let Some(scale) = scale(width, painter.pixels_per_point(), drawing) else { continue };
            let shapes = (drawing.size, drawing.shapes.as_slice());
            mesh::without_triangles(shapes, scale, &mut |next| {
                if let Between::Word(word) = next {
                    self.word(&mut setter, &word);
                }
            });
        }
    }

    fn word(&mut self, setter: &mut Setter<'_>, word: &Word<'_>) {
        if says_something(word) && self.of(word).is_none() {
            let own = (Kind::of(word), setter.set(word));
            self.0.entry(word.text.to_owned()).or_default().push(own);
        }
    }

    fn of(&self, word: &Word<'_>) -> Option<&Set> {
        let kind = Kind::of(word);
        self.0.get(word.text)?.iter().find(|(own, _)| *own == kind).map(|(_, set)| set)
    }
}

/// Whether only a pass of the page can paint `drawing` (module doc, Without the page).
pub fn needs_page(drawing: &Drawing) -> bool {
    let mut needs_page = false;
    let shapes = (drawing.size, drawing.shapes.as_slice());
    mesh::without_triangles(shapes, 1.0, &mut |next| {
        needs_page |= matches!(next, Between::Other(..));
    });
    needs_page
}

fn says_something(word: &Word<'_>) -> bool {
    !word.text.is_empty() && word.text_px > 0.0
}

/// How many pixels a unit of `drawing` is that stands `width` points wide; none for one without a size.
fn scale(width: f32, per_point: f32, drawing: &Drawing) -> Option<f32> {
    Some(width * per_point / drawing.size[0]).filter(|scale| scale.is_finite() && *scale > 0.0)
}

/// The triangles of one shape egui has no own for, in a drawing that stands in `frame`. In one that is
/// spread over its room it keeps its proportions where its middle is.
pub(super) fn triangles(frame: &Frame, per_point: f32, shape: &Shape, ink: &Ink<'_>) -> Mesh {
    let mut mesh = mesh::Mesh::default();
    let shapes = (frame.size, std::slice::from_ref(shape));
    let colour = |own| straight(own, (ink.palette, ink.words));
    mesh::walk(&mut mesh, shapes, frame.scale * per_point, &colour, &mut |_, _| {});
    let origin = pos2(frame.rect.min.x, frame.rect.min.y);
    let mut own = taken(&mut mesh, Way { origin, per_point });
    if frame.across.to_bits() != frame.scale.to_bits()
        || frame.down.to_bits() != frame.scale.to_bits()
    {
        let around = own.calc_bounds().center();
        let units = (around - origin) / frame.scale;
        own.translate(vec2(units.x * frame.across, units.y * frame.down) - (around - origin));
    }
    own
}

impl Laid {
    /// Lays `drawing` out in a pass of the page, as wide as `rect`.
    pub fn new(painter: &Painter, rect: Rect, drawing: &Drawing, ink: &Ink<'_>) -> Self {
        let mut setter = Setter::new(painter);
        let colour = |own| straight(own, (ink.palette, ink.words));
        let place = (rect, painter.pixels_per_point());
        Self::lay(place, drawing, &colour, &mut |word| Some(setter.set(word)))
    }

    /// The same without a pass, at so many pixels to a point: with `letters` of one, in the colours of
    /// `palette`. None for one that needs the page, or other letters.
    pub fn of(
        letters: &Letters,
        place: (Rect, f32),
        drawing: &Drawing,
        palette: &Palette,
    ) -> Option<Self> {
        let colour = |own| straight(own, (palette, palette.text_primary));
        let mut lacks_letters = false;
        let own = Self::lay(place, drawing, &colour, &mut |word| {
            let set = letters.of(word).cloned();
            lacks_letters |= set.is_none();
            set
        });
        (!lacks_letters && !needs_page(drawing)).then_some(own)
    }

    fn lay(
        (rect, per_point): (Rect, f32),
        drawing: &Drawing,
        colour: &dyn Fn(Color) -> [u8; 4],
        set: &mut dyn FnMut(&Word<'_>) -> Option<Set>,
    ) -> Self {
        let mut own = Self::default();
        let per_point = per_point.max(f32::EPSILON);
        let Some(scale) = scale(rect.width(), per_point, drawing) else { return own };
        let way = Way { origin: rect.min, per_point };
        let mut mesh = mesh::Mesh::default();
        let shapes = (drawing.size, drawing.shapes.as_slice());
        mesh::walk(&mut mesh, shapes, scale, colour, &mut |mesh, next| {
            own.flush(mesh, way);
            match next {
                Between::Word(word) => {
                    if let Some(set) = says_something(&word).then(|| set(&word)).flatten() {
                        own.word(way, &word, set);
                    }
                }
                Between::Other(shape, cut) => {
                    own.parts.push(Part::Other(Box::new(shape.clone()), way.clip(cut)));
                }
            }
        });
        own.flush(&mut mesh, way);
        own
    }

    fn flush(&mut self, mesh: &mut mesh::Mesh, way: Way) {
        if !mesh.indices.is_empty() {
            self.triangles += mesh.indices.len() / 3;
            self.parts.push(Part::Triangles(Arc::new(taken(mesh, way))));
        }
    }

    fn word(&mut self, way: Way, word: &Word<'_>, Set { galley, middle }: Set) {
        let [red, green, blue, alpha] = word.colour;
        let ink = Color32::from_rgba_unmultiplied(red, green, blue, alpha);
        let centre = way.at(word.centre);
        let at = pos2(centre.x - galley.size().x / 2.0, centre.y - middle);
        self.parts.push(Part::Word { at, galley, ink, clip: way.clip(word.cut) });
    }

    /// What was laid out without a pass ([`Self::of`]), to be painted by none, each with the rectangle it is
    /// cut at.
    pub fn shapes(&self) -> Vec<(Rect, egui::Shape)> {
        let shape = |part: &Part| match part {
            Part::Triangles(mesh) => Some((Rect::EVERYTHING, egui::Shape::mesh(Arc::clone(mesh)))),
            Part::Word { at, galley, ink, clip } => {
                Some((*clip, egui::Shape::galley(*at, Arc::clone(galley), *ink)))
            }
            Part::Other(..) => None,
        };
        self.parts.iter().filter_map(shape).collect()
    }

    /// Paints what was laid out; `drawing` and `rect` are the ones it was laid out from.
    pub fn paint(&self, painter: &Painter, (rect, drawing): (Rect, &Drawing), ink: &mut Ink<'_>) {
        for part in &self.parts {
            match part {
                Part::Triangles(mesh) => {
                    painter.add(egui::Shape::mesh(Arc::clone(mesh)));
                }
                Part::Word { at, galley, ink, clip } => {
                    let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
                    painter.galley(*at, Arc::clone(galley), *ink);
                }
                Part::Other(shape, clip) => {
                    let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
                    let scale = rect.width() / drawing.size[0];
                    let (rect, size) = (area(rect), drawing.size);
                    let frame = Frame { rect, size, across: scale, down: scale, scale };
                    Hand { painter, frame }.shape(shape, ink);
                }
            }
        }
    }

    /// The corners of its triangles.
    pub fn corners(&self) -> impl Iterator<Item = Pos2> {
        let meshes = self.parts.iter().filter_map(|part| match part {
            Part::Triangles(mesh) => Some(mesh),
            _ => None,
        });
        meshes.flat_map(|mesh| mesh.vertices.iter().map(|vertex| vertex.pos))
    }
}
