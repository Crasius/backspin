//! Draws what egui made of a frame ([`Painter::paint`]): its meshes, in order, each cut at its clip
//! rectangle, with the pictures egui asked the painter to hold.
//!
//! - **Colors** are multiplied and blended in gamma space with premultiplied alpha, as egui expects
//!   them and its other painters do it. The target therefore has no sRGB format.
//! - **The hole.** A page that shows a video paints [`hole`] where the picture belongs. The painter
//!   takes away what the interface drew there before, so the picture below the interface shows, and
//!   what the page paints afterwards (a popup, the transport) stands above it.
//! - **A picture nobody made** (a fault of its owner's, or one that got lost with the device) skips
//!   its mesh and says so once; it never draws with the picture bound before.
//! - Every frame starts from nothing, whatever its target held.

use std::collections::HashSet;
use std::sync::Arc;

use egui::epaint::{ClippedPrimitive, Mesh, Primitive, Vertex};
use egui::{Color32, PaintCallback, Rect, Shape, TextureId, TexturesDelta, pos2};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::ID3D11RenderTargetView;

use crate::error::DrawError;
use crate::platform::Card;
use crate::platform::meshes::{Meshes, Places};
use crate::platform::pictures::Pictures;
use crate::platform::pipeline::{self, Blend, Pipeline};
use crate::shaders;

/// What a frame is drawn onto: its size in pixels and how many of them make one of egui's points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Canvas {
    pub(crate) size: [u32; 2],
    pub(crate) pixels_per_point: f32,
}

impl Canvas {
    #[expect(clippy::cast_precision_loss, reason = "a canvas has at most 16384 pixels a side")]
    fn pixels(&self) -> [f32; 2] {
        self.size.map(|side| side as f32)
    }

    fn points(&self) -> [f32; 2] {
        self.pixels().map(|side| side / self.pixels_per_point)
    }

    /// `rect` in whole pixels of the canvas, rounded as egui's own painters round it; none when
    /// nothing of it lies on the canvas.
    fn area(&self, rect: Rect) -> Option<RECT> {
        let [width, height] = self.pixels();
        #[expect(clippy::cast_possible_truncation, reason = "a whole number up to 16384")]
        let at = |points: f32, most: f32| {
            (points * self.pixels_per_point).round().clamp(0.0, most) as i32
        };
        let area = RECT {
            left: at(rect.min.x, width),
            top: at(rect.min.y, height),
            right: at(rect.max.x, width),
            bottom: at(rect.max.y, height),
        };
        (area.left < area.right && area.top < area.bottom).then_some(area)
    }
}

/// The place of a picture that lies below the interface, for `Painter::add` (module doc).
pub fn hole(rect: Rect) -> Shape {
    Shape::Callback(PaintCallback { rect, callback: Arc::new(Hole) })
}

struct Hole;

pub(crate) struct Painter {
    card: Card,
    pipeline: Pipeline,
    meshes: Meshes,
    pictures: Pictures,
    /// The pictures a mesh asked for in vain, each said once.
    missed: HashSet<TextureId>,
    /// One of them came to it since [`Painter::missed_one`] was asked last.
    has_missed: bool,
}

impl Painter {
    pub(crate) fn new(card: Card) -> Result<Self, DrawError> {
        Self::with(card, shaders::WINDOW)
    }

    /// A painter whose pictures are the same on every card, for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn exact(card: Card) -> Result<Self, DrawError> {
        Self::with(card, shaders::EXACT)
    }

    fn with(card: Card, pixel: &[u8]) -> Result<Self, DrawError> {
        let pipeline = Pipeline::new(&card, pixel)?;
        let (meshes, pictures) = (Meshes::default(), Pictures::default());
        Ok(Self { card, pipeline, meshes, pictures, missed: HashSet::new(), has_missed: false })
    }

    /// Takes the pictures egui made or changed for the next frame.
    pub(crate) fn take(&mut self, delta: &TexturesDelta) -> Result<(), DrawError> {
        self.missed.retain(|id| !delta.set.contains_key(id));
        self.pictures.take(&self.card, delta)
    }

    /// Lets go of the pictures egui freed, after the frame that may still show them.
    pub(crate) fn free(&mut self, delta: &TexturesDelta) {
        self.pictures.free(delta);
    }

    /// Whether a picture was asked for in vain since the last call; the same one counts once.
    pub(crate) fn missed_one(&mut self) -> bool {
        std::mem::take(&mut self.has_missed)
    }

    /// Draws `jobs` onto `target`, which is `canvas` large.
    pub(crate) fn paint(
        &mut self,
        target: &ID3D11RenderTargetView,
        canvas: Canvas,
        jobs: &[ClippedPrimitive],
    ) -> Result<(), DrawError> {
        let card = &self.card;
        let whole = nothing_over(canvas.points());
        let parts = || jobs.iter().filter_map(|job| part(job, canvas, &whole));
        self.meshes.fill(card, parts().map(|part| part.mesh))?;
        pipeline::empty(card, target);
        let Some((vertices, indices)) = self.meshes.buffers() else { return Ok(()) };
        self.pipeline.bind(card, &[Some(target.clone())], canvas.pixels(), canvas.points());
        pipeline::bind_meshes(card, vertices, indices);
        let (mut places, mut bound) = (Places::default(), Bound::default());
        for part in parts() {
            let place = places.next(part.mesh)?;
            if part.blend == Blend::Over && bound.picture.set(part.mesh.texture_id) {
                let Some(picture) = self.pictures.get(part.mesh.texture_id) else {
                    bound.picture = Last::default();
                    if self.missed.insert(part.mesh.texture_id) {
                        self.has_missed = true;
                        tracing::warn!(id = ?part.mesh.texture_id, "a mesh without its picture");
                    }
                    continue;
                };
                pipeline::bind_picture(card, picture);
            }
            if bound.area.set(part.area) {
                pipeline::clip(card, part.area);
            }
            if bound.blend.set(part.blend) {
                self.pipeline.blend(card, part.blend);
            }
            pipeline::draw(card, place);
        }
        Ok(())
    }
}

