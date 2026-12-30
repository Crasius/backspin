//! The keyboard's drawing: each cap in its fixed box, how far its key is pressed, and what it reads.
//!
//! - **A cap never moves**. A cap's box is a function of its place, the gap and the layer's size
//!   alone ([`box_of`]): never of the press, the depth or the time. A press shows only as fill,
//!   outline, corner shape, text colour and glow; the outline is drawn inside the box, and the glow
//!   is the one thing that reaches past it.
//! - **Two inputs per cap** ([`CapState`]): `press`, the press the game got (the key's down state,
//!   ramped), and `depth`, how far the key is pressed (the keyboard's exact value where the clip has
//!   live depth, else the press itself, so such a cap shows full or empty).
//! - **What the depth draws** ([`DepthShows`]): Fill, the pressed key colour from the cap's
//!   bottom edge up to the depth, with the label in the pressed text colour below that line and
//!   the idle one above; Edge, the pressed outline from the bottom edge up to the depth, and
//!   from 90 % on the cap fades to the pressed key colour; Bar, a level bar under the letter,
//!   filled from the left. The press the game got draws the pressed outline and corners (Fill,
//!   Bar), the label at full opacity (Edge) or in the pressed text colour (Bar).
//! - **Lengths** of the look are tenths of a pixel on a cap of 44 px and scale with the cap.
//! - **Labels** come last, over all caps. A label a fill line crosses is there twice, cut on either
//!   side of the line. A part-pressed key with live depth reads its percent in place of its letter
//!   where the look asks for it.
//! - **The backdrop** is a plate behind the group that reaches the look's padding past the caps. For
//!   a blurred one the picture under the plate is asked for out of focus.

use backspin::layer::{Cell, Placed};
use backspin::prelude::*;

use crate::board::{self, Cap};
use crate::keys::CapState;
use crate::look::{CapLook, DepthShows, KeyFont, KeysBackdrop, KeysLook, Rgb, Rgba};

/// A label's text size as a share of a key's side: 16 px on a 44 px cap.
const TEXT_SHARE: f32 = 0.36;
/// The room a label keeps from its cap's sides, as a share of a key's side.
const TEXT_INSET: f32 = 0.08;
/// A wheel cap's arrow: half its width and its height as shares of a key's side.
const ARROW: (f32, f32) = (0.16, 0.14);
/// The depth from which an Edge cap fades to the pressed key colour.
const EDGE_SOLID_FROM: f32 = 0.9;
/// A Bar cap: where the letter's centre and the bar sit, as shares of the cap's height, the
/// bar's width as a share of the cap's (Space's in place of its sign), and its height in
/// tenths of a pixel.
const BAR_LABEL_Y: f32 = 0.42;
const BAR_Y: (f32, f32) = (0.78, 0.5);
const BAR_WIDTH: (f32, f32) = (0.56, 0.8);
const BAR_TENTHS: f32 = 24.0;
/// The empty bar: white at 20 %.
const BAR_TRACK: Rgba = Rgb::WHITE.with_alpha(51);
/// Space's sign in place of a word: its width as a share of the cap's, where it sits as a
/// share of the cap's height, and its height in tenths of a pixel.
const SPACE_SIGN: (f32, f32, f32) = (0.3, 0.6, 16.0);
/// Between these depths a key with live depth reads its percent.
const PERCENT_RANGE: (f32, f32) = (0.02, 0.995);

