//! The overlay's parts on an exported frame: the mouse pad and the keyboard as the editor shows
//! them, in the frame's own pixels.
//!
//! - **The same picture as the editor.** A part's place is fractions of the picture
//!   (`bsp_model::clip::overlay::Place`): its centre, and its unit over the picture's height (the
//!   pad's side, one key unit of the keyboard). The editor draws the part there on the fitted
//!   picture (`ui_editor`'s overlay rules, `part_rect`); here the picture is the frame, so one
//!   pixel of the mesh is one pixel of the video. The models are the editor's: the trail and
//!   the caps' states at the frame's time (`bsp_input::trail`, `bsp_input::keys`), their triangles
//!   (`bsp_input::mesh`), rasterised (`bsp_input::raster`) instead of handed to egui, the labels
//!   in the look's face. The pad is drawn first, the keyboard over it.
//! - **What shows.** The pad while the overlay and the pad are on and the track holds mouse
//!   samples; the keyboard while it is on and the track holds keys, or mouse samples and a cap
//!   of the mouse. While the typing guard holds the track has no key down, so the caps are
//!   idle, as in the editor. The Blurred backdrop is its plate alone, as the editor draws it.
//! - **Canvas.** Each part has one canvas: its rectangle and a margin for what the mesh draws
//!   past it (the anti-aliasing fringe, the backdrop's padding, a glow), cut to the frame, at an
//!   even pixel and of an even size, so its two by two blocks are the frame's chroma blocks
//!   (`super::blend`). The mesh stands in it at the fraction of a pixel its place asks for.
//! - **Cost.** The trail, the states and the meshes are built for every frame into buffers the
//!   parts keep; a canvas is rasterised again only when its mesh differs from the one it shows
//!   (a mouse at rest, no key changing), and blended into every frame.
//! - **Label faces.** Inter is the one the app ships (`crates/ui-theme/assets/fonts`), compiled
//!   into this crate from that one file; Bahnschrift and Segoe UI are read from the folder
//!   Windows keeps its fonts in, and a PC without the file gets Inter, as in the editor.

use std::path::PathBuf;

use bsp_input::file::Overview;
use bsp_input::keys::{self, CapState, Layout};
use bsp_input::look::{self, KeysLook, Look as MouseLook};
use bsp_input::mesh::{self, CapsMesh, Mesh, PadSize};
use bsp_input::raster::{Canvas, GlyphCache};
use bsp_input::track::Track;
use bsp_input::trail::{self, Trail};
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::{CapKey, PLACE_UNIT, Place};

use super::ExportError;
use super::blend::Nv12;

/// The face the app ships, for the caps' labels (module doc).
const INTER: &[u8] = include_bytes!("../../../ui-theme/assets/fonts/Inter-Variable.ttf");
/// The picture height a look's pixel sizes are stated for.
const LOOK_HEIGHT: f32 = 1080.0;
/// What the pad's mesh draws past its square, in pixels of a 1080p picture: the fringe of its
/// plate and frame. Ours, held by the same test as [`KEYS_MARGIN`].
const PAD_MARGIN: f32 = 8.0;
/// What the keyboard's mesh draws past its grid, in key units: the backdrop's padding (at most
/// 24 px of a 44 px cap) and a glow. Ours; the test `every_look_stays_inside_its_canvas` holds
/// every preset to it.
const KEYS_MARGIN: f32 = 1.0;

/// Where a part and its canvas stand on the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    /// The part's top left corner in pixels of the frame.
    pub min: [f32; 2],
    /// The part's width and height in pixels.
    pub size: [f32; 2],
    /// The canvas's top left pixel on the frame, even, and its even width and height.
    pub origin: [u32; 2],
    pub canvas: [u32; 2],
}

