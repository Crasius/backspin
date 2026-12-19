//! The keyboard on the picture: the caps of the frame on screen with how far each key is pressed
//! (`bsp_input::keys`, `bsp_input::mesh::caps`); how the user moves and sizes it is every part's
//! ([`part`]).
//!
//! - **What is drawn.** The caps the overlay shows ([`Drawn::arranged`]: the preset's, or the
//!   user's own caps), each at the user's own place or its key's home on the board, in the look's
//!   values, at the time the caller hands in: the plate behind the group first, then the caps, then
//!   each label, cut to the rows its box names (a label a fill line crosses is two boxes in two
//!   colours). A part-pressed key reads its percent where the look asks for it. Under reduced
//!   motion a press does not ramp.
//! - **A cap never moves.** A cap's box comes from the layout and the part's place alone
//!   ([`KeysShown`] hands the boxes to the walkthrough that holds them equal over a
//!   clip's frames).
//! - **Depth.** A clip with live press depth shows each key as far as it is pressed; one
//!   without shows every cap full or empty from the key track. While the typing guard holds the
//!   caps are idle.
//! - **Labels** are egui text in the look's face: Inter, or a face of this PC
//!   (`ui_theme::theme::fonts::system_face`; Inter where it is missing), centred on its capitals
//!   and drawn smaller where the cap is too narrow for it.
//! - **The Blurred backdrop** is drawn as its plate alone: smoothing the picture under it needs
//!   the frame's texture inside this paint, which the player does not hand out.
//! - **Cost.** The states, the mesh and the labels are built into
//!   buffers the part keeps, and only when what they are made from changes (`Key`).

use std::sync::{Arc, OnceLock};

use bsp_input::keys::{self, CapState, KeyNames, Layout};
use bsp_input::look::{self, KeysLook};
use bsp_input::mesh::{self, CapsMesh};
use bsp_model::clip::overlay::{Cap, CapKey, CapPlace, CapPreset, KeysPart};
use egui::epaint::{Vertex, WHITE_UV};
use egui::{
    Color32, FontFamily, FontId, Galley, Mesh, Pos2, Rect, Response, Shape, Ui, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::motion;

use crate::part::{self, Spec};
use crate::rules::{self, Extent};
use crate::{Ctx, Part, Source, Target};

/// The keyboard's id: one keyboard stop, and the walkthroughs find it.
pub const KEYS: &str = "overlay keyboard";
/// The optical centres kept, one per label size (a layout has a handful).
const CENTRES: usize = 32;

/// What the caps on screen were built from (module doc, Cost).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    at_ms: u32,
    look: KeysLook,
    /// The part's top left corner in points, one key unit in pixels and the pixels per point.
    place: [u32; 4],
    /// The span the states were read from; `None` while none covers the time.
    span: Option<u64>,
    is_still: bool,
    /// The arrangement's revision.
    layout: u64,
    /// The look's system face is there.
    has_face: bool,
    /// The palette the labels were laid out under: a theme switch loads the fonts again, and
    /// a galley laid out before reads from the old atlas.
    is_dark: bool,
}

/// One label as painted.
struct Label {
    galley: Arc<Galley>,
    at: Pos2,
    /// The rows it shows in.
    rows: (f32, f32),
    ink: Color32,
}

/// The keyboard as drawn: its arrangement, its buffers, and where it stood on the last frame.
#[derive(Default)]
pub struct Drawn {
    /// What the arrangement was made from.
    source: Option<(CapPreset, Option<Vec<Cap>>, Vec<CapPlace>)>,
    pub layout: Layout,
    revision: u64,
    pub cap_keys: Vec<CapKey>,
    states: Vec<CapState>,
    caps: CapsMesh,
    shape: Arc<Mesh>,
    labels: Vec<Label>,
    centres: Vec<(u32, f32)>,
    key: Option<Key>,
    pub rect: Option<Rect>,
    /// Each cap's box in points, in the layout's order.
    pub boxes: Vec<Rect>,
    pub builds: u64,
    /// The caps on screen hold the track: a span covered their time.
    pub is_traced: bool,
    is_live: bool,
    is_guarded: bool,
}

/// What a keyboard is painted from: the track, the look and the track time.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub source: Source<'a>,
    pub look: KeysLook,
    pub at_ms: u32,
}

/// "37%" for 37.
fn percent_text(percent: u8) -> &'static str {
    static TEXTS: OnceLock<Vec<String>> = OnceLock::new();
    let texts = TEXTS.get_or_init(|| (0..=100).map(|percent| format!("{percent}%")).collect());
    texts.get(usize::from(percent.min(100))).map_or("", String::as_str)
}

