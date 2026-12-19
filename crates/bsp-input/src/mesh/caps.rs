//! The keyboard's mesh: each cap in its fixed box, how far its key is pressed, and the box its
//! label goes into.
//!
//! - **A cap never moves**. A cap's box is a function of the layout, the gap
//!   and the part's size alone: never of the press, the depth or the time
//!   ([`CapsMesh::boxes`], which a test holds equal over every state). A press shows only as
//!   fill, outline, corner shape, text colour and glow; the outline is drawn inside the box,
//!   and the glow is the one thing that reaches past it.
//! - **Two inputs per cap** ([`crate::keys::CapState`]): `press`, the press the game got (the
//!   key track's down state, ramped), and `depth`, how far the key is pressed (the keyboard's
//!   exact value where the clip has live depth, else the press itself, so such a cap shows full
//!   or empty).
//! - **What the depth draws** ([`DepthShows`]): Fill, the pressed key colour from the cap's
//!   bottom edge up to the depth, with the label in the pressed text colour below that line and
//!   the idle one above; Edge, the pressed outline from the bottom edge up to the depth, and
//!   from 90 % on the cap fades to the pressed key colour; Bar, a level bar under the letter,
//!   filled from the left. The press the game got draws the pressed outline and corners (Fill,
//!   Bar), the label at full opacity (Edge) or in the pressed text colour (Bar).
//! - **Lengths** of the look are tenths of a pixel on a cap of 44 px and scale with the cap.
//! - **Labels.** The caps go into the same kind of mesh as the trail. The labels are the one
//!   thing egui's painter and the export cannot share as triangles: the editor draws each
//!   [`LabelBox`] as egui text, the export with [`crate::raster::GlyphCache`]. Both centre the
//!   text's capitals on the box's centre at the box's text size and clip it to the box's rows
//!   ([`LabelBox::clip_y`]): a label a fill line crosses is two boxes, one per side of the line.
//!   A part-pressed key with live depth reads its percent in place of its letter where the look
//!   asks for it ([`LabelBox::percent`]).
//! - **The backdrop** is a plate behind the group that reaches the look's padding past the caps
//!   ([`CapsMesh::backdrop`]); the mesh holds its colour. For a blurred one the editor and the
//!   export first draw the picture under the plate, smoothed; that needs the video's pixels
//!   and is theirs.

use bsp_model::clip::overlay::{CapKey, KeyPos, MouseCap, Rgb};

use super::{Mesh, faded};
use crate::keys::{CapState, Layout, PlacedCap};
use crate::look::{DepthShows, KeysBackdrop, KeysLook, Rgba, mix_rgba};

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

/// Where one label goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelBox {
    /// The cap's index in the layout: its label is `layout.caps[cap].label`.
    pub cap: usize,
    /// The point the text's capitals are centred on, in pixels of the part.
    pub centre: [f32; 2],
    /// The text's size in pixels.
    pub text_px: f32,
    /// The room the text has; a longer one is drawn smaller to fit.
    pub max_width: f32,
    /// Straight RGBA.
    pub colour: [u8; 4],
    /// The rows the text shows in, top and bottom, in pixels of the part: the rest is cut.
    pub clip_y: [f32; 2],
    /// The whole percent to draw in place of the cap's label, in tabular figures.
    pub percent: Option<u8>,
}

/// The plate behind the group of caps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    /// In pixels of the part; it reaches past the part's rectangle by the look's padding.
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub radius: f32,
    /// The picture under the plate is drawn smoothed before the mesh ([`KeysBackdrop::Blurred`]).
    pub blurred: bool,
}

/// The keyboard part at one time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CapsMesh {
    pub mesh: Mesh,
    pub labels: Vec<LabelBox>,
    /// Each cap's box, in the layout's order: its top left and bottom right corner in pixels of
    /// the part (module doc, A cap never moves).
    pub boxes: Vec<[[f32; 2]; 2]>,
    pub backdrop: Option<Plate>,
    /// The part's width and height in pixels: the caps' grid, without the backdrop's padding.
    pub size: [f32; 2],
}

fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

fn straight(colour: Rgba) -> [u8; 4] {
    mix_rgba(colour, colour, 0.0, 1.0)
}

/// What draws one cap: the look, the scale of its lengths, and the cap's box and state.
struct Pen<'a> {
    look: &'a KeysLook,
    /// Pixels per pixel of the look's 44 px cap.
    scale: f32,
    /// One key unit in pixels.
    key: f32,
    index: usize,
    cap: &'a PlacedCap,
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
        let (idle, pressed) = (self.look.idle.corners, self.look.pressed.corners);
        lerp(self.px(idle), self.px(pressed), self.press)
    }

    fn is_space(&self) -> bool {
        self.cap.key == CapKey::Key(KeyPos::SPACE) && self.cap.label.is_empty()
    }

    /// The idle key colour over the whole box.
    fn idle_key(&self, mesh: &mut Mesh) {
        let colour = straight(self.look.idle.key);
        if colour[3] > 0 {
            mesh.plate(self.min, self.max, self.corners(), colour);
        }
    }

    /// An outline `tenths` wide inside the box; a width above 0 draws at least one pixel.
    fn outline(&self, mesh: &mut Mesh, tenths: f32, colour: [u8; 4]) {
        if tenths > 0.0 && colour[3] > 0 {
            let width = (tenths / 10.0 * self.scale).max(1.0);
            mesh.frame(self.min, self.max, self.corners(), width, colour);
        }
    }

    /// The outline between its idle and its pressed look, by the press the game got.
    fn pressed_outline(&self, mesh: &mut Mesh) {
        let (idle, pressed) = (self.look.idle, self.look.pressed);
        let tenths =
            lerp(f32::from(idle.outline_width), f32::from(pressed.outline_width), self.press);
        self.outline(mesh, tenths, mix_rgba(idle.outline, pressed.outline, self.press, 1.0));
    }

    /// The glow around the box of a key the game got.
    fn glow(&self, mesh: &mut Mesh) {
        let colour = faded(straight(self.look.glow), self.press);
        if self.look.glow_radius > 0 && colour[3] > 0 {
            let reach = self.px(self.look.glow_radius);
            mesh.halo(self.min, self.max, self.corners(), reach, colour);
        }
    }

    /// A level rectangle `width` wide and `tenths` high around `y`, centred in the cap.
    fn level(&self, width: f32, y: f32, tenths: f32) -> ([f32; 2], [f32; 2]) {
        let centre = f32::midpoint(self.min[0], self.max[0]);
        let half = (tenths / 10.0 * self.scale).max(2.0) / 2.0;
        ([centre - width / 2.0, y - half], [centre + width / 2.0, y + half])
    }

    /// What the cap reads, in `colour`, in the rows `clip_y`: its label's box, a wheel cap's
    /// arrow or Space's sign.
    fn legend(&self, out: &mut CapsMesh, centre_y: f32, colour: [u8; 4], clip_y: [f32; 2]) {
        if colour[3] == 0 || clip_y[1] <= clip_y[0] {
            return;
        }
        let centre = [f32::midpoint(self.min[0], self.max[0]), centre_y];
        let width = self.max[0] - self.min[0];
        let first = out.mesh.indices.len();
        match self.cap.key {
            CapKey::Mouse(MouseCap::WheelUp) => {
                arrow(&mut out.mesh, centre, self.key, -1.0, colour);
            }
            CapKey::Mouse(MouseCap::WheelDown) => {
                arrow(&mut out.mesh, centre, self.key, 1.0, colour);
            }
            _ if self.percent.is_none() && self.is_space() => {
                let (share, at, tenths) = SPACE_SIGN;
                let y = self.min[1] + at * self.height();
                let (min, max) = self.level(share * width, y, tenths);
                out.mesh.plate(min, max, (max[1] - min[1]) / 2.0, colour);
            }
            _ if self.percent.is_none() && self.cap.label.is_empty() => {}
            _ => {
                let rows = f32::from(self.cap.cell.h) / 4.0;
                out.labels.push(LabelBox {
                    cap: self.index,
                    centre,
                    text_px: TEXT_SHARE * self.key * rows.min(1.0),
                    max_width: (width - 2.0 * TEXT_INSET * self.key).max(1.0),
                    colour,
                    clip_y,
                    percent: self.percent,
                });
                return;
            }
        }
        // A shape of the mesh is cut to its rows as a label's text is.
        if clip_y[0] > self.min[1] {
            out.mesh.keep_below(first, clip_y[0]);
        }
        if clip_y[1] < self.max[1] {
            out.mesh.keep_above(first, clip_y[1]);
        }
    }

    /// [`DepthShows::Fill`].
    fn fill(&self, out: &mut CapsMesh) {
        let pressed = self.look.pressed;
        self.idle_key(&mut out.mesh);
        let line = self.depth_y();
        let key = straight(pressed.key);
        if self.depth > 0.0 && key[3] > 0 {
            let first = out.mesh.indices.len();
            out.mesh.plate(self.min, self.max, self.corners(), key);
            if self.depth < 1.0 {
                out.mesh.keep_below(first, line);
            }
        }
        self.pressed_outline(&mut out.mesh);
        self.glow(&mut out.mesh);
        let centre_y = f32::midpoint(self.min[1], self.max[1]);
        self.legend(out, centre_y, straight(self.look.idle.text), [self.min[1], line]);
        self.legend(out, centre_y, straight(pressed.text), [line, self.max[1]]);
    }

    /// [`DepthShows::Edge`].
    fn edge(&self, out: &mut CapsMesh) {
        let (idle, pressed) = (self.look.idle, self.look.pressed);
        self.idle_key(&mut out.mesh);
        let solid = ((self.depth - EDGE_SOLID_FROM) / (1.0 - EDGE_SOLID_FROM)).clamp(0.0, 1.0);
        let key = faded(straight(pressed.key), solid);
        if key[3] > 0 {
            out.mesh.plate(self.min, self.max, self.corners(), key);
        }
        self.outline(&mut out.mesh, f32::from(idle.outline_width), straight(idle.outline));
        if self.depth > 0.0 {
            let first = out.mesh.indices.len();
            let lit = straight(pressed.outline);
            self.outline(&mut out.mesh, f32::from(pressed.outline_width), lit);
            if self.depth < 1.0 {
                out.mesh.keep_below(first, self.depth_y());
            }
        }
        self.glow(&mut out.mesh);
        // The press the game got brings the label to full opacity; the bottomed-out key turns
        // it to the pressed text colour with the cap.
        let mut text = mix_rgba(idle.text, pressed.text, solid, 1.0);
        if idle.text.3 > 0 {
            let alpha = lerp(f32::from(text[3]), 255.0, self.press * (1.0 - solid));
            text[3] = crate::look::unit_to_byte(alpha / 255.0);
        }
        let centre_y = f32::midpoint(self.min[1], self.max[1]);
        self.legend(out, centre_y, text, [self.min[1], self.max[1]]);
    }

    /// [`DepthShows::Bar`].
    fn bar(&self, out: &mut CapsMesh) {
        let (idle, pressed) = (self.look.idle, self.look.pressed);
        self.idle_key(&mut out.mesh);
        self.pressed_outline(&mut out.mesh);
        self.glow(&mut out.mesh);
        let space = self.is_space();
        let share = if space { BAR_WIDTH.1 } else { BAR_WIDTH.0 };
        let y = self.min[1] + self.height() * if space { BAR_Y.1 } else { BAR_Y.0 };
        let (min, max) = self.level(share * (self.max[0] - self.min[0]), y, BAR_TENTHS);
        out.mesh.plate(min, max, 0.0, straight(BAR_TRACK));
        let key = straight(pressed.key);
        if self.depth > 0.0 && key[3] > 0 {
            let right = lerp(min[0], max[0], self.depth);
            out.mesh.plate(min, [right, max[1]], 0.0, key);
        }
        if !space || self.percent.is_some() {
            let text = mix_rgba(idle.text, pressed.text, self.press, 1.0);
            let centre_y = self.min[1] + BAR_LABEL_Y * self.height();
            self.legend(out, centre_y, text, [self.min[1], self.max[1]]);
        }
    }
}