/// One draw: what egui draws in one go, or the hole.
struct Part<'a> {
    area: RECT,
    blend: Blend,
    mesh: &'a Mesh,
}

/// What is drawn of `job`; none when nothing of it shows. `whole` covers the canvas with nothing.
fn part<'a>(job: &'a ClippedPrimitive, canvas: Canvas, whole: &'a Mesh) -> Option<Part<'a>> {
    match &job.primitive {
        Primitive::Mesh(mesh) if mesh.indices.is_empty() => None,
        Primitive::Mesh(mesh) => {
            Some(Part { area: canvas.area(job.clip_rect)?, blend: Blend::Over, mesh })
        }
        Primitive::Callback(call) if call.callback.is::<Hole>() => {
            let area = canvas.area(call.rect.intersect(job.clip_rect))?;
            Some(Part { area, blend: Blend::Clear, mesh: whole })
        }
        Primitive::Callback(_) => {
            tracing::warn!("a paint callback this painter does not know");
            None
        }
    }
}

/// Two triangles over a canvas of `points`, without color or alpha.
fn nothing_over([width, height]: [f32; 2]) -> Mesh {
    let corner = |x, y| Vertex::untextured(pos2(x, y), Color32::TRANSPARENT);
    Mesh {
        indices: vec![0, 1, 2, 2, 1, 3],
        vertices: vec![
            corner(0.0, 0.0),
            corner(width, 0.0),
            corner(0.0, height),
            corner(width, height),
        ],
        texture_id: TextureId::default(),
    }
}

/// What is bound already, so each draw binds only what changes.
#[derive(Default)]
struct Bound {
    area: Last<RECT>,
    picture: Last<TextureId>,
    blend: Last<Blend>,
}

struct Last<T>(Option<T>);

impl<T> Default for Last<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Copy + PartialEq> Last<T> {
    /// Whether `next` is another than the last one.
    fn set(&mut self, next: T) -> bool {
        self.0.replace(next) != Some(next)
    }
}

#[cfg(test)]
mod tests {
    use egui::epaint::ImageDelta;
    use egui::{ColorImage, TextureOptions};

    use super::*;
    use crate::platform::offscreen::Offscreen;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const NOTHING: [u8; 4] = [0; 4];
    const CANVAS: Canvas = Canvas { size: [64, 64], pixels_per_point: 1.0 };

    fn square(from: f32, to: f32) -> Rect {
        Rect::from_min_max(pos2(from, from), pos2(to, to))
    }

    /// A mesh over `rect` in the color of the picture `id`.
    fn shown(rect: Rect, id: TextureId) -> ClippedPrimitive {
        let mut mesh = Mesh::with_texture(id);
        mesh.add_rect_with_uv(rect, square(0.0, 1.0), Color32::WHITE);
        ClippedPrimitive { clip_rect: square(0.0, 64.0), primitive: Primitive::Mesh(mesh) }
    }

    fn plain(color: [u8; 4], side: usize) -> ImageDelta {
        let [r, g, b, a] = color;
        let color = Color32::from_rgba_premultiplied(r, g, b, a);
        ImageDelta::full(ColorImage::filled([side, side], color), TextureOptions::LINEAR)
    }

    /// What `set` and `free` ask for, given to `card` as a window does around a frame of `jobs`.
    fn frame(
        card: &mut Offscreen,
        (set, free): (Vec<(TextureId, ImageDelta)>, &[TextureId]),
        jobs: &[ClippedPrimitive],
    ) -> impl Fn(usize, usize) -> [u8; 4] + use<> {
        let mut delta = TexturesDelta::default();
        for (id, change) in set {
            delta.push(id, change);
        }
        for id in free {
            delta.free(*id);
        }
        let pixels = card.frame(&mut delta, CANVAS, jobs).expect("a picture");
        move |x, y| pixels[(y * 64 + x) * 4..][..4].try_into().expect("four bytes")
    }