/// The family the labels of `look` are set in, and whether it is the look's system face.
fn face(ui: &Ui, look: &KeysLook) -> (FontFamily, bool) {
    let weight = look::label_weight(look.bold);
    let system = look::font_file(look.font, look.bold)
        .and_then(|file| fonts::system_face(ui.ctx(), file, weight));
    if let Some(family) = system {
        (family, true)
    } else {
        let weight = if look.bold { TextWeight::Bold } else { TextWeight::Medium };
        (fonts::family(weight), false)
    }
}

impl Drawn {
    /// Arranges the caps `part` shows, unless they are the ones arranged; `names` gives the
    /// keys their labels. The extent of the arrangement.
    pub fn arranged(&mut self, part: &KeysPart, names: &KeyNames) -> Extent {
        let is_same = self.source.as_ref().is_some_and(|(preset, caps, places)| {
            *preset == part.preset && *caps == part.caps && *places == part.places
        });
        if !is_same {
            self.source = Some((part.preset, part.caps.clone(), part.places.clone()));
            self.layout = keys::arrange(&part.shown(), &part.places, names);
            self.cap_keys.clear();
            self.cap_keys.extend(self.layout.caps.iter().map(|cap| cap.key));
            self.revision += 1;
        }
        Extent::keys(self.layout.width, self.layout.height)
    }

    /// Whether the arrangement holds a cap of the mouse.
    fn has_mouse_cap(&self) -> bool {
        self.cap_keys.iter().any(|key| matches!(key, CapKey::Mouse(_)))
    }

    /// Paints the keyboard of `scene` with its grid at `rect`, clipped to `clip`.
    pub fn paint(&mut self, ui: &Ui, scene: Scene<'_>, (rect, clip): (Rect, Rect)) {
        let Scene { source, look, at_ms } = scene;
        let per_point = ui.ctx().pixels_per_point().max(f32::EPSILON);
        let units = f32::from(self.layout.height.max(1)) / 4.0;
        let key_px = rect.height() / units * per_point;
        let (family, has_face) = face(ui, &look);
        let key = Key {
            at_ms,
            look,
            place: [rect.left(), rect.top(), key_px, per_point].map(f32::to_bits),
            span: source.span_at(at_ms).map(|_| source.spans),
            is_still: !motion::is_on(ui.ctx()),
            layout: self.revision,
            has_face,
            is_dark: ui.visuals().dark_mode,
        };
        self.build(ui, key, source, &family);
        self.rect = Some(rect);
        let painter = ui.painter_at(clip);
        painter.add(Shape::mesh(Arc::clone(&self.shape)));
        for label in &self.labels {
            let rows = Rect::from_x_y_ranges(clip.x_range(), label.rows.0..=label.rows.1);
            let painter = painter.with_clip_rect(rows.intersect(clip));
            painter.galley(label.at, Arc::clone(&label.galley), label.ink);
        }
    }

    /// Builds the caps for `key` unless they are the ones on screen.
    fn build(&mut self, ui: &Ui, key: Key, source: Source<'_>, family: &FontFamily) {
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.builds += 1;
        let [left, top, key_px, per_point] = key.place.map(f32::from_bits);
        let origin = pos2(left, top);
        let track = source.span_at(key.at_ms);
        self.is_traced = track.is_some();
        self.is_guarded = track.is_some_and(|track| keys::guarded(track, key.at_ms));
        match track {
            Some(track) => {
                let ramp = if key.is_still { 0 } else { look::RAMP_MS };
                keys::state(&mut self.states, track, &self.cap_keys, ramp, key.at_ms);
            }
            None => self.states.clear(),
        }
        self.is_live = self.states.iter().any(|state| state.live);
        mesh::caps(&mut self.caps, &self.layout, &self.states, &key.look, key_px);
        let at = |[x, y]: [f32; 2]| origin + vec2(x, y) / per_point;
        let shape = Arc::make_mut(&mut self.shape);
        shape.clear();
        shape.vertices.extend(self.caps.mesh.vertices.iter().map(|vertex| {
            let [red, green, blue, alpha] = vertex.colour;
            Vertex {
                pos: at(vertex.pos),
                uv: WHITE_UV,
                color: Color32::from_rgba_unmultiplied(red, green, blue, alpha),
            }
        }));
        shape.indices.extend_from_slice(&self.caps.mesh.indices);
        self.boxes.clear();
        self.boxes.extend(
            self.caps.boxes.iter().map(|[min, max]| Rect::from_min_max(at(*min), at(*max))),
        );
        self.labels.clear();
        for label in &self.caps.labels {
            let words = match label.percent {
                Some(percent) => percent_text(percent),
                None => self.layout.caps.get(label.cap).map_or("", |cap| cap.label.as_str()),
            };
            if words.is_empty() {
                continue;
            }
            let [red, green, blue, alpha] = label.colour;
            let ink = Color32::from_rgba_unmultiplied(red, green, blue, alpha);
            let mut font = FontId::new(label.text_px / per_point, family.clone());
            let mut galley = text::line(ui, words, font.clone(), ink, f32::INFINITY);
            let room = label.max_width / per_point;
            if galley.size().x > room && room > 0.0 {
                font.size *= room / galley.size().x;
                galley = text::line(ui, words, font.clone(), ink, f32::INFINITY);
            }
            let centre = at(label.centre);
            let middle = optical(&mut self.centres, ui, &font);
            self.labels.push(Label {
                at: pos2(centre.x - galley.size().x / 2.0, centre.y - middle),
                galley,
                rows: (at([0.0, label.clip_y[0]]).y, at([0.0, label.clip_y[1]]).y),
                ink,
            });
        }
    }