/// The value `share` of the way from `from` to `to`.
fn between(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

/// `0..=1` as a byte.
fn unit_to_byte(unit: f32) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 before the cast"
    )]
    let byte = (unit.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

/// A colour between `from` and `to` with their own alphas.
fn mix(from: Rgba, to: Rgba, share: f32) -> Rgba {
    let share = share.clamp(0.0, 1.0);
    let channel =
        |from: u8, to: u8| unit_to_byte(between(f32::from(from), f32::from(to), share) / 255.0);
    Rgba(channel(from.0, to.0), channel(from.1, to.1), channel(from.2, to.2), channel(from.3, to.3))
}

/// `colour` with its alpha scaled by `by`.
fn faded(colour: Rgba, by: f32) -> Rgba {
    Rgba(colour.0, colour.1, colour.2, unit_to_byte(f32::from(colour.3) / 255.0 * by))
}

const fn ink(Rgba(red, green, blue, alpha): Rgba) -> Color {
    Color::Rgba(red, green, blue, alpha)
}

fn plate(min: [f32; 2], max: [f32; 2], round: f32, colour: Rgba) -> Shape {
    let size = [max[0] - min[0], max[1] - min[1]];
    Shape::Rect { at: min, size, round, fill: Some(ink(colour)), line: None }
}

/// The box of a cap in the cell `cell`, its top left and bottom right corner in pixels of the layer,
/// whose key unit is `key_px` pixels (module doc, A cap never moves).
pub fn box_of(cell: Cell, look: &KeysLook, key_px: f32) -> [[f32; 2]; 2] {
    let quarter = key_px / board::CELLS_PER_KEY;
    let scale = key_px / f32::from(KeysLook::DESIGN_CAP_PX);
    let inset = f32::from(look.gap) / 10.0 * scale / 2.0;
    let Cell(left, top, width, height) = cell;
    let (right, bottom) = (left + u16::from(width), top + u16::from(height));
    [
        [f32::from(left) * quarter + inset, f32::from(top) * quarter + inset],
        [f32::from(right) * quarter - inset, f32::from(bottom) * quarter - inset],
    ]
}

/// The shapes of the caps, and the words that come after all of them.
#[derive(Default)]
struct Out {
    shapes: Vec<Shape>,
    words: Vec<Shape>,
}

/// What draws one cap: the look, the scale of its lengths, and the cap's box and state.
struct Pen<'a> {
    look: &'a KeysLook,
    idle: CapLook,
    pressed: CapLook,
    /// Pixels per pixel of the look's 44 px cap.
    scale: f32,
    /// One key unit in pixels.
    key: f32,
    cap: Option<Cap>,
    placed: &'a Placed,
    min: [f32; 2],
    max: [f32; 2],
    /// The press the game got and how far the key is pressed, `0..=1`.
    press: f32,
    depth: f32,
    /// The whole percent the labels read in place of the letter.
    percent: Option<u8>,
}