    fn id(number: u64) -> TextureId {
        TextureId::Managed(number)
    }

    #[test]
    fn what_is_painted_after_the_hole_stands_above_the_picture_below() {
        let mut card = Offscreen::new().expect("Windows' software renderer");
        let clip_rect = square(0.0, 40.0);
        let Shape::Callback(call) = hole(square(16.0, 48.0)) else { unreachable!("a callback") };
        let hole = ClippedPrimitive { clip_rect, primitive: Primitive::Callback(call) };
        let jobs = [shown(square(0.0, 64.0), id(1)), hole, shown(square(28.0, 36.0), id(2))];
        let set = vec![(id(1), plain(RED, 2)), (id(2), plain(BLUE, 2))];
        let at = frame(&mut card, (set, &[]), &jobs);
        assert_eq!(at(4, 4), RED, "the interface");
        assert_eq!(at(20, 20), NOTHING, "the hole");
        assert_eq!(at(32, 32), BLUE, "what lies over the picture");
        assert_eq!(at(44, 44), RED, "the hole ends at its clip rectangle");
    }

    #[test]
    fn a_frame_starts_from_nothing_also_when_it_draws_no_mesh() {
        let mut card = Offscreen::new().expect("Windows' software renderer");
        let set = vec![(id(1), plain(RED, 2))];
        assert_eq!(frame(&mut card, (set, &[]), &[shown(square(0.0, 64.0), id(1))])(32, 32), RED);
        assert_eq!(frame(&mut card, (vec![], &[]), &[])(32, 32), NOTHING);
        let Shape::Callback(call) = hole(square(0.0, 64.0)) else { unreachable!("a callback") };
        let primitive = Primitive::Callback(call);
        let only_hole = [ClippedPrimitive { clip_rect: square(0.0, 64.0), primitive }];
        assert_eq!(frame(&mut card, (vec![], &[]), &only_hole)(32, 32), NOTHING);
    }

    /// Regression: the mesh of a picture that was not there was drawn with the one bound before.
    #[test]
    fn a_mesh_without_its_picture_is_left_out() {
        let mut card = Offscreen::new().expect("Windows' software renderer");
        let row = |at: f32, id| shown(square(at, at + 16.0), id);
        let jobs = [row(0.0, id(1)), row(16.0, id(2)), row(32.0, id(1)), row(48.0, id(3))];
        let set = vec![(id(1), plain(RED, 2)), (id(3), plain(BLUE, 2))];
        let at = frame(&mut card, (set, &[id(3)]), &jobs);
        assert_eq!([at(8, 8), at(24, 24), at(40, 40)], [RED, NOTHING, RED]);
        assert_eq!(at(56, 56), BLUE, "a picture lives through the frame that frees it");
        assert_eq!(frame(&mut card, (vec![], &[]), &jobs)(56, 56), NOTHING, "and no longer");
    }

    #[test]
    fn a_change_of_a_picture_replaces_only_its_part() {
        let mut card = Offscreen::new().expect("Windows' software renderer");
        let patch = |at, side| {
            let image = ColorImage::filled([side, side], Color32::BLUE);
            (id(1), ImageDelta::partial(at, image, TextureOptions::LINEAR))
        };
        let set = vec![(id(1), plain(RED, 64)), patch([16, 20], 8), patch([60, 60], 8)];
        let at = frame(&mut card, (set, &[]), &[shown(square(0.0, 64.0), id(1))]);
        assert_eq!([at(16, 20), at(23, 27)], [BLUE, BLUE]);
        assert_eq!([at(15, 20), at(16, 19), at(24, 27), at(23, 28)], [RED; 4]);
        assert_eq!(at(62, 62), RED, "a change that does not fit is left out");
    }

    #[test]
    fn a_clip_rectangle_rounds_to_pixels_and_never_leaves_the_canvas() {
        let canvas = Canvas { size: [150, 100], pixels_per_point: 1.5 };
        let area = |min: [f32; 2], max: [f32; 2]| {
            let area = canvas.area(Rect::from_min_max(min.into(), max.into()));
            area.map(|area| [area.left, area.top, area.right, area.bottom])
        };
        let cases = [
            ([1.0, 1.0], [2.0, 3.0], Some([2, 2, 3, 5])),
            ([-5.0, 10.0], [1000.0, 20.0], Some([0, 15, 150, 30])),
            ([10.0, 10.0], [10.2, 20.0], None),
            ([20.0, 10.0], [10.0, 20.0], None),
            ([-9.0, -9.0], [-1.0, 20.0], None),
            ([200.0, 0.0], [300.0, 20.0], None),
        ];
        for (min, max, expected) in cases {
            assert_eq!(area(min, max), expected, "{min:?} to {max:?}");
        }
    }
}