impl Placed {
    /// A part `across` by `down` units at `place` on a `frame`, with `margin` pixels of canvas
    /// around it (module doc, Canvas); `None` when none of it lies on the frame.
    fn new(place: Place, (across, down): (f32, f32), frame: [u32; 2], margin: f32) -> Option<Self> {
        #[expect(clippy::cast_precision_loss, reason = "a frame's sides, at most a few thousand")]
        let [width, height] = frame.map(|side| side as f32);
        let share = |units: u16| f32::from(units) / f32::from(PLACE_UNIT);
        let unit = share(place.height) * height;
        let size = [across * unit, down * unit];
        let centre = [share(place.x) * width, share(place.y) * height];
        let min = [centre[0] - size[0] / 2.0, centre[1] - size[1] / 2.0];
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to the frame before the cast"
        )]
        let even = |at: f32, side: f32, up: bool| {
            let at = at.clamp(0.0, side);
            let pixel = if up { (at / 2.0).ceil() } else { (at / 2.0).floor() } * 2.0;
            pixel.min(side) as u32
        };
        let sides = [width, height];
        let low: [u32; 2] =
            std::array::from_fn(|axis| even(min[axis] - margin, sides[axis], false));
        let high: [u32; 2] =
            std::array::from_fn(|axis| even(min[axis] + size[axis] + margin, sides[axis], true));
        let canvas = [high[0].saturating_sub(low[0]), high[1].saturating_sub(low[1])];
        (canvas[0] > 0 && canvas[1] > 0).then_some(Self { min, size, origin: low, canvas })
    }

    /// Where the part's mesh stands in its canvas.
    fn offset(&self) -> [f32; 2] {
        #[expect(clippy::cast_precision_loss, reason = "a pixel of the frame")]
        let origin = self.origin.map(|at| at as f32);
        [self.min[0] - origin[0], self.min[1] - origin[1]]
    }
}

/// The mouse pad (module doc).
struct Pad {
    look: MouseLook,
    counts: f64,
    size: PadSize,
    placed: Placed,
    trail: Trail,
    mesh: Mesh,
    /// The mesh the canvas shows.
    shown: Option<Mesh>,
    canvas: Canvas,
}

/// The keyboard (module doc).
struct Keys {
    look: KeysLook,
    layout: Layout,
    /// The caps' keys in the layout's order.
    order: Vec<CapKey>,
    key_px: f32,
    placed: Placed,
    states: Vec<CapState>,
    caps: CapsMesh,
    /// The caps the canvas shows.
    shown: Option<CapsMesh>,
    canvas: Canvas,
    glyphs: GlyphCache,
}

/// The parts an export burns in (module doc).
pub(crate) struct Painter {
    pad: Option<Pad>,
    keys: Option<Keys>,
    rasters: u64,
}

/// The bytes of the face `look` names (module doc, Label faces).
fn face(look: &KeysLook) -> Vec<u8> {
    let system = look::font_file(look.font, look.bold).and_then(|file| {
        let folder = PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
        std::fs::read(folder.join(file)).ok()
    });
    system.unwrap_or_else(|| INTER.to_vec())
}

