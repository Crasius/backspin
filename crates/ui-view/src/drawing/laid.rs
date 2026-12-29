//! A layer over the picture, laid out once and painted while it stands as it is.
//!
//! - **The triangles of an export.** Every shape comes from `bsp_draw::mesh::walk`, at the pixels
//!   of the screen, so what the user sees is what the file has, and a soft edge is one pixel wide.
//!   They are handed to the painter as they are.
//! - **Words** are egui text: in the app's letters, or in a face of this PC, the app's where that
//!   is missing. They are centred on their capitals and drawn smaller where the room is too narrow.
//! - **It is not cut at its own size**: a drawing says itself where it ends ([`Shape::Cut`]), and
//!   light may reach out of it. The caller's clip is the picture.
//! - **Cost.** Laying out is the dear part; whoever shows a layer keeps the [`Laid`] and lays out
//!   again when the drawing, its room, the pixels of a point or the theme change.
//!
//! [`Shape::Cut`]: backspin_contract::drawing::Shape::Cut

use std::sync::Arc;

use backspin_contract::drawing::{Color, Drawing, Shape};
use bsp_draw::mesh::{self, Between, Cut, Word};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::text::LayoutJob;
use egui::{Color32, FontId, Galley, Painter, Pos2, Rect, pos2, vec2};
use ui_theme::text::top_aligned;
use ui_theme::theme::fonts;

use bsp_view::Frame;

use super::{Hand, Ink, family};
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
fn straight(own: Color, ink: &Ink<'_>) -> [u8; 4] {
    match own {
        Color::Rgba(red, green, blue, alpha) => [red, green, blue, alpha],
        own => ink.of(own).to_srgba_unmultiplied(),
    }
}

/// The triangles of one shape egui has no own for, in a drawing that stands in `frame`. In one that is
/// spread over its room it keeps its proportions where its middle is.
pub(super) fn triangles(frame: &Frame, per_point: f32, shape: &Shape, ink: &Ink<'_>) -> Mesh {
    let mut mesh = mesh::Mesh::default();
    let shapes = (frame.size, std::slice::from_ref(shape));
    let colour = |own| straight(own, ink);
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
    /// Lays `drawing` out, as wide as `rect`.
    pub fn new(painter: &Painter, rect: Rect, drawing: &Drawing, ink: &Ink<'_>) -> Self {
        let mut own = Self::default();
        let per_point = painter.pixels_per_point().max(f32::EPSILON);
        let scale = rect.width() * per_point / drawing.size[0];
        if !(scale.is_finite() && scale > 0.0) {
            return own;
        }
        let way = Way { origin: rect.min, per_point };
        let colour = |own| straight(own, ink);
        let mut middles = Vec::new();
        let mut mesh = mesh::Mesh::default();
        let shapes = (drawing.size, drawing.shapes.as_slice());
        mesh::walk(&mut mesh, shapes, scale, &colour, &mut |mesh, next| {
            own.flush(mesh, way);
            match next {
                Between::Word(word) => own.word(painter, way, word, &mut middles),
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

    fn word(
        &mut self,
        painter: &Painter,
        way: Way,
        word: Word<'_>,
        middles: &mut Vec<(FontId, f32)>,
    ) {
        if word.text.is_empty() || word.text_px <= 0.0 {
            return;
        }
        let [red, green, blue, alpha] = word.colour;
        let ink = Color32::from_rgba_unmultiplied(red, green, blue, alpha);
        let set = |font: &FontId| {
            let format = top_aligned(font.clone(), ink);
            let mut job = LayoutJob::single_section(word.text.to_owned(), format);
            job.break_on_newline = false;
            painter.layout_job(job)
        };
        let family = family(painter.ctx(), word.face, word.is_bold);
        let mut font = FontId::new(word.text_px / way.per_point, family);
        let mut galley = set(&font);
        let room = word.max_width / way.per_point;
        if galley.size().x > room && room > 0.0 {
            font.size *= room / galley.size().x;
            galley = set(&font);
        }
        let known = middles.iter().find(|(own, _)| *own == font).map(|(_, middle)| *middle);
        let middle = known.unwrap_or_else(|| {
            let middle = fonts::optical_center(painter, &font);
            if middles.len() < MIDDLES {
                middles.push((font, middle));
            }
            middle
        });
        let centre = way.at(word.centre);
        let at = pos2(centre.x - galley.size().x / 2.0, centre.y - middle);
        self.parts.push(Part::Word { at, galley, ink, clip: way.clip(word.cut) });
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