impl Pen<'_> {
    /// A length of the look in pixels.
    fn px(&self, tenths: u8) -> f32 {
        f32::from(tenths) / 10.0 * self.scale
    }

    fn height(&self) -> f32 {
        self.max[1] - self.min[1]
    }

    /// The row the depth reaches up to.
    fn depth_y(&self) -> f32 {
        self.max[1] - self.depth * self.height()
    }

    fn corners(&self) -> f32 {
        between(self.px(self.idle.corners), self.px(self.pressed.corners), self.press)
    }

    fn is_space(&self) -> bool {
        self.cap == Some(Cap::Key(board::SPACE)) && self.placed.label.is_empty()
    }

    /// `shape` in the rows from `top` to `bottom`, where these cut the cap's box: beyond its other
    /// sides there is room for all of it.
    fn in_rows(&self, shape: Shape, [top, bottom]: [f32; 2]) -> Shape {
        if top <= self.min[1] && bottom >= self.max[1] {
            return shape;
        }
        let far = self.key;
        let top = if top > self.min[1] { top } else { self.min[1] - far };
        let bottom = if bottom < self.max[1] { bottom } else { self.max[1] + far };
        let width = self.max[0] - self.min[0] + 2.0 * far;
        let at = [self.min[0] - far, top];
        Shape::Cut { at, size: [width, bottom - top], shapes: vec![shape] }
    }

    /// The idle key colour over the whole box.
    fn idle_key(&self, out: &mut Out) {
        if self.idle.key.3 > 0 {
            out.shapes.push(plate(self.min, self.max, self.corners(), self.idle.key));
        }
    }

    /// An outline `tenths` wide inside the box; a width above 0 draws at least one pixel.
    fn outline(&self, tenths: f32, colour: Rgba) -> Option<Shape> {
        (tenths > 0.0 && colour.3 > 0).then(|| Shape::Rect {
            at: self.min,
            size: [self.max[0] - self.min[0], self.height()],
            round: self.corners(),
            fill: None,
            line: Some(Stroke { width: (tenths / 10.0 * self.scale).max(1.0), color: ink(colour) }),
        })
    }

    /// The outline between its idle and its pressed look, by the press the game got.
    fn pressed_outline(&self, out: &mut Out) {
        let (idle, pressed) = (self.idle, self.pressed);
        let tenths =
            between(f32::from(idle.outline_width), f32::from(pressed.outline_width), self.press);
        out.shapes.extend(self.outline(tenths, mix(idle.outline, pressed.outline, self.press)));
    }

    /// The glow around the box of a key the game got.
    fn glow(&self, out: &mut Out) {
        let colour = faded(self.look.glow.with_alpha(self.look.glow_alpha), self.press);
        if self.look.glow_radius > 0 && colour.3 > 0 {
            out.shapes.push(Shape::Glow {
                at: self.min,
                size: [self.max[0] - self.min[0], self.height()],
                round: self.corners(),
                reach: self.px(self.look.glow_radius),
                color: ink(colour),
            });
        }
    }

    /// A level rectangle `width` wide and `tenths` high around `y`, centred in the cap.
    fn level(&self, width: f32, y: f32, tenths: f32) -> ([f32; 2], [f32; 2]) {
        let centre = f32::midpoint(self.min[0], self.max[0]);
        let half = (tenths / 10.0 * self.scale).max(2.0) / 2.0;
        ([centre - width / 2.0, y - half], [centre + width / 2.0, y + half])
    }

    /// What the cap reads, in `colour`, in the rows `rows`: its label, a wheel cap's arrow or
    /// Space's sign.
    fn legend(&self, out: &mut Out, centre_y: f32, colour: Rgba, rows: [f32; 2]) {
        if colour.3 == 0 || rows[1] <= rows[0] {
            return;
        }
        let centre = [f32::midpoint(self.min[0], self.max[0]), centre_y];
        let width = self.max[0] - self.min[0];
        let shape = match self.cap {
            Some(Cap::WheelUp) => arrow(centre, self.key, -1.0, colour),
            Some(Cap::WheelDown) => arrow(centre, self.key, 1.0, colour),
            _ if self.percent.is_none() && self.is_space() => {
                let (share, at, tenths) = SPACE_SIGN;
                let y = self.min[1] + at * self.height();
                let (min, max) = self.level(share * width, y, tenths);
                plate(min, max, (max[1] - min[1]) / 2.0, colour)
            }
            _ if self.percent.is_none() && self.placed.label.is_empty() => return,
            _ => {
                let word = self.word(centre, width, colour);
                return out.words.push(self.in_rows(word, rows));
            }
        };
        out.shapes.push(self.in_rows(shape, rows));
    }

    fn word(&self, center: [f32; 2], width: f32, colour: Rgba) -> Shape {
        let height_in_keys = f32::from(self.placed.cell.3) / board::CELLS_PER_KEY;
        Shape::Word {
            center,
            text: self
                .percent
                .map_or_else(|| self.placed.label.clone(), |percent| format!("{percent}%")),
            size: TEXT_SHARE * self.key * height_in_keys.min(1.0),
            most: (width - 2.0 * TEXT_INSET * self.key).max(1.0),
            color: ink(colour),
            face: match self.look.font {
                KeyFont::Inter => Face::App,
                KeyFont::Bahnschrift => Face::Narrow,
                KeyFont::SegoeUi => Face::Plain,
            },
            is_bold: self.look.bold,
            is_number: self.percent.is_some(),
        }
    }

    /// [`DepthShows::Fill`].
    fn fill(&self, out: &mut Out) {
        self.idle_key(out);
        let line = self.depth_y();
        if self.depth > 0.0 && self.pressed.key.3 > 0 {
            let filled = plate(self.min, self.max, self.corners(), self.pressed.key);
            let top = if self.depth < 1.0 { line } else { self.min[1] };
            out.shapes.push(self.in_rows(filled, [top, self.max[1]]));
        }
        self.pressed_outline(out);
        self.glow(out);
        let centre_y = f32::midpoint(self.min[1], self.max[1]);
        self.legend(out, centre_y, self.idle.text, [self.min[1], line]);
        self.legend(out, centre_y, self.pressed.text, [line, self.max[1]]);
    }

    /// [`DepthShows::Edge`].
    fn edge(&self, out: &mut Out) {
        let (idle, pressed) = (self.idle, self.pressed);
        self.idle_key(out);
        let solid = ((self.depth - EDGE_SOLID_FROM) / (1.0 - EDGE_SOLID_FROM)).clamp(0.0, 1.0);
        let key = faded(pressed.key, solid);
        if key.3 > 0 {
            out.shapes.push(plate(self.min, self.max, self.corners(), key));
        }
        out.shapes.extend(self.outline(f32::from(idle.outline_width), idle.outline));
        if self.depth > 0.0 {
            let top = if self.depth < 1.0 { self.depth_y() } else { self.min[1] };
            let lit = self.outline(f32::from(pressed.outline_width), pressed.outline);
            out.shapes.extend(lit.map(|lit| self.in_rows(lit, [top, self.max[1]])));
        }
        self.glow(out);
        // The press the game got brings the label to full opacity; the bottomed-out key turns
        // it to the pressed text colour with the cap.
        let mut text = mix(idle.text, pressed.text, solid);
        if idle.text.3 > 0 {
            let alpha = between(f32::from(text.3), 255.0, self.press * (1.0 - solid));
            text.3 = unit_to_byte(alpha / 255.0);
        }
        let centre_y = f32::midpoint(self.min[1], self.max[1]);
        self.legend(out, centre_y, text, [self.min[1], self.max[1]]);
    }

    /// [`DepthShows::Bar`].
    fn bar(&self, out: &mut Out) {
        let (idle, pressed) = (self.idle, self.pressed);
        self.idle_key(out);
        self.pressed_outline(out);
        self.glow(out);
        let space = self.is_space();
        let share = if space { BAR_WIDTH.1 } else { BAR_WIDTH.0 };
        let y = self.min[1] + self.height() * if space { BAR_Y.1 } else { BAR_Y.0 };
        let (min, max) = self.level(share * (self.max[0] - self.min[0]), y, BAR_TENTHS);
        out.shapes.push(plate(min, max, 0.0, BAR_TRACK));
        if self.depth > 0.0 && pressed.key.3 > 0 {
            let right = between(min[0], max[0], self.depth);
            out.shapes.push(plate(min, [right, max[1]], 0.0, pressed.key));
        }
        if !space || self.percent.is_some() {
            let text = mix(idle.text, pressed.text, self.press);
            let centre_y = self.min[1] + BAR_LABEL_Y * self.height();
            self.legend(out, centre_y, text, [self.min[1], self.max[1]]);
        }
    }
}

