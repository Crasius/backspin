//! A layer of an add-on as pixels over a frame of an export: the drawing the editor showed, in the
//! frame's own pixels.
//!
//! - **The same picture as the editor.** Where a layer stands is the editor's rule ([`Stands`]);
//!   here the picture is the frame, so one pixel of the mesh is one pixel of the video. The
//!   triangles are the ones the app hands to egui ([`crate::mesh`]), rasterised
//!   ([`crate::raster`]), the words in the face the drawing names.
//! - **Canvas.** Each layer has one canvas: its rectangle and a margin for what the drawing has past
//!   it (a fringe, a plate's padding, a glow), cut to the frame, at an even pixel and of an even
//!   size, so its two by two blocks are the frame's colour blocks. The margin grows with the
//!   drawings and never shrinks. The mesh stands in it at the fraction of a pixel its place asks
//!   for.
//! - **Cost.** A canvas is rasterised again only when its drawing differs from the one it shows (a
//!   mouse at rest, no key changing).
//! - **Faces.** Inter is the one the app ships; Windows' own are read from the folder Windows keeps
//!   its fonts in, and a PC without the file gets Inter, as in the editor.
//! - A picture inside a layer has no place in an export yet: its letters stand there.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use backspin_contract::drawing::{Color, Drawing};
use backspin_contract::view::Picture;

use crate::canvas;
use crate::mesh::{Between, Mesh, Scales, Word, walk};
use crate::painter::Drawer;
use crate::raster::glyph::Label;
use crate::raster::{Canvas, GlyphCache};
use crate::reel::Stands;
use crate::{Image, Pictures, shapes, text};

/// A painted layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Painted<'a> {
    /// Its top left corner on the frame, an even pixel.
    pub origin: [u32; 2],
    /// Its even width and height.
    pub size: [u32; 2],
    /// Premultiplied red, green, blue and alpha, rows from the top.
    pub pixels: &'a [u8],
    /// The number of the painter's picture: the same for as long as the layer looks the same.
    pub number: u64,
}

struct NoPictures;

impl Pictures for NoPictures {
    fn picture(&self, _: &Picture) -> Option<Image> {
        None
    }
}

/// Where a layer and its canvas stand on the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    /// The layer's top left corner in pixels of the frame.
    min: [f32; 2],
    /// The layer's width and height in pixels.
    size: [f32; 2],
    /// The canvas's top left pixel on the frame, even, and its even width and height.
    origin: [u32; 2],
    canvas: [u32; 2],
}

impl Placed {
    /// A layer on a `frame`, painted for a picture of `whole` pixels, with `margin` pixels of canvas
    /// around it (module doc, Canvas); `None` when none of it lies on the frame.
    fn new(stands: Stands, whole: [f32; 2], frame: [u32; 2], margin: f32) -> Option<Self> {
        #[expect(clippy::cast_precision_loss, reason = "a frame's sides, at most a few thousand")]
        let sides = frame.map(|side| side as f32);
        let scale = sides[1] / whole[1];
        let size = stands.size.map(|side| side * scale);
        let centre = [stands.middle[0] * sides[0], stands.middle[1] * sides[1]];
        let min = [centre[0] - size[0] / 2.0, centre[1] - size[1] / 2.0];
        if !min.iter().chain(&size).all(|own| own.is_finite()) {
            return None;
        }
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
        let low: [u32; 2] =
            std::array::from_fn(|axis| even(min[axis] - margin, sides[axis], false));
        let high: [u32; 2] =
            std::array::from_fn(|axis| even(min[axis] + size[axis] + margin, sides[axis], true));
        let canvas = [high[0].saturating_sub(low[0]), high[1].saturating_sub(low[1])];
        (canvas[0] > 0 && canvas[1] > 0).then_some(Self { min, size, origin: low, canvas })
    }

    /// Where the layer's mesh stands in its canvas.
    fn offset(&self) -> [f32; 2] {
        #[expect(clippy::cast_precision_loss, reason = "a pixel of the frame")]
        let origin = self.origin.map(|at| at as f32);
        [self.min[0] - origin[0], self.min[1] - origin[1]]
    }
}

