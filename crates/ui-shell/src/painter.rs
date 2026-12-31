//! Draws what egui made of a frame ([`Painter::paint`]): its meshes, in order, each cut at its clip
//! rectangle, with the pictures egui asked the painter to hold.
//!
//! - **Colors** are multiplied and blended in gamma space with premultiplied alpha, as egui expects
//!   them and its other painters do it. The target therefore has no sRGB format.
//! - **A film below** the interface ([`crate::film`]) leaves a hole: the painter takes away what the
//!   interface drew there before, so the film shows, and what the page paints afterwards (a popup, the
//!   transport) stands above it. A film without a picture leaves the page as it is.
//! - **A film within** is a picture like egui's own, under a number of its film's.
//! - **A part that moves by itself** ([`crate::live`]) is drawn at its place as it is now.
//! - **A picture nobody made** (a fault of its owner's, or one that got lost with the device) skips
//!   its mesh and says so once; it never draws with the picture bound before.
//! - Every frame starts from nothing, whatever its target held, unless only an area of it is drawn anew.
//! - **Nothing stays bound** after one. Others draw with the device too: a player's thread into the very
//!   picture of a film that was read last, and a chain that goes needs its buffers back.

use std::collections::HashSet;

use egui::epaint::{ClippedPrimitive, Mesh, Primitive, Vertex};
use egui::{Color32, TextureId, TextureOptions, TexturesDelta, pos2};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{ID3D11RenderTargetView, ID3D11SamplerState};

use crate::canvas::{Canvas, shared};
use crate::error::DrawError;
use crate::films::{Call, Films};
use crate::platform::Card;
use crate::platform::meshes::{Meshes, Places};
use crate::platform::pictures::{Pictures, sampler};
use crate::platform::pipeline::{self, Blend, Pipeline, Slot};
use crate::shaders;

pub(crate) struct Painter {
    card: Card,
    pipeline: Pipeline,
    meshes: Meshes,
    /// Those of an area, so the buffers of a whole frame keep their size.
    few: Meshes,
    pictures: Pictures,
    /// How a film within the interface is read.
    smooth: Slot<ID3D11SamplerState>,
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
        let smooth = [Some(sampler(&card, TextureOptions::LINEAR)?)];
        Ok(Self {
            card,
            pipeline,
            meshes: Meshes::default(),
            few: Meshes::default(),
            pictures: Pictures::default(),
            smooth,
            missed: HashSet::new(),
            has_missed: false,
        })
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

    /// Draws `jobs` with their `films` onto `target`, which is `canvas` large; with an `area` only there,
    /// and the rest stays as the target holds it.
    pub(crate) fn paint(
        &mut self,
        target: &ID3D11RenderTargetView,
        canvas: Canvas,
        frame: (&[ClippedPrimitive], &Films),
        area: Option<RECT>,
    ) -> Result<(), DrawError> {
        let painted = self.draw(target, canvas, frame, area);
        pipeline::let_go(&self.card);
        painted
    }