    /// The keyboard on the last frame drawn, for the walkthroughs.
    pub fn shown(&self) -> KeysShown {
        let caps =
            self.layout.caps.iter().zip(&self.boxes).enumerate().map(|(index, (cap, rect))| {
                let state = self.states.get(index).copied().unwrap_or(CapState::SETTLED);
                CapShown {
                    key: cap.key,
                    rect: *rect,
                    label: cap.label.clone(),
                    is_down: state.down,
                    depth: state.depth,
                }
            });
        KeysShown {
            rect: self.rect,
            caps: if self.rect.is_some() { caps.collect() } else { Vec::new() },
            is_live: self.is_live,
            is_guarded: self.is_guarded,
            builds: self.builds,
        }
    }
}

/// The height, from a row's top, of the centre of `font`'s capitals, kept per size.
fn optical(centres: &mut Vec<(u32, f32)>, ui: &Ui, font: &FontId) -> f32 {
    let size = font.size.to_bits();
    if let Some((_, centre)) = centres.iter().find(|(known, _)| *known == size) {
        return *centre;
    }
    let centre = fonts::optical_center(ui.painter(), font);
    if centres.len() >= CENTRES {
        centres.clear();
    }
    centres.push((size, centre));
    centre
}

/// The keyboard on the last frame drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeysShown {
    /// Where the caps' grid stood, when it was drawn.
    pub rect: Option<Rect>,
    /// Each cap in the layout's order: what it shows, its box, what it reads, whether the game
    /// had the key and how far it was pressed.
    pub caps: Vec<CapShown>,
    /// The track's press depth is live at that time.
    pub is_live: bool,
    /// The typing guard holds at that time.
    pub is_guarded: bool,
    /// How often the keyboard's mesh was built since the part was made.
    pub builds: u64,
}

/// One cap of [`KeysShown`].
#[derive(Clone, Debug, PartialEq)]
pub struct CapShown {
    pub key: CapKey,
    pub rect: Rect,
    pub label: String,
    pub is_down: bool,
    pub depth: f32,
}

/// The keyboard as the user handles it ([`part`]), with the extent of its arrangement.
const fn spec(extent: Extent) -> Spec {
    Spec {
        part: Part::Keys,
        id: KEYS,
        handle: "overlay keyboard handle",
        name: "Keyboard overlay. The arrows move it, Shift and the arrows size it.",
        handle_name: "Size the keyboard overlay",
        extent,
    }
}

/// Arranges the caps the overlay shows; their extent, when the track is read and holds what
/// the caps show (its keys, or the mouse for a cap of the mouse).
pub fn arrange_shown<T: Target>(ctx: &mut Ctx<'_, T>) -> Option<Extent> {
    let source = ctx.source?;
    let keys = &mut ctx.edit.keys;
    let extent = keys.arranged(&ctx.target.overlay().keys, &source.overview.names);
    let overview = source.overview;
    (overview.has_keys || (overview.has_mouse && keys.has_mouse_cap())).then_some(extent)
}

/// The keyboard on `picture`, handled by the user when `is_live` (module doc; [`part`]); the part's
/// response when it was handled. Inside the keys the canvas draws it itself (`crate::canvas`).
pub fn show<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    picture: Rect,
    is_live: bool,
) -> Option<Response> {
    ctx.edit.keys.rect = None;
    let extent = arrange_shown(ctx)?;
    let source = ctx.source?;
    let keys = &ctx.target.overlay().keys;
    let (mut place, look) = (keys.place, keys.style.look());
    let mut response = None;
    if is_live {
        let (moved, pressed) = part::interact(ui, ctx, &spec(extent), place, picture);
        (place, response) = (moved, Some(pressed));
    }
    let rect = rules::part_rect(place, extent, picture);
    let scene = Scene { source, look, at_ms: ctx.at_ms };
    ctx.edit.keys.paint(ui, scene, (rect, picture));
    response
}
