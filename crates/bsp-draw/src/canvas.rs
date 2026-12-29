//! The picture while it is painted: shapes, icons and pictures in points onto pixels.
//!
//! What is drawn in a group ([`Canvas::group`]) is turned, sized and faded on its way to the pixels:
//! nothing is drawn first and turned later, so its edges stay as sharp as those around it.

use std::collections::HashMap;

use backspin_contract::view::{Fit, Tone};
use bsp_view::Group;
use resvg::tiny_skia::{
    Color, FillRule, FilterQuality, IntSize, LineCap, LineJoin, Mask, Paint, Path, PathBuilder,
    Pattern, Pixmap, Point as SkPoint, Rect as SkRect, Shader, SpreadMode, Stroke, Transform,
};
use resvg::usvg;

use crate::Image;
use crate::mesh::{Mesh, Pictured};
use crate::raster;

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// The grid every icon is drawn on.
const GRID: f32 = 24.0;
/// How far a curve's handles reach to make a quarter of a circle.
const QUARTER: f32 = 0.552_284_8;

/// Red, green, blue and alpha.
pub(crate) type Ink = [u8; 4];

/// The app's dark colours (`ui_theme::theme::palette`), which every drawn picture takes: it stands
/// among videos, whatever theme the user picked.
pub(crate) mod dark {
    use super::Ink;

    const fn hex(rgb: u32) -> Ink {
        let [_, red, green, blue] = rgb.to_be_bytes();
        [red, green, blue, 255]
    }

    pub(crate) const GROUND: Ink = hex(0x0E_0E_10);
    pub(crate) const PANEL: Ink = hex(0x18_18_1B);
    pub(crate) const FIELD: Ink = hex(0x23_23_27);
    pub(crate) const RAISE: Ink = [0x2C, 0x2C, 0x32, 255];
    pub(crate) const LINE: Ink = hex(0x2A_2A_2F);
    pub(crate) const LINE_STRONG: Ink = hex(0x34_34_3A);
    pub(crate) const TEXT: Ink = hex(0xF1_F1_F3);
    pub(crate) const CONTROL: Ink = hex(0xE4_E4_E7);
    pub(crate) const STRONG: Ink = hex(0xD4_D4_D8);
    pub(crate) const MUTED: Ink = hex(0xA1_A1_A8);
    pub(crate) const FAINT: Ink = hex(0x8B_8B_93);
    pub(crate) const ACCENT: Ink = hex(0x4F_8C_FF);
    pub(crate) const GOOD: Ink = hex(0x3F_B9_50);
    pub(crate) const WARNING: Ink = hex(0xE0_A4_3A);
    pub(crate) const BAD: Ink = hex(0xFF_6B_70);
    pub(crate) const EDGE: Ink = hex(0x3A_3A_40);
    /// A button at rest: `Palette::control`, where [`CONTROL`] is the ink of what is on one.
    pub(crate) const BUTTON: Ink = hex(0x1F_1F_23);
    pub(crate) const HOVER: Ink = [255, 255, 255, 10];
    pub(crate) const PRESSED: Ink = [255, 255, 255, 18];
    pub(crate) const ON_ACCENT: Ink = hex(0xFF_FF_FF);
    pub(crate) const SCRIM: Ink = [0, 0, 0, 140];
    pub(crate) const SHADOW: Ink = [0, 0, 0, 140];
}

pub(crate) const fn tone(tone: Tone) -> Option<Ink> {
    match tone {
        Tone::Neutral => None,
        Tone::Accent => Some(dark::ACCENT),
        Tone::Good => Some(dark::GOOD),
        Tone::Warning => Some(dark::WARNING),
        Tone::Bad => Some(dark::BAD),
    }
}

/// `ink` with its alpha at the share `kept`.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a share of a byte")]
pub(crate) fn faded([red, green, blue, alpha]: Ink, kept: f32) -> Ink {
    [red, green, blue, (f32::from(alpha) * kept.clamp(0.0, 1.0)).round() as u8]
}

/// A rectangle in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub at: [f32; 2],
    pub size: [f32; 2],
}