    fn draw(
        &mut self,
        target: &ID3D11RenderTargetView,
        canvas: Canvas,
        (jobs, films): (&[ClippedPrimitive], &Films),
        area: Option<RECT>,
    ) -> Result<(), DrawError> {
        let card = &self.card;
        let whole = &nothing_over(canvas.points());
        let parts = || {
            let mut calls = films.calls.iter();
            let cleared = move |area| Part { area, blend: Blend::Clear, mesh: whole };
            let every = jobs.iter().flat_map(move |job| {
                let (own, live) = match &job.primitive {
                    Primitive::Mesh(_) => (part(job, canvas), &[][..]),
                    Primitive::Clear(rect) => {
                        (canvas.area(rect.intersect(job.clip_rect)).map(cleared), &[][..])
                    }
                    Primitive::Callback(_) => match calls.next() {
                        Some(Call::Hole(area)) => (Some(cleared(*area)), &[][..]),
                        Some(Call::Live(jobs)) => (None, &jobs[..]),
                        Some(Call::Nothing) | None => (None, &[][..]),
                    },
                };
                own.into_iter().chain(live.iter().filter_map(move |job| part(job, canvas)))
            });
            every.filter_map(move |part| match area {
                Some(area) => shared(part.area, area).map(|area| Part { area, ..part }),
                None => Some(part),
            })
        };
        let meshes = if area.is_some() { &mut self.few } else { &mut self.meshes };
        meshes.fill(card, parts().map(|part| part.mesh))?;
        pipeline::empty(card, target, area)?;
        let Some((vertices, indices)) = meshes.buffers() else { return Ok(()) };
        self.pipeline.bind(card, &[Some(target.clone())], canvas.pixels(), canvas.points());
        pipeline::bind_meshes(card, vertices, indices);
        let (mut places, mut bound) = (Places::default(), Bound::default());
        for part in parts() {
            let place = places.next(part.mesh)?;
            let id = part.mesh.texture_id;
            if part.blend == Blend::Over && bound.picture.set(id) {
                let own = self.pictures.get(id).map(|picture| (&picture.view, &picture.sampler));
                let film = || films.view(id).map(|view| (view, &self.smooth));
                let Some((view, sampler)) = own.or_else(film) else {
                    bound.picture = Last::default();
                    // A film without a picture shows nothing, which is no fault.
                    if matches!(id, TextureId::Managed(_)) && self.missed.insert(id) {
                        self.has_missed = true;
                        tracing::warn!(?id, "a mesh without its picture");
                    }
                    continue;
                };
                pipeline::bind_picture(card, view, sampler);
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
#[derive(Clone, Copy)]
struct Part<'a> {
    area: RECT,
    blend: Blend,
    mesh: &'a Mesh,
}

/// The mesh of `job`; none when nothing of it shows.
fn part(job: &ClippedPrimitive, canvas: Canvas) -> Option<Part<'_>> {
    let Primitive::Mesh(mesh) = &job.primitive else { return None };
    let area = canvas.area(job.clip_rect)?;
    (!mesh.indices.is_empty()).then_some(Part { area, blend: Blend::Over, mesh })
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
    use egui::{ColorImage, Rect};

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
    fn a_frame_starts_from_nothing_also_when_it_draws_no_mesh() {
        let mut card = Offscreen::new().expect("Windows' software renderer");
        let set = vec![(id(1), plain(RED, 2))];
        assert_eq!(frame(&mut card, (set, &[]), &[shown(square(0.0, 64.0), id(1))])(32, 32), RED);
        assert_eq!(frame(&mut card, (vec![], &[]), &[])(32, 32), NOTHING);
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
    fn a_rect_egui_clears_is_empty_and_keeps_to_its_clip() {
        let mut card = Offscreen::new().expect("Windows' software renderer");
        let clear = ClippedPrimitive {
            clip_rect: square(0.0, 32.0),
            primitive: Primitive::Clear(square(16.0, 48.0)),
        };
        let jobs = [shown(square(0.0, 64.0), id(1)), clear];
        let at = frame(&mut card, (vec![(id(1), plain(RED, 4))], &[]), &jobs);
        assert_eq!([at(8, 8), at(24, 24), at(40, 40)], [RED, NOTHING, RED]);
    }

    /// The picture of a hover preview stayed bound to be read while the player's thread drew the next one
    /// into it.
    #[test]
    fn nothing_stays_bound_after_a_frame() {
        let mut card = Offscreen::new().expect("Windows' software renderer");
        let set = vec![(id(1), plain(RED, 2))];
        let at = frame(&mut card, (set, &[]), &[shown(square(0.0, 64.0), id(1))]);
        assert_eq!(at(9, 9), RED);
        assert_eq!(card.has_bound(), (false, false));
    }

    /// The noise is the window's own, so its shader is asked, not the tests'.
    #[test]
    fn the_noise_lifts_no_colour_above_its_alpha_and_leaves_one_that_was_there() {
        let mut card = Offscreen::of_window().expect("Windows' software renderer");
        // Every value between nothing and white, as at the edge of a glyph.
        let edge = ColorImage::new([2, 1], vec![Color32::TRANSPARENT, Color32::WHITE]);
        let set = vec![(id(1), ImageDelta::full(edge, TextureOptions::LINEAR))];
        let at = frame(&mut card, (set, &[]), &[shown(square(0.0, 64.0), id(1))]);
        for (x, y) in (0..64).flat_map(|x| (0..64).map(move |y| (x, y))) {
            let [r, g, b, a] = at(x, y);
            assert!(r.max(g).max(b) <= a, "at {x}, {y}: {:?}", at(x, y));
        }
        let light = vec![(id(1), plain([90, 90, 90, 0], 2))];
        let at = frame(&mut card, (light, &[]), &[shown(square(0.0, 64.0), id(1))]);
        assert_eq!(at(9, 9), [90, 90, 90, 0]);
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
}