impl Painter {
    /// The parts of `overlay` a clip with the track of `overview` shows on a frame of `frame`
    /// pixels.
    pub(crate) fn new(
        overlay: &InputOverlay,
        overview: &Overview,
        frame: [u32; 2],
    ) -> Result<Self, ExportError> {
        #[expect(clippy::cast_precision_loss, reason = "a frame's height, at most a few thousand")]
        let height = frame[1] as f32;
        let share = |units: u16| f32::from(units) / f32::from(PLACE_UNIT);
        let pad = (overlay.on && overlay.mouse.on && overview.has_mouse)
            .then(|| {
                let margin = PAD_MARGIN * height / LOOK_HEIGHT;
                Placed::new(overlay.mouse.place, (1.0, 1.0), frame, margin)
            })
            .flatten()
            .map(|placed| {
                let look = overlay.mouse.style.look();
                Pad {
                    counts: look::counts_per_pad(&look, overview.auto_counts),
                    look,
                    size: PadSize { px: placed.size[0], scale: height / LOOK_HEIGHT },
                    placed,
                    trail: Trail::default(),
                    mesh: Mesh::default(),
                    shown: None,
                    canvas: Canvas::new(placed.canvas[0], placed.canvas[1]),
                }
            });
        let layout = keys::arrange(&overlay.keys.shown(), &overlay.keys.places, &overview.names);
        let has_mouse_cap = layout.caps.iter().any(|cap| matches!(cap.key, CapKey::Mouse(_)));
        let has_data = overview.has_keys || (overview.has_mouse && has_mouse_cap);
        let keys = if overlay.on && overlay.keys.on && has_data {
            let key_px = share(overlay.keys.place.height) * height;
            let extent =
                (f32::from(layout.width.max(1)) / 4.0, f32::from(layout.height.max(1)) / 4.0);
            let placed = Placed::new(overlay.keys.place, extent, frame, KEYS_MARGIN * key_px);
            match placed {
                Some(placed) => {
                    let look = overlay.keys.style.look();
                    let glyphs = GlyphCache::new(face(&look))
                        .or_else(|_| GlyphCache::new(INTER.to_vec()))
                        .map_err(|_| ExportError::Picture("the label font"))?;
                    Some(Keys {
                        look,
                        order: layout.caps.iter().map(|cap| cap.key).collect(),
                        layout,
                        key_px,
                        placed,
                        states: Vec::new(),
                        caps: CapsMesh::default(),
                        shown: None,
                        canvas: Canvas::new(placed.canvas[0], placed.canvas[1]),
                        glyphs,
                    })
                }
                None => None,
            }
        } else {
            None
        };
        Ok(Self { pad, keys, rasters: 0 })
    }

    /// Whether any part shows; an export without one would only re-encode the clip.
    pub(crate) const fn is_empty(&self) -> bool {
        self.pad.is_none() && self.keys.is_none()
    }

    /// Burns the parts at track time `at_ms` of `track` into `picture`.
    pub(crate) fn paint(&mut self, track: &Track, at_ms: u32, picture: &mut Nv12) {
        if let Some(pad) = &mut self.pad {
            trail::build(&mut pad.trail, track, &pad.look, pad.counts, at_ms);
            mesh::tessellate(&mut pad.mesh, &pad.trail, &pad.look, pad.size);
            if pad.shown.as_ref() != Some(&pad.mesh) {
                pad.canvas.clear();
                pad.canvas.draw(&pad.mesh, pad.placed.offset());
                pad.shown.get_or_insert_with(Mesh::default).clone_from(&pad.mesh);
                self.rasters += 1;
            }
            picture.blend(&pad.canvas, pad.placed.origin);
        }
        if let Some(keys) = &mut self.keys {
            keys::state(&mut keys.states, track, &keys.order, look::RAMP_MS, at_ms);
            mesh::caps(&mut keys.caps, &keys.layout, &keys.states, &keys.look, keys.key_px);
            if keys.shown.as_ref() != Some(&keys.caps) {
                let offset = keys.placed.offset();
                keys.canvas.clear();
                keys.canvas.draw(&keys.caps.mesh, offset);
                keys.glyphs.labels(
                    &mut keys.canvas,
                    &keys.caps,
                    &keys.layout,
                    keys.look.bold,
                    offset,
                );
                keys.shown.get_or_insert_with(CapsMesh::default).clone_from(&keys.caps);
                self.rasters += 1;
            }
            picture.blend(&keys.canvas, keys.placed.origin);
        }
    }

    /// How many canvases were rasterised so far (module doc, Cost).
    pub(crate) const fn rasters(&self) -> u64 {
        self.rasters
    }