impl Rect {
    pub(crate) const fn new(at: [f32; 2], size: [f32; 2]) -> Self {
        Self { at, size }
    }

    pub(crate) fn shrunk(self, by: f32) -> Self {
        let size = self.size.map(|side| (side - 2.0 * by).max(0.0));
        Self { at: self.at.map(|at| at + by), size }
    }

    pub(crate) fn centre(self) -> [f32; 2] {
        [self.at[0] + self.size[0] / 2.0, self.at[1] + self.size[1] / 2.0]
    }
}

/// How round the corners of a rectangle are, from the left top one on the way a clock runs.
#[derive(Clone, Copy)]
pub(crate) struct Corners([f32; 4]);

impl From<f32> for Corners {
    fn from(own: f32) -> Self {
        Self([own; 4])
    }
}

impl From<[f32; 4]> for Corners {
    fn from(own: [f32; 4]) -> Self {
        Self(own)
    }
}

/// What a group does to all that is drawn in it, with the groups around it.
#[derive(Clone, Copy)]
pub(crate) struct Grouped {
    way: Transform,
    scale: f32,
    strength: f32,
}

/// The picture (module doc). A shape with a number that is none, or without an area, is left out.
pub(crate) struct Canvas {
    pixels: Pixmap,
    /// Pixels a point.
    scale: f32,
    icons: HashMap<String, usvg::Tree>,
    /// What shows of the shapes that follow; all of them without one.
    window: Option<Mask>,
    group: Option<Grouped>,
}

fn paint(ink: Ink) -> Paint<'static> {
    let [red, green, blue, alpha] = ink;
    let shader = Shader::SolidColor(Color::from_rgba8(red, green, blue, alpha));
    Paint { shader, anti_alias: true, ..Paint::default() }
}

/// The outline of `rect` with corners of `round` points.
fn rounded(rect: Rect, Corners(round): Corners) -> Option<Path> {
    let ([left, top], [width, height]) = (rect.at, rect.size);
    let round = round.map(|own| own.min(width.min(height) / 2.0).max(0.0));
    if round.iter().all(|own| *own <= 0.0) {
        return SkRect::from_xywh(left, top, width, height).map(PathBuilder::from_rect);
    }
    let (right, bottom) = (left + width, top + height);
    let [one, two, three, four] = round;
    let [first, second, third, fourth] = round.map(|own| own * (1.0 - QUARTER));
    let mut path = PathBuilder::new();
    path.move_to(left + one, top);
    path.line_to(right - two, top);
    path.cubic_to(right - second, top, right, top + second, right, top + two);
    path.line_to(right, bottom - three);
    path.cubic_to(right, bottom - third, right - third, bottom, right - three, bottom);
    path.line_to(left + four, bottom);
    path.cubic_to(left + fourth, bottom, left, bottom - fourth, left, bottom - four);
    path.line_to(left, top + one);
    path.cubic_to(left, top + first, left + first, top, left + one, top);
    path.close();
    path.finish()
}

impl Canvas {
    /// A picture of `size` pixels, `scale` of them a point, filled with the ground.
    pub(crate) fn new(size: [u32; 2], scale: f32) -> Option<Self> {
        let mut pixels = Pixmap::new(size[0], size[1])?;
        let [red, green, blue, alpha] = dark::GROUND;
        pixels.fill(Color::from_rgba8(red, green, blue, alpha));
        Some(Self { pixels, scale, icons: HashMap::new(), window: None, group: None })
    }

    /// The finished picture. Nothing of it is clear, so its colours are as they are.
    pub(crate) fn finish(self) -> Image {
        let (width, height) = (self.pixels.width(), self.pixels.height());
        Image { width, height, pixels: self.pixels.take_demultiplied() }
    }

    /// Nothing, until a [`Canvas::restart`]; its points are pixels.
    pub(crate) fn empty() -> Self {
        let pixels = Pixmap::new(1, 1).expect("a picture of one pixel");
        Self { pixels, scale: 1.0, icons: HashMap::new(), window: None, group: None }
    }

    /// Starts a clear picture of `size` pixels, with the icons read before.
    pub(crate) fn restart(&mut self, size: [u32; 2]) -> Option<()> {
        self.pixels = Pixmap::new(size[0], size[1])?;
        Some(())
    }

