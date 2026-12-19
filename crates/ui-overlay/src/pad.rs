//! The mouse pad on the picture: the trail of the frame on screen (`bsp_input::trail`,
//! `bsp_input::mesh`); how the user moves and sizes it is every part's ([`part`]).
//!
//! - **What is drawn.** The pad at the time the caller hands in: the editor's is the shown frame's,
//!   so a seek, a scrub and a frame step show the trail of the frame the user sees. It stands at
//!   its place on the picture and is clipped to it. Under reduced motion a click's ring is one
//!   still ring instead of a growing one.
//! - **Cost.** The trail and its mesh are built into buffers the pad
//!   keeps, and only when what they are made from changes (`Key`): the time, the look, the
//!   pad's place and size, the loaded span. The mesh is tessellated in physical pixels, so its
//!   one-pixel feather is one pixel of the screen, and handed to the painter as it is.

use std::sync::Arc;

use bsp_input::look::{self, Look as MouseLook};
use bsp_input::mesh::{self, PadSize};
use bsp_input::trail::{self, Trail};
use egui::Response;
use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, Mesh, Pos2, Rect, Shape, Ui, vec2};
use ui_theme::theme::motion;

use crate::part::{self, Spec};
use crate::rules::{self, Extent};
use crate::{Ctx, Part, Source, Target};

/// The pad's id: one keyboard stop, and the walkthroughs find it.
pub const PAD: &str = "overlay mouse pad";
/// A click's ring under reduced motion: where it stands in its 300 ms.
const STILL_RING: f32 = 0.5;
/// The picture height a look's pixel sizes are stated for.
const LOOK_HEIGHT: f32 = 1080.0;

/// What the mesh on screen was built from (module doc, Cost).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    at_ms: u32,
    look: MouseLook,
    /// The pad's top left corner and side in points, the pixels per point and the look's scale.
    place: [u32; 5],
    /// The span the trail was read from; `None` while none covers the time.
    span: Option<u64>,
    is_still: bool,
}

/// The pad as drawn: its buffers, and where it stood on the last frame.
#[derive(Default)]
pub struct Drawn {
    trail: Trail,
    mesh: mesh::Mesh,
    shape: Arc<Mesh>,
    key: Option<Key>,
    pub rect: Option<Rect>,
    pub triangles: usize,
    pub builds: u64,
    /// The mesh on screen holds the trail: a span covered its time.
    pub is_traced: bool,
}

/// What a pad is painted from: the track, the look and the track time.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub source: Source<'a>,
    pub look: MouseLook,
    pub at_ms: u32,
}

impl Drawn {
    /// Paints the pad of `scene` as the square `pad`, clipped to `clip`. `scale` is what a
    /// look's pixel sizes scale by: the picture's height in points over 1080.
    pub fn paint(&mut self, ui: &Ui, scene: Scene<'_>, (pad, clip): (Rect, Rect), scale: f32) {
        let Scene { source, look, at_ms } = scene;
        let per_point = ui.ctx().pixels_per_point().max(f32::EPSILON);
        let key = Key {
            at_ms,
            look,
            place: [pad.left(), pad.top(), pad.width(), per_point, scale].map(f32::to_bits),
            span: source.span_at(at_ms).map(|_| source.spans),
            is_still: !motion::is_on(ui.ctx()),
        };
        let size = PadSize { px: pad.width() * per_point, scale: scale * per_point };
        self.build(key, source, size, (pad.min, per_point));
        self.rect = Some(pad);
        ui.painter_at(clip).add(Shape::mesh(Arc::clone(&self.shape)));
    }

    /// Builds the pad's mesh for `key` unless it is the one on screen: `pad` in pixels, drawn
    /// from `origin` at `per_point` pixels a point.
    fn build(
        &mut self,
        key: Key,
        source: Source<'_>,
        pad: PadSize,
        (origin, per_point): (Pos2, f32),
    ) {
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.builds += 1;
        self.is_traced = key.span.is_some();
        let counts = look::counts_per_pad(&key.look, source.overview.auto_counts);
        if let Some(span) = source.span_at(key.at_ms) {
            trail::build(&mut self.trail, span, &key.look, counts, key.at_ms);
        } else {
            self.trail.points.clear();
            self.trail.rings.clear();
            (self.trail.head, self.trail.held) = ([0.5, 0.5], false);
        }
        if key.is_still {
            for ring in &mut self.trail.rings {
                ring.age = STILL_RING;
            }
        }
        mesh::tessellate(&mut self.mesh, &self.trail, &key.look, pad);
        let shape = Arc::make_mut(&mut self.shape);
        shape.clear();
        shape.vertices.extend(self.mesh.vertices.iter().map(|vertex| {
            let [red, green, blue, alpha] = vertex.colour;
            Vertex {
                pos: origin + vec2(vertex.pos[0], vertex.pos[1]) / per_point,
                uv: WHITE_UV,
                color: Color32::from_rgba_unmultiplied(red, green, blue, alpha),
            }
        }));
        shape.indices.extend_from_slice(&self.mesh.indices);
        self.triangles = self.mesh.indices.len() / 3;
    }
}