    /// The pad's and the keyboard's canvas on the frame (left, top, right, bottom in pixels);
    /// for the tests.
    #[cfg(test)]
    pub(crate) fn areas(&self) -> (Option<[usize; 4]>, Option<[usize; 4]>) {
        let area = |placed: &Placed| {
            let [left, top] = placed.origin;
            [left, top, left + placed.canvas[0], top + placed.canvas[1]].map(|at| at as usize)
        };
        (
            self.pad.as_ref().map(|pad| area(&pad.placed)),
            self.keys.as_ref().map(|keys| area(&keys.placed)),
        )
    }

    /// The box of the cap of `key` on the frame, its top left and bottom right corner, as the
    /// last painted frame drew it; for the tests.
    #[cfg(test)]
    pub(crate) fn cap_box(&self, key: CapKey) -> Option<[[f32; 2]; 2]> {
        let keys = self.keys.as_ref()?;
        let index = keys.order.iter().position(|known| *known == key)?;
        let [min, max] = *keys.caps.boxes.get(index)?;
        let at = |[x, y]: [f32; 2]| [x + keys.placed.min[0], y + keys.placed.min[1]];
        Some([at(min), at(max)])
    }

    /// How far the meshes of the last painted frame reach past their canvases, in pixels; for
    /// the tests.
    #[cfg(test)]
    pub(crate) fn overdraw(&self) -> f32 {
        let past = |mesh: &Mesh, placed: &Placed| {
            let offset = placed.offset();
            #[expect(clippy::cast_precision_loss, reason = "a canvas's sides")]
            let far = placed.canvas.map(|side| side as f32);
            mesh.indices
                .iter()
                .filter_map(|index| mesh.vertices.get(*index as usize))
                .filter(|vertex| vertex.colour[3] > 0)
                .flat_map(|vertex| {
                    let at = [vertex.pos[0] + offset[0], vertex.pos[1] + offset[1]];
                    [-at[0], -at[1], at[0] - far[0], at[1] - far[1]]
                })
                .fold(0.0, f32::max)
        };
        let pad = self.pad.as_ref().map_or(0.0, |pad| past(&pad.mesh, &pad.placed));
        let keys = self.keys.as_ref().map_or(0.0, |keys| past(&keys.caps.mesh, &keys.placed));
        pad.max(keys)
    }
}

#[cfg(test)]
mod tests {
    use bsp_input::synthetic;
    use bsp_model::clip::overlay::{KeysPreset, KeysStyle, MousePreset, MouseStyle};

    use super::*;

    /// An overview of a track with mouse and keys.
    fn overview() -> Overview {
        Overview { auto_counts: 4_000, has_mouse: true, has_keys: true, ..Overview::default() }
    }

    fn overlay() -> InputOverlay {
        let mut overlay = InputOverlay { on: true, ..InputOverlay::default() };
        (overlay.mouse.on, overlay.keys.on) = (true, true);
        overlay
    }

    #[test]
    fn a_part_stands_where_the_editors_rule_puts_it_on_an_even_canvas() {
        // The editor's `part_rect` on a picture that is the frame: the centre at the place's
        // fractions, the unit the place's height of the frame's height.
        let place = Place { x: 2_500, y: 7_500, height: 2_000 };
        let placed = Placed::new(place, (1.0, 1.0), [1920, 1080], PAD_MARGIN).unwrap();
        assert_eq!(placed.size, [216.0, 216.0]);
        assert_eq!(placed.min, [480.0 - 108.0, 810.0 - 108.0]);
        assert_eq!(placed.origin, [364, 694], "eight pixels of margin, on an even pixel");
        assert_eq!(placed.canvas, [232, 232]);
        assert_eq!(placed.offset(), [8.0, 8.0]);
        // A keyboard of 12 by 8 quarter units: three key units across, two down.
        let keys = Placed::new(place, (3.0, 2.0), [1920, 1080], 0.0).unwrap();
        assert_eq!(keys.size, [648.0, 432.0]);
        // A part that hangs over the frame's corner keeps only what lies on it.
        let corner = Place { x: 0, y: 0, height: 2_000 };
        let cut = Placed::new(corner, (1.0, 1.0), [1920, 1080], PAD_MARGIN).unwrap();
        assert_eq!((cut.origin, cut.canvas), ([0, 0], [116, 116]));
        assert_eq!(cut.offset(), [-108.0, -108.0]);
        // An odd place lands between pixels; the canvas stays even and the mesh keeps the
        // fraction.
        let odd = Place { x: 3_333, y: 3_333, height: 1_111 };
        let placed = Placed::new(odd, (1.0, 1.0), [1280, 720], PAD_MARGIN).unwrap();
        assert!(placed.origin.iter().chain(&placed.canvas).all(|side| side % 2 == 0));
        let offset = placed.offset();
        assert!(offset.iter().all(|offset| (PAD_MARGIN..PAD_MARGIN + 2.0).contains(offset)));
    }