/// Paints one layer, frame after frame (module doc).
#[derive(Default)]
pub struct Painter {
    shown: Option<(Drawing, Stands, [u32; 2])>,
    placed: Option<Placed>,
    margin: f32,
    canvas: Canvas,
    mesh: Mesh,
    glyphs: HashMap<Option<&'static str>, GlyphCache>,
    /// What draws an icon or a text; there from the first of them on.
    drawer: Option<Drawer<'static>>,
    count: u64,
}

impl Painter {
    /// `drawing`, asked for on a picture of `whole` pixels, on a frame of `frame` pixels; `None`
    /// when nothing of it shows.
    pub fn paint(
        &mut self,
        (drawing, stands): (&Drawing, Stands),
        whole: [f32; 2],
        frame: [u32; 2],
    ) -> Option<Painted<'_>> {
        let is_same = self
            .shown
            .as_ref()
            .is_some_and(|(shown, stood, on)| shown == drawing && *stood == stands && *on == frame);
        if !is_same {
            self.placed = self.fresh(drawing, stands, (whole, frame));
            self.count += u64::from(self.placed.is_some());
            self.shown = Some((drawing.clone(), stands, frame));
        }
        let placed = self.placed?;
        let (origin, size, number) = (placed.origin, placed.canvas, self.count);
        Some(Painted { origin, size, pixels: self.canvas.pixels(), number })
    }

    /// How many pictures were painted, those that stayed the same not among them.
    pub const fn count(&self) -> u64 {
        self.count
    }

    fn fresh(
        &mut self,
        drawing: &Drawing,
        stands: Stands,
        (whole, frame): ([f32; 2], [u32; 2]),
    ) -> Option<Placed> {
        let bare = Placed::new(stands, whole, frame, 0.0)
            .or_else(|| Placed::new(stands, whole, frame, bounds(frame)))?;
        let [width, height] = drawing.size;
        let scale = (bare.size[0] / width).min(bare.size[1] / height);
        if !(scale > 0.0 && scale.is_finite()) || drawing.shapes.is_empty() {
            return None;
        }
        // The drawing stands in the middle of its room; the two are the same unless the add-on
        // draws in units of its own.
        let beside = [0, 1].map(|axis| (bare.size[axis] - drawing.size[axis] * scale) / 2.0);
        self.mesh.clear();
        let mut between = Vec::new();
        walk(&mut self.mesh, (drawing.size, &drawing.shapes), scale, &color, &mut |mesh, own| {
            between.push((mesh.indices.len(), own));
        });
        let past = past(&self.mesh, &between, bare.size, beside).min(bounds(frame));
        self.margin = self.margin.max(past.ceil());
        let placed = Placed::new(stands, whole, frame, self.margin)?;
        self.canvas.restart(placed.canvas[0], placed.canvas[1]);
        let offset = placed.offset();
        let offset = [offset[0] + beside[0], offset[1] + beside[1]];
        let mut drawn = 0;
        for (until, between) in between {
            self.canvas.draw_part(&self.mesh, drawn..until, offset);
            drawn = until;
            match between {
                Between::Word(word) => self.word(&word, offset),
                Between::Other(shape, cut) => {
                    let drawer = self
                        .drawer
                        .get_or_insert_with(|| Drawer::new(canvas::Canvas::empty(), &NoPictures));
                    if drawer.canvas.restart(placed.canvas).is_some() {
                        let place = shapes::Place { at: offset, scales: Scales::from(scale) };
                        drawer.other((shape, cut), place, canvas::dark::TEXT);
                        self.canvas.lay(drawer.canvas.premultiplied());
                    }
                }
            }
        }
        self.canvas.draw_part(&self.mesh, drawn..self.mesh.indices.len(), offset);
        Some(placed)
    }

    fn word(&mut self, word: &Word<'_>, offset: [f32; 2]) {
        let file = text::file_of(word.face, word.is_bold);
        let cache = match self.glyphs.entry(file) {
            Entry::Occupied(own) => own.into_mut(),
            Entry::Vacant(place) => {
                let system = file.and_then(text::system_bytes).map(GlyphCache::new);
                let own = system
                    .and_then(Result::ok)
                    .map_or_else(|| GlyphCache::new(text::INTER.to_vec()), Ok);
                match own {
                    Ok(cache) => place.insert(cache),
                    Err(error) => return tracing::error!("draw: {error}"),
                }
            }
        };
        let moved = |[x, y]: [f32; 2]| [x + offset[0], y + offset[1]];
        let (min, max) = (moved(word.cut.min), moved(word.cut.max));
        let label = Label {
            text: word.text,
            centre: moved(word.centre),
            text_px: word.text_px,
            max_width: word.max_width,
            weight: if word.is_bold { 700 } else { 500 },
            colour: word.colour,
            clip_y: [min[1], max[1]],
            clip_x: [min[0], max[0]],
            tabular: word.is_number,
        };
        cache.draw(&mut self.canvas, &label);
    }

    /// How far the last picture's triangles reach past its canvas, in pixels; for the tests.
    #[cfg(feature = "test-support")]
    pub fn overdraw(&self) -> f32 {
        let Some(placed) = &self.placed else { return 0.0 };
        #[expect(clippy::cast_precision_loss, reason = "a canvas's sides")]
        let canvas = placed.canvas.map(|side| side as f32);
        past(&self.mesh, &[], canvas, placed.offset())
    }
}