/// The pad as the user handles it ([`part`]).
const SPEC: Spec = Spec {
    part: Part::Mouse,
    id: PAD,
    handle: "overlay mouse pad handle",
    name: "Mouse overlay. The arrows move it, Shift and the arrows size it.",
    handle_name: "Size the mouse overlay",
    extent: Extent::PAD,
};

/// The pad on `picture`, handled by the user when `is_live` (module doc; [`part`]); its response
/// then. Nothing without a track or with no mouse in it.
pub fn show<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    picture: Rect,
    is_live: bool,
) -> Option<Response> {
    ctx.edit.pad.rect = None;
    let source = ctx.source.filter(|source| source.overview.has_mouse)?;
    let mouse = ctx.target.overlay().mouse;
    let mut place = mouse.place;
    let mut response = None;
    if is_live {
        let (moved, pressed) = part::interact(ui, ctx, &SPEC, place, picture);
        (place, response) = (moved, Some(pressed));
    }
    let pad = rules::pad_rect(place, picture);
    let scene = Scene { source, look: mouse.style.look(), at_ms: ctx.at_ms };
    ctx.edit.pad.paint(ui, scene, (pad, picture), picture.height() / LOOK_HEIGHT);
    response
}

#[cfg(test)]
mod tests {
    use bsp_input::look::MousePreset;
    use bsp_model::time::{Clock, QpcClock, TimeSpan};
    use egui::Vec2;

    use super::*;
    use crate::Loaded;

    /// The pad of `preset` on a picture `height` high, at the default size.
    fn scene(source: Source<'_>, preset: MousePreset, at_ms: u32, height: f32) -> (Key, PadSize) {
        let side = height * 0.2204;
        let key = Key {
            at_ms,
            look: preset.look(),
            place: [100.0, 100.0, side, 1.0, height / LOOK_HEIGHT].map(f32::to_bits),
            span: source.span_at(at_ms).map(|_| source.spans),
            is_still: false,
        };
        (key, PadSize { px: side, scale: height / LOOK_HEIGHT })
    }

    #[test]
    fn the_mesh_is_built_once_per_frame_on_screen_and_again_when_the_frame_changes() {
        let loaded = Loaded::of_bytes(&bsp_input::synthetic::file(13, 7), 8_000).unwrap();
        let source = loaded.source();
        let mut drawn = Drawn::default();
        let (key, size) = scene(source, MousePreset::Plate, 9_000, 1080.0);
        for _ in 0..3 {
            drawn.build(key, source, size, (Pos2::new(100.0, 100.0), 1.0));
        }
        assert_eq!(drawn.builds, 1, "a paused frame is built once");
        assert!(drawn.is_traced && drawn.triangles > 100, "the trail: {}", drawn.triangles);
        let inside = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::splat(size.px)).expand(2.0);
        assert!(drawn.shape.vertices.iter().all(|vertex| inside.contains(vertex.pos)));
        let (next, size) = scene(source, MousePreset::Plate, 9_007, 1080.0);
        drawn.build(next, source, size, (Pos2::new(100.0, 100.0), 1.0));
        assert_eq!(drawn.builds, 2, "the next frame");
        // No allocation once the buffers have their room: the same frame again, in new buffers'
        // place, keeps their capacity.
        let room = (drawn.shape.vertices.capacity(), drawn.shape.indices.capacity());
        drawn.build(key, source, size, (Pos2::new(100.0, 100.0), 1.0));
        assert_eq!((drawn.shape.vertices.capacity(), drawn.shape.indices.capacity()), room);
    }

    /// The mesh's time per frame (the acceptance bound): the trail, its tessellation and the copy
    /// into the painter's mesh, at 144 fps steps through a synthetic 1 kHz track.
    #[test]
    #[ignore = "bench: release mode on request, `cargo test --release -p ui-overlay --lib -- \
                --ignored mesh_time --nocapture`"]
    fn mesh_time_per_frame() {
        let loaded = Loaded::of_bytes(&bsp_input::synthetic::file(65, 7), 60_000).unwrap();
        let source = loaded.source();
        let origin = (Pos2::new(100.0, 100.0), 1.0);
        for (height, name) in [(1080.0, "1080p"), (2160.0, "2160p")] {
            for preset in MousePreset::ALL {
                let mut drawn = Drawn::default();
                let (mut slowest, mut triangles) = (TimeSpan::ZERO, 0);
                let frames = 4_000_u32;
                let started = QpcClock.now();
                for frame in 0..frames {
                    let (key, size) = scene(source, preset, 6_000 + frame * 7, height);
                    let before = QpcClock.now();
                    drawn.build(key, source, size, origin);
                    slowest = slowest.max(QpcClock.now().since(before));
                    triangles = triangles.max(drawn.triangles);
                }
                let mean = QpcClock.now().since(started).as_secs_f64() * 1e6 / f64::from(frames);
                eprintln!(
                    "{name} {}: mean {mean:.1} us, slowest {:.1} us, at most {triangles} triangles",
                    preset.label(),
                    slowest.as_secs_f64() * 1e6,
                );
            }
        }
    }
}