    #[test]
    fn only_the_parts_that_are_on_and_have_data_show() {
        let frame = [1280, 720];
        let both = Painter::new(&overlay(), &overview(), frame).unwrap();
        assert!(both.pad.is_some() && both.keys.is_some());
        let mut off = overlay();
        off.on = false;
        assert!(Painter::new(&off, &overview(), frame).unwrap().is_empty(), "the layer is off");
        let mut no_pad = overlay();
        no_pad.mouse.on = false;
        let painter = Painter::new(&no_pad, &overview(), frame).unwrap();
        assert!(painter.pad.is_none() && painter.keys.is_some());
        let no_mouse = Overview { has_mouse: false, ..overview() };
        assert!(Painter::new(&overlay(), &no_mouse, frame).unwrap().pad.is_none());
        let no_keys = Overview { has_keys: false, has_mouse: false, ..overview() };
        assert!(Painter::new(&overlay(), &no_keys, frame).unwrap().is_empty());
    }

    #[test]
    fn every_look_stays_inside_its_canvas() {
        let track = synthetic::track_with_depth(8, 7);
        for (mouse, keys) in MousePreset::ALL.into_iter().zip(KeysPreset::ALL) {
            let mut overlay = overlay();
            overlay.mouse.style = MouseStyle::Preset(mouse);
            overlay.keys.style = KeysStyle::Preset(keys);
            // In the middle of the frame, so the frame's edge cuts nothing.
            (overlay.mouse.place.x, overlay.mouse.place.y) = (2_500, 5_000);
            (overlay.keys.place.x, overlay.keys.place.y) = (7_000, 5_000);
            for frame in [[1280, 720], [2560, 1440]] {
                let mut painter = Painter::new(&overlay, &overview(), frame).unwrap();
                let mut picture = Nv12::new(frame[0] as usize, frame[1] as usize, false);
                for at_ms in [5_200, 5_650, 6_300] {
                    painter.paint(&track, at_ms, &mut picture);
                    let overdraw = painter.overdraw();
                    assert!(overdraw <= 0.0, "{mouse:?} {keys:?} {frame:?}: {overdraw} px past");
                }
            }
        }
    }

    #[test]
    fn a_canvas_kept_from_the_frame_before_paints_the_same_pixels() {
        let mut overlay = overlay();
        overlay.mouse.on = false;
        let track = synthetic::track(8, 7);
        let mut painter = Painter::new(&overlay, &overview(), [1280, 720]).unwrap();
        let mut picture = Nv12::new(1280, 720, false);
        painter.paint(&track, 6_000, &mut picture);
        let first = picture.luma().to_vec();
        assert!(first.iter().any(|luma| *luma != 16), "the caps are on the frame");
        // The same time again: the canvas is the one drawn, and the frame gets the same pixels.
        let mut again = Nv12::new(1280, 720, false);
        let rasters = painter.rasters();
        painter.paint(&track, 6_000, &mut again);
        assert_eq!(again.luma(), first);
        assert_eq!(painter.rasters(), rasters, "the canvas of the first frame was kept");
    }
}