    /// The picture as it is, its colours multiplied with their alpha.
    pub(crate) fn premultiplied(&self) -> &[u8] {
        self.pixels.data()
    }

    /// From here on only what lies in `rect` shows; gives back what showed before.
    pub(crate) fn window(&mut self, rect: Rect) -> Option<Mask> {
        let to_pixels = self.to_pixels();
        let mut window = Mask::new(self.pixels.width(), self.pixels.height())?;
        if let Some(path) = rounded(rect, 0.0.into()) {
            window.fill_path(&path, FillRule::Winding, true, to_pixels);
            if let Some(outer) = &self.window {
                window = outer.clone();
                window.intersect_path(&path, FillRule::Winding, true, to_pixels);
            }
        }
        self.window.replace(window)
    }

    /// Ends a [`Canvas::window`] with what it gave.
    pub(crate) fn window_ends(&mut self, before: Option<Mask>) {
        self.window = before;
    }

    fn to_pixels(&self) -> Transform {
        let own = Transform::from_scale(self.scale, self.scale);
        self.group.map_or(own, |group| own.pre_concat(group.way))
    }

    /// From here on all is drawn as `group` has it, but for its cut; gives back what was before.
    pub(crate) fn group(&mut self, own: &Group) -> Option<Grouped> {
        let ([x, y], [right, down]) = ([own.around.x, own.around.y], own.shift);
        let outer =
            self.group.unwrap_or(Grouped { way: Transform::identity(), scale: 1.0, strength: 1.0 });
        let still = Group { opacity: 1.0, cut: None, ..*own };
        let way = if still.is_none() {
            outer.way
        } else {
            let to = Transform::from_translate(x + right, y + down);
            let turned =
                to.pre_concat(Transform::from_rotate(own.turn)).pre_scale(own.scale, own.scale);
            outer.way.pre_concat(turned.pre_translate(-x, -y))
        };
        let (scale, strength) = (outer.scale * own.scale, outer.strength * own.opacity);
        self.group.replace(Grouped { way, scale, strength })
    }

    /// Ends a [`Canvas::group`] with what it gave.
    pub(crate) fn group_ends(&mut self, before: Option<Grouped>) {
        self.group = before;
    }

    /// How strong all is that is drawn now.
    fn strength(&self) -> f32 {
        self.group.map_or(1.0, |own| own.strength)
    }

    fn seen(&self, ink: Ink) -> Ink {
        if self.strength() < 1.0 { faded(ink, self.strength()) } else { ink }
    }

    /// Whether what is drawn now is turned, sized or moved.
    fn is_turned(&self) -> bool {
        self.group.is_some_and(|own| !own.way.is_identity())
    }

    pub(crate) fn fill(&mut self, path: Option<&Path>, ink: Ink) {
        if let Some(path) = path {
            let ink = self.seen(ink);
            let to_pixels = self.to_pixels();
            let window = self.window.as_ref();
            self.pixels.fill_path(path, &paint(ink), FillRule::Winding, to_pixels, window);
        }
    }

    pub(crate) fn rect(&mut self, rect: Rect, round: impl Into<Corners>, ink: Ink) {
        self.fill(rounded(rect, round.into()).as_ref(), ink);
    }

    pub(crate) fn stroke(
        &mut self,
        path: Option<&Path>,
        (width, line_cap): (f32, LineCap),
        ink: Ink,
    ) {
        let Some(path) = path else { return };
        let ink = self.seen(ink);
        let stroke = Stroke { width, line_cap, line_join: LineJoin::Round, ..Stroke::default() };
        let to_pixels = self.to_pixels();
        self.pixels.stroke_path(path, &paint(ink), &stroke, to_pixels, self.window.as_ref());
    }

    /// The pixels of a point, as large as it is drawn now.
    pub(crate) fn per_point(&self) -> f32 {
        self.group.map_or(self.scale, |own| self.scale * own.scale)
    }