/// The backdrop plate of a layer of `size` under `look`.
fn backdrop(out: &mut Out, look: &KeysLook, size: [f32; 2], scale: f32) {
    if look.backdrop == KeysBackdrop::None {
        return;
    }
    let px = |tenths: u8| f32::from(tenths) / 10.0 * scale;
    let (pad, round) = (px(look.plate_padding), px(look.plate_corners));
    let (min, max) = ([-pad; 2], [size[0] + pad, size[1] + pad]);
    if look.backdrop == KeysBackdrop::Blurred {
        let size = [max[0] - min[0], max[1] - min[1]];
        out.shapes.push(Shape::Blur { at: min, size, round });
    }
    if look.plate_alpha > 0 {
        out.shapes.push(plate(min, max, round, look.plate.with_alpha(look.plate_alpha)));
    }
}

/// Draws the caps `pieces` in the states `states` (one per cap, in their order) for a layer of
/// `size` whose key unit is `key_px` pixels (module doc). A cap without a state is at rest.
pub fn draw(
    pieces: &[Placed],
    states: &[CapState],
    look: &KeysLook,
    (size, key_px): ([f32; 2], f32),
) -> Drawing {
    let mut out = Out::default();
    let scale = key_px / f32::from(KeysLook::DESIGN_CAP_PX);
    backdrop(&mut out, look, size, scale);
    let (idle, pressed) = (look.idle(), look.pressed());
    for (index, placed) in pieces.iter().enumerate() {
        let [min, max] = box_of(placed.cell, look, key_px);
        if max[0] <= min[0] || max[1] <= min[1] {
            continue;
        }
        let state = states.get(index);
        let depth = state.map_or(0.0, |state| state.depth.clamp(0.0, 1.0));
        let part_pressed = depth > PERCENT_RANGE.0 && depth < PERCENT_RANGE.1;
        let shows_percent = look.percent && part_pressed && state.is_some_and(|state| state.live);
        let pen = Pen {
            look,
            idle,
            pressed,
            scale,
            key: key_px,
            cap: board::cap_of(&placed.id),
            placed,
            min,
            max,
            press: state.map_or(0.0, |state| state.press.clamp(0.0, 1.0)),
            depth,
            percent: shows_percent.then(|| whole_percent(depth)),
        };
        match look.depth {
            DepthShows::Fill => pen.fill(&mut out),
            DepthShows::Edge => pen.edge(&mut out),
            DepthShows::Bar => pen.bar(&mut out),
        }
    }
    out.shapes.append(&mut out.words);
    Drawing { size, shapes: out.shapes, ..Drawing::default() }
}

/// `depth` of `0..=1` as a whole percent.
fn whole_percent(depth: f32) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=100 before the cast"
    )]
    let percent = (depth * 100.0).round().clamp(0.0, 100.0) as u8;
    percent
}

/// A wheel cap's arrow around `centre`: `points` is -1 for up and 1 for down.
fn arrow(centre: [f32; 2], key: f32, points: f32, colour: Rgba) -> Shape {
    let (half, height) = (ARROW.0 * key, ARROW.1 * key);
    let [x, y] = centre;
    let (tip, base) = (y + points * height / 2.0, y - points * height / 2.0);
    Shape::Polygon { points: vec![[x - half, base], [x + half, base], [x, tip]], fill: ink(colour) }
}