/// The backdrop plate of a part of `size` under `look`, drawn into `mesh` in its colour.
fn backdrop(mesh: &mut Mesh, look: &KeysLook, size: [f32; 2], scale: f32) -> Option<Plate> {
    if look.backdrop == KeysBackdrop::None {
        return None;
    }
    let px = |tenths: u8| f32::from(tenths) / 10.0 * scale;
    let pad = px(look.plate_padding);
    let plate = Plate {
        min: [-pad; 2],
        max: [size[0] + pad, size[1] + pad],
        radius: px(look.plate_corners),
        blurred: look.backdrop == KeysBackdrop::Blurred,
    };
    let colour = straight(look.plate);
    if colour[3] > 0 {
        mesh.plate(plate.min, plate.max, plate.radius, colour);
    }
    Some(plate)
}

/// Turns the caps of `layout` in the states `states` (one per cap, in the layout's order) into
/// triangles and label boxes in `out`, for a part whose key unit is `key_px` pixels (module
/// doc). A cap without a state is at rest.
pub fn caps<'a>(
    out: &'a mut CapsMesh,
    layout: &Layout,
    states: &[CapState],
    look: &KeysLook,
    key_px: f32,
) -> &'a CapsMesh {
    out.mesh.clear();
    out.labels.clear();
    out.boxes.clear();
    let quarter = key_px / 4.0;
    let scale = key_px / f32::from(KeysLook::DESIGN_CAP_PX);
    out.size = [quarter * f32::from(layout.width), quarter * f32::from(layout.height)];
    out.backdrop = backdrop(&mut out.mesh, look, out.size, scale);
    let inset = f32::from(look.gap) / 10.0 * scale / 2.0;
    for (index, cap) in layout.caps.iter().enumerate() {
        let cell = cap.cell;
        let min = [f32::from(cell.x) * quarter + inset, f32::from(cell.y) * quarter + inset];
        let max = [
            f32::from(cell.x + u16::from(cell.w)) * quarter - inset,
            f32::from(cell.y + u16::from(cell.h)) * quarter - inset,
        ];
        out.boxes.push([min, max]);
        if max[0] <= min[0] || max[1] <= min[1] {
            continue;
        }
        let state = states.get(index);
        let depth = state.map_or(0.0, |state| state.depth.clamp(0.0, 1.0));
        let part_pressed = depth > PERCENT_RANGE.0 && depth < PERCENT_RANGE.1;
        let shows_percent = look.percent && part_pressed && state.is_some_and(|state| state.live);
        let pen = Pen {
            look,
            scale,
            key: key_px,
            index,
            cap,
            min,
            max,
            press: state.map_or(0.0, |state| state.press.clamp(0.0, 1.0)),
            depth,
            percent: shows_percent.then(|| whole_percent(depth)),
        };
        match look.depth {
            DepthShows::Fill => pen.fill(out),
            DepthShows::Edge => pen.edge(out),
            DepthShows::Bar => pen.bar(out),
        }
    }
    out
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
fn arrow(mesh: &mut Mesh, centre: [f32; 2], key: f32, points: f32, colour: [u8; 4]) {
    let (half, height) = (ARROW.0 * key, ARROW.1 * key);
    let [x, y] = centre;
    let (tip, base) = (y + points * height / 2.0, y - points * height / 2.0);
    mesh.wedge([[x - half, base], [x + half, base], [x, tip]], colour);
}