/// A colour of a drawing in an export: the app's dark ones, unless the app settled it before.
fn color(color: Color) -> [u8; 4] {
    shapes::ink(color, canvas::dark::TEXT)
}

/// The most a drawing is followed past its room: all of the frame, wherever it stands.
fn bounds(frame: [u32; 2]) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "a frame's sides, at most a few thousand")]
    let most = frame[0].max(frame[1]) as f32;
    most
}

/// How far what is drawn reaches past a rectangle of `size` it stands in at `at`.
fn past(mesh: &Mesh, between: &[(usize, Between<'_>)], size: [f32; 2], at: [f32; 2]) -> f32 {
    let beyond = |point: [f32; 2]| {
        let point = [point[0] + at[0], point[1] + at[1]];
        let sides = [-point[0], -point[1], point[0] - size[0], point[1] - size[1]];
        sides.into_iter().fold(0.0, f32::max)
    };
    let used = mesh.indices.iter().filter_map(|index| mesh.vertices.get(*index as usize));
    let drawn = used.map(|vertex| beyond(vertex.pos));
    let others = between.iter().map(|(_, own)| match own {
        Between::Word(word) => {
            let (half, high) = (word.max_width / 2.0, word.text_px);
            let [x, y] = word.centre;
            beyond([x - half, y - high]).max(beyond([x + half, y + high]))
        }
        // How large a text or a picture is only its painting says: it gets all there is.
        Between::Other(..) => f32::INFINITY,
    });
    drawn.chain(others).fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use backspin_contract::drawing::{Dot, Face, Shape};

    use super::*;

    const WHOLE: [f32; 2] = [1920.0, 1080.0];

    #[test]
    fn a_part_stands_where_the_editors_rule_puts_it_on_an_even_canvas() {
        // The editor's rule on a picture that is the frame: the centre at the place's fractions,
        // the unit the place's height of the frame's height.
        let stands = Stands { middle: [0.25, 0.75], size: [216.0; 2] };
        let placed = Placed::new(stands, WHOLE, [1920, 1080], 8.0).unwrap();
        assert_eq!((placed.min, placed.size), ([372.0, 702.0], [216.0, 216.0]));
        assert_eq!((placed.origin, placed.canvas), ([364, 694], [232, 232]));
        assert_eq!(placed.offset(), [8.0, 8.0]);
        // A fraction of a pixel stays the mesh's; the canvas is even and holds the margin.
        let odd = Stands { middle: [0.3333, 0.75], size: [165.3, 90.9] };
        let placed = Placed::new(odd, WHOLE, [1920, 1080], 3.0).unwrap();
        assert!(placed.origin.iter().chain(&placed.canvas).all(|side| side.is_multiple_of(2)));
        assert!(placed.offset().iter().all(|side| (3.0..5.0).contains(side)), "{placed:?}");
        // At the frame's edge the canvas is cut to the frame; off it there is none.
        let corner = Stands { middle: [0.0, 1.0], ..stands };
        let placed = Placed::new(corner, WHOLE, [1920, 1080], 8.0).unwrap();
        assert_eq!((placed.origin, placed.canvas), ([0, 964], [116, 116]));
        assert_eq!(placed.offset(), [-108.0, 8.0]);
        // A frame of another size than the picture: the part keeps its share of it.
        let half = Placed::new(stands, WHOLE, [960, 540], 4.0).unwrap();
        assert_eq!((half.min, half.size), ([186.0, 351.0], [108.0, 108.0]));
    }

    #[test]
    fn a_layer_is_painted_where_it_stands_and_only_as_far_as_it_reaches() {
        let red = Color::Rgba(255, 0, 0, 255);
        let corner = Stands { middle: [0.75, 0.25], size: [200.0, 100.0] };
        // The add-on's own units: the drawing fills its room.
        let small = Drawing::new(20.0, 10.0).rect([0.0, 0.0], [20.0, 10.0], 0.0, red);
        let mut painter = Painter::default();
        let layer = painter.paint((&small, corner), [2000.0, 1000.0], [1000, 500]).unwrap();
        // 100 pixels wide and 50 high around 750, 125, and a pixel of soft edge.
        assert_eq!((layer.origin, layer.size), ([698, 98], [104, 54]));
        let pixel = |x: usize, y: usize| {
            let at = ((y - 98) * 104 + x - 698) * 4;
            layer.pixels[at..at + 4].to_vec()
        };
        assert_eq!(pixel(750, 125), [255, 0, 0, 255]);
        assert_eq!(pixel(698, 98), [0, 0, 0, 0], "clear around it");
        painter.paint((&small, corner), [2000.0, 1000.0], [1000, 500]);
        assert_eq!(painter.count(), 1, "the same again");

        // What the drawing has past its room is there too, and an icon with a text over it.
        let wide = small.clone().circle([0.0, 0.0], 4.0, red).text([2.0, 2.0], "7", 6.0, red);
        let layer = painter.paint((&wide, corner), [2000.0, 1000.0], [1000, 500]).unwrap();
        assert!(layer.origin[0] < 682 && layer.origin[1] < 82, "{:?}", layer.origin);
        let empty = Drawing::new(20.0, 10.0);
        assert_eq!(painter.paint((&empty, corner), [2000.0, 1000.0], [1000, 500]), None);
        assert_eq!(painter.count(), 2);
    }

    /// A line of many short pieces, half clear: where two of them met there was a stripe.
    #[test]
    fn a_line_of_changing_width_is_one_even_surface() {
        let dot = |at: u8| Dot {
            at: [10.0 + 2.3 * f32::from(at), 50.0],
            width: 20.0,
            color: [200, 100, 50, 128],
        };
        let points = (0..30).map(dot).collect();
        let drawing = Drawing::new(100.0, 100.0).shape(Shape::Ink { points });
        let mut painter = Painter::default();
        let whole = Stands { middle: [0.5; 2], size: [100.0; 2] };
        let layer = painter.paint((&drawing, whole), [100.0; 2], [100; 2]).unwrap();
        assert_eq!((layer.origin, layer.size), ([0, 0], [100, 100]));
        let middle = &layer.pixels[(50 * 100 + 20) * 4..(50 * 100 + 60) * 4];
        assert!(middle.chunks(4).all(|pixel| pixel == [100, 50, 25, 128]), "{middle:?}");
    }

    #[test]
    fn a_word_is_set_in_its_face_and_shows_only_in_its_cut() {
        let word = |face| Shape::Word {
            center: [50.0, 50.0],
            text: "I".to_owned(),
            size: 60.0,
            most: 90.0,
            color: Color::Rgba(255, 255, 255, 255),
            face,
            is_bold: true,
            is_number: false,
        };
        let whole = Stands { middle: [0.5; 2], size: [100.0; 2] };
        let lit = |shape: Shape, y: usize| {
            let drawing = Drawing::new(100.0, 100.0).shape(shape);
            let mut painter = Painter::default();
            let layer = painter.paint((&drawing, whole), [100.0; 2], [100; 2]).unwrap();
            layer.pixels[(y * 100 + 50) * 4 + 3]
        };
        for face in [Face::App, Face::Narrow, Face::Plain] {
            assert_eq!(lit(word(face), 50), 255, "{face:?}");
        }
        let upper = |shape| Shape::Cut { at: [0.0; 2], size: [100.0, 45.0], shapes: vec![shape] };
        assert_eq!((lit(upper(word(Face::App)), 40), lit(upper(word(Face::App)), 50)), (255, 0));
    }
}