    /// Its sides in points.
    #[expect(clippy::cast_precision_loss, reason = "a picture's sides")]
    pub(crate) fn size(&self) -> [f32; 2] {
        [self.pixels.width(), self.pixels.height()].map(|side| side as f32 / self.scale)
    }

    /// `mesh`, in pixels as large as [`Self::per_point`] says, with its origin at the point `at`.
    pub(crate) fn mesh(&mut self, mesh: &Mesh, at: [f32; 2]) {
        if self.group.is_none() {
            return self.triangles(mesh, at.map(|at| at * self.scale));
        }
        self.triangles(&self.grouped(mesh, at), [0.0; 2]);
    }

    /// The same where the group has it, from the corner of the picture on.
    fn grouped(&self, mesh: &Mesh, at: [f32; 2]) -> Mesh {
        let (mut own, way) = (mesh.clone(), self.to_pixels());
        let (per_point, strength) = (self.per_point().max(f32::EPSILON), self.strength());
        for vertex in &mut own.vertices {
            let [x, y] = vertex.pos;
            let mut place = SkPoint::from_xy(x / per_point + at[0], y / per_point + at[1]);
            way.map_point(&mut place);
            (vertex.pos, vertex.colour) = ([place.x, place.y], faded(vertex.colour, strength));
        }
        own
    }

    /// The room `mesh` takes on the picture, in whole pixels: its corner and its size.
    fn room(&self, mesh: &Mesh, at: [f32; 2]) -> Option<([f32; 2], [u32; 2])> {
        let mut low = [f32::INFINITY; 2];
        let mut high = [0.0_f32; 2];
        for vertex in &mesh.vertices {
            for axis in [0, 1] {
                low[axis] = low[axis].min(vertex.pos[axis] + at[axis]);
                high[axis] = high[axis].max(vertex.pos[axis] + at[axis]);
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "a picture's sides")]
        let sides = [self.pixels.width() as f32, self.pixels.height() as f32];
        let low = low.map(|at| at.max(0.0).floor());
        let size = [0, 1].map(|axis| whole(high[axis].min(sides[axis]).ceil() - low[axis]));
        let [Some(width), Some(height)] = size else { return None };
        Some((low, [width, height]))
    }

    /// `mesh` with its origin at the pixel `at`.
    fn triangles(&mut self, mesh: &Mesh, at: [f32; 2]) {
        let Some((low, [width, height])) = self.room(mesh, at) else { return };
        let mut drawn = raster::Canvas::new(width, height);
        drawn.draw(mesh, [at[0] - low[0], at[1] - low[1]]);
        let size = IntSize::from_wh(width, height);
        let pixels = size.and_then(|size| Pixmap::from_vec(drawn.into_pixels(), size));
        let Some(drawn) = pixels else { return };
        let place = Transform::from_translate(low[0], low[1]);
        let plain = resvg::tiny_skia::PixmapPaint::default();
        self.pixels.draw_pixmap(0, 0, drawn.as_ref(), &plain, place, self.window.as_ref());
    }

    /// A ground that is a picture: `image` as `own` has it, cut to its form.
    pub(crate) fn pictured(&mut self, own: &Pictured<'_>, image: &Image) {
        let form = self.group.map(|_| self.grouped(&own.mesh, [0.0; 2]));
        let form = form.as_ref().unwrap_or(&own.mesh);
        let Some((low, size)) = self.room(form, [0.0; 2]) else { return };
        let Some(mut drawn) = self.sampled(own, image, (low, size)) else { return };
        let mut cover = raster::Canvas::new(size[0], size[1]);
        cover.draw(form, low.map(|own| -own));
        let covers = cover.pixels().as_chunks::<4>().0;
        for (pixel, [.., cover]) in drawn.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(covers) {
            let part = |own| (u32::from(own) * u32::from(*cover) + 127) / 255;
            *pixel = pixel.map(|own| u8::try_from(part(own)).unwrap_or(u8::MAX));
        }
        let place = Transform::from_translate(low[0], low[1]);
        let plain = resvg::tiny_skia::PixmapPaint::default();
        self.pixels.draw_pixmap(0, 0, drawn.as_ref(), &plain, place, self.window.as_ref());
    }

    /// The part of `image` that lies on `size` pixels of the picture from `low` on.
    fn sampled(
        &self,
        own: &Pictured<'_>,
        image: &Image,
        (low, size): ([f32; 2], [u32; 2]),
    ) -> Option<Pixmap> {
        #[expect(clippy::cast_precision_loss, reason = "a picture's sides")]
        let sides = |sides: [u32; 2]| sides.map(|side| side as f32);
        let [from, to] = own.shares(sides([image.width, image.height]));
        // All of the picture, in pixels of the form.
        let corner = [own.around.min.x, own.around.min.y];
        let room = [own.around.width(), own.around.height()];
        let whole = [0, 1].map(|axis| room[axis] / (to[axis] - from[axis]));
        let at = [0, 1].map(|axis| corner[axis] - from[axis] * whole[axis]);
        let source = shrunk(image, whole)?;
        let small = sides([source.width(), source.height()]);
        let mut place = Transform::from_translate(at[0], at[1])
            .pre_scale(whole[0] / small[0], whole[1] / small[1]);
        if self.group.is_some() {
            let point = 1.0 / self.per_point().max(f32::EPSILON);
            place = place.post_scale(point, point).post_concat(self.to_pixels());
        }
        let place = place.post_translate(-low[0], -low[1]);
        let mut drawn = Pixmap::new(size[0], size[1])?;
        // One that is there whole leaves the rest free: then only it is filled.
        let is_whole = own.fit == Fit::Whole;
        let (room, on, of) = if is_whole {
            (small, place, Transform::identity())
        } else {
            (sides(size), Transform::identity(), place)
        };
        let quality = FilterQuality::Bicubic;
        let shader = Pattern::new(source.as_ref(), SpreadMode::Pad, quality, 1.0, of);
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        drawn.fill_rect(SkRect::from_xywh(0.0, 0.0, room[0], room[1])?, &paint, on, None);
        Some(drawn)
    }

    /// The line around `rect`, inside it.
    pub(crate) fn edge(&mut self, rect: Rect, round: impl Into<Corners>, (width, ink): (f32, Ink)) {
        let Corners(round) = round.into();
        let inside = rounded(rect.shrunk(width / 2.0), round.map(|own| own - width / 2.0).into());
        self.stroke(inside.as_ref(), (width, LineCap::Butt), ink);
    }

    /// The app's icon `name` in the middle of `rect`; a plain ring for one it does not know.
    pub(crate) fn icon(&mut self, name: &str, rect: Rect, ink: Ink) {
        if !self.icons.contains_key(name) {
            let named = |name: &str| ICONS.iter().find(|(own, _)| *own == name);
            let Some((_, source)) = named(name).or_else(|| named("circle")) else { return };
            match usvg::Tree::from_data(source, &usvg::Options::default()) {
                Ok(tree) => drop(self.icons.insert(name.to_owned(), tree)),
                Err(error) => {
                    return tracing::warn!("draw: the icon {name} does not read: {error}");
                }
            }
        }
        let side = rect.size[0].min(rect.size[1]) * self.per_point();
        // A turned one has room for its corners, and stands between two pixels.
        let corner = rect.centre().map(|own| own - rect.size[0].min(rect.size[1]) / 2.0);
        let (room, grid, place) = if self.is_turned() {
            let room = (side * std::f32::consts::SQRT_2).ceil() + 2.0;
            let mut centre = SkPoint::from_xy(rect.centre()[0], rect.centre()[1]);
            let way = self.to_pixels();
            way.map_point(&mut centre);
            let place = [centre.x, centre.y].map(|own| (own - room / 2.0).floor());
            let points = rect.size[0].min(rect.size[1]) / GRID;
            let grid = way.post_translate(-place[0], -place[1]);
            let grid = grid.pre_translate(corner[0], corner[1]).pre_scale(points, points);
            (room, grid, place)
        } else {
            let place = rect.centre().map(|at| (at * self.scale - side / 2.0).round());
            (side, Transform::from_scale(side / GRID, side / GRID), place)
        };
        let Some(mut drawn) = whole(room).and_then(|side| Pixmap::new(side, side)) else { return };
        let Some(tree) = self.icons.get(name) else { return };
        resvg::render(tree, grid, &mut drawn.as_mut());
        // The drawing is white: its coverage takes the colour.
        let [red, green, blue, alpha] = self.seen(ink).map(u32::from);
        for pixel in drawn.data_mut().as_chunks_mut::<4>().0 {
            let cover = u32::from(pixel[3]) * alpha / 255;
            let over = |value: u32| u8::try_from(value * cover / 255).unwrap_or(u8::MAX);
            *pixel = [over(red), over(green), over(blue), over(255)];
        }
        let place = Transform::from_translate(place[0], place[1]);
        let plain = resvg::tiny_skia::PixmapPaint::default();
        self.pixels.draw_pixmap(0, 0, drawn.as_ref(), &plain, place, self.window.as_ref());
    }

    /// `image` over all of `rect`, what does not fit cut at both sides alike.
    pub(crate) fn picture(&mut self, image: &Image, rect: Rect, round: impl Into<Corners>) {
        let room = rect.size.map(|side| side * self.scale);
        let seen = rect.size.map(|side| side * self.per_point());
        let Some(source) = shrunk(image, seen) else { return };
        #[expect(clippy::cast_precision_loss, reason = "a picture's sides")]
        let own = [source.width() as f32, source.height() as f32];
        let scale = (room[0] / own[0]).max(room[1] / own[1]);
        let left = rect.at[0] * self.scale + (room[0] - own[0] * scale) / 2.0;
        let top = rect.at[1] * self.scale + (room[1] - own[1] * scale) / 2.0;
        let place = Transform::from_row(scale, 0.0, 0.0, scale, left, top);
        // The path is given in points and its transform is laid over the pattern's.
        let to_points = Transform::from_scale(1.0 / self.scale, 1.0 / self.scale);
        let shader = Pattern::new(
            source.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Bicubic,
            self.strength(),
            place.post_concat(to_points),
        );
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        if let Some(path) = rounded(rect, round.into()) {
            let to_pixels = self.to_pixels();
            let window = self.window.as_ref();
            self.pixels.fill_path(&path, &paint, FillRule::Winding, to_pixels, window);
        }
    }
}

/// A side as whole pixels; `None` for none, or for more than any picture here has.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked before")]
fn whole(side: f32) -> Option<u32> {
    (1.0..=4_096.0).contains(&side).then(|| side.round() as u32)
}

/// `image` for a room of `room` pixels: premultiplied, and made smaller by a whole number while it
/// is twice as large or more, each new pixel the mean of its block. Reading single points of a
/// large picture would flicker.
fn shrunk(image: &Image, room: [f32; 2]) -> Option<Pixmap> {
    let (width, height) = (image.width as usize, image.height as usize);
    if image.pixels.len() != width * height * 4 || width == 0 || height == 0 {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a picture's sides; a negative or missing number becomes 1"
    )]
    let step = (width as f32 / room[0]).min(height as f32 / room[1]).clamp(1.0, 64.0) as usize;
    let small = [(width / step).max(1), (height / step).max(1)];
    let side = |side: usize| u32::try_from(side).ok();
    let mut made = Pixmap::new(side(small[0])?, side(small[1])?)?;
    let rows: Vec<&[u8]> = image.pixels.chunks_exact(width * 4).collect();
    for (at, pixel) in made.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (at % small[0] * step, at / small[0] * step);
        let (mut sum, mut count) = ([0u32; 4], 0);
        for row in rows.get(y..(y + step).min(height)).unwrap_or_default() {
            let block = row.get(x * 4..((x + step) * 4).min(row.len())).unwrap_or_default();
            for &[red, green, blue, alpha] in block.as_chunks::<4>().0 {
                let alpha = u32::from(alpha);
                for (sum, value) in sum.iter_mut().zip([red, green, blue]) {
                    *sum += u32::from(value) * alpha / 255;
                }
                sum[3] += alpha;
                count += 1;
            }
        }
        *pixel = sum.map(|sum| u8::try_from(sum / count.max(1)).unwrap_or(u8::MAX));
    }
    Some(made)
}
