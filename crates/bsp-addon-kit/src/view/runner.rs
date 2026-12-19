//! The view runner: an egui context without a window. A frame-in goes in, the view's code draws
//! each anchor, and the tessellated pass comes out as a paint list.
//!
//! - **Anchors.** Every anchor of the frame-in gets a child `Ui` at the anchor's rectangle in
//!   window coordinates, clipped to that rectangle, so pointer positions need no mapping.
//!   After the pass a mesh belongs to the anchor whose rectangle holds the mesh's clip
//!   rectangle and is written in that anchor's own coordinates; a mesh no anchor holds (a
//!   dropdown's list, a tooltip) goes to the floating group in window coordinates, and its
//!   bounds are one of the list's own rectangles.
//! - **Input** is every event of the frame-in above the number handled last
//!   (`bsp_addon::frame`, Input is sent until it is answered). The program has no clipboard of
//!   the user's: a paste comes with its text, Copy and Cut come as egui's keys `Copy` and
//!   `Cut` and go to egui as its clipboard events, and the text the pass copied goes back in the
//!   list for the app to put on the clipboard.
//! - **Textures.** The context's texture changes (its font atlas) are kept and written into
//!   every list until a frame-in says the app holds a list that had them.
//! - **Focus.** Tab on the view's last widget leaves egui without a focused widget for one
//!   pass; the list of that pass says the focus left, and the app moves on. A frame-in
//!   without the focus flag takes the focus from whatever widget holds it.
//!
//! - **The look.** Every pass takes the app's theme and reduced-motion setting from the
//!   frame-in and writes the caption facts of a view: no caption (`ui_theme::caption`). Both
//!   setters ask egui for a repaint only on a change: a pass that asks for one says
//!   `Next::Now`, so a look that asked every pass kept the app sending a frame-in in every frame.
//!
//! The runner knows no section and no thread, so the same code is an in-memory view in a test
//! ([`super::thread`] adds both for an add-on's program).

use bsp_addon::frame::{self as wire_frame, Anchor, FrameIn};
use bsp_addon::paint::{self, FLOATING, Head, Next, Texture};
use bsp_addon::wire::Short;
use bsp_model::settings::Theme;
use egui::epaint::{ClippedPrimitive, ImageDelta, Primitive};
use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, TextureId, Vec2};
use ui_theme::caption::{self, Caption};
use ui_theme::theme::{self, motion};

/// How far a clip rectangle may reach out of its anchor and still belong to it, in points.
const SLACK: f32 = 0.5;

/// A texture change not yet known to be with the app.
struct Change {
    serial: u64,
    id: u64,
    /// `None`: the texture is freed.
    delta: Option<ImageDelta>,
}

/// An egui context without a window that turns frame-ins into paint lists (module doc).
pub struct Runner {
    ctx: Context,
    anchors: Vec<Anchor>,
    handled: u64,
    serial: u64,
    changes: Vec<Change>,
    /// Scratch: the group of each primitive of the pass (an index into `anchors`, or none).
    groups: Vec<Option<usize>>,
    own: Vec<wire_frame::Rect>,
    wanted: Vec<[f32; 2]>,
}

fn modifiers(bits: u8) -> Modifiers {
    Modifiers {
        alt: bits & wire_frame::ALT != 0,
        ctrl: bits & wire_frame::CTRL != 0,
        shift: bits & wire_frame::SHIFT != 0,
        mac_cmd: false,
        command: bits & wire_frame::CTRL != 0,
    }
}

fn rect_of(rect: wire_frame::Rect) -> Rect {
    Rect::from_min_max(Pos2::new(rect[0], rect[1]), Pos2::new(rect[2], rect[3]))
}

fn event_of(event: &wire_frame::Event<'_>, held: &mut Modifiers) -> Option<Event> {
    Some(match *event {
        wire_frame::Event::Moved { at } => Event::PointerMoved(at.into()),
        wire_frame::Event::Button { at, button, pressed, modifiers: bits } => {
            *held = modifiers(bits);
            let button = match button {
                0 => PointerButton::Primary,
                1 => PointerButton::Secondary,
                _ => PointerButton::Middle,
            };
            Event::PointerButton { pos: at.into(), button, pressed, modifiers: *held }
        }
        wire_frame::Event::Gone => Event::PointerGone,
        wire_frame::Event::Wheel { delta, modifiers: bits } => Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: delta.into(),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: modifiers(bits),
        },
        wire_frame::Event::Key { name, pressed, repeat, modifiers: bits } => {
            *held = modifiers(bits);
            // The clipboard commands come as egui's keys `Copy` and `Cut` (module doc, Input).
            match Key::from_name(name)? {
                Key::Copy if pressed => Event::Copy,
                Key::Cut if pressed => Event::Cut,
                key => Event::Key { key, physical_key: None, pressed, repeat, modifiers: *held },
            }
        }
        wire_frame::Event::Text(text) => Event::Text(text.to_owned()),
        wire_frame::Event::Paste(text) => Event::Paste(text.to_owned()),
        wire_frame::Event::Focus { forward } => {
            *held = Modifiers { shift: !forward, ..Modifiers::NONE };
            let key = Key::Tab;
            Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: *held }
        }
    })
}

fn next_of(output: &egui::FullOutput) -> Next {
    let root = output.viewport_output.get(&egui::ViewportId::ROOT);
    match root.map_or(f32::MAX, |viewport| viewport.repaint_delay.as_secs_f32()) {
        0.0 => Next::Now,
        seconds if seconds < 3600.0 => Next::After(seconds),
        _ => Next::Input,
    }
}

/// A cursor's place in egui's list of them; the app reads it back from the same list.
fn cursor_of(icon: egui::CursorIcon) -> u8 {
    let at = egui::CursorIcon::ALL.iter().position(|known| *known == icon);
    at.and_then(|at| u8::try_from(at).ok()).unwrap_or(0)
}

impl Runner {
    /// A runner on `ctx`, which the caller dressed (theme, fonts, widgets) as the app's.
    pub fn new(ctx: Context) -> Self {
        Self {
            ctx,
            anchors: Vec::new(),
            handled: 0,
            serial: 0,
            changes: Vec::new(),
            groups: Vec::new(),
            own: Vec::new(),
            wanted: Vec::new(),
        }
    }

    /// One pass: reads `frame_in`, lets `draw` fill each anchor and writes the paint list into
    /// `out`. Returns the list's length; `Err` for a frame-in that is none or a list that does
    /// not fit `out`.
    pub fn run(
        &mut self,
        frame_in: &[u8],
        out: &mut [u8],
        draw: &mut dyn FnMut(&mut egui::Ui, &Anchor),
    ) -> Result<usize, Short> {
        let parsed = FrameIn::parse(frame_in)?;
        let frame = parsed.head;
        let (handled, mut events, mut held, mut tabbed) =
            (self.handled, Vec::new(), Modifiers::NONE, false);
        self.anchors.clear();
        let anchors = &mut self.anchors;
        parsed.read(
            |anchor| anchors.push(anchor),
            |number, event| {
                if number > handled
                    && let Some(event) = event_of(&event, &mut held)
                {
                    tabbed |= matches!(event, Event::Key { key: Key::Tab, pressed: true, .. });
                    events.push(event);
                }
            },
        )?;
        self.handled = frame.number;
        self.changes.retain(|change| change.serial > frame.holds);

        let had_focus = self.ctx.memory(egui::Memory::focused).is_some();
        let size = Vec2::new(frame.size[0], frame.size[1]);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(frame.time),
            predicted_dt: frame.step,
            events,
            focused: true,
            ..RawInput::default()
        };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point =
            Some(frame.pixels_per_point);
        self.ctx.set_pixels_per_point(frame.pixels_per_point);
        let light = frame.flags & wire_frame::LIGHT != 0;
        theme::activate(&self.ctx, if light { Theme::Light } else { Theme::Dark });
        motion::set_reduced(&self.ctx, frame.flags & wire_frame::REDUCED_MOTION != 0);
        caption::write(&self.ctx, Caption::default());
        let (anchors, wanted) = (&self.anchors, &mut self.wanted);
        wanted.clear();
        let output = self.ctx.run_ui(input, |ui| {
            for anchor in anchors {
                let rect = rect_of(anchor.rect);
                let builder = egui::UiBuilder::new().id_salt(anchor.id).max_rect(rect);
                let mut child = ui.new_child(builder);
                child.set_clip_rect(rect);
                draw(&mut child, anchor);
                wanted.push(child.min_rect().size().into());
            }
        });

        let focused = self.ctx.memory(egui::Memory::focused);
        let mut flags = 0;
        if tabbed && had_focus && focused.is_none() {
            flags |= if held.shift { paint::FOCUS_LEFT_BACK } else { paint::FOCUS_LEFT_FORWARD };
        }
        if frame.flags & wire_frame::FOCUSED == 0
            && let Some(id) = focused
        {
            self.ctx.memory_mut(|memory| memory.surrender_focus(id));
        } else if self.ctx.egui_wants_keyboard_input() {
            flags |= paint::WANTS_KEYBOARD;
        }

        self.serial += 1;
        let serial = self.serial;
        let next = next_of(&output);
        self.keep(serial, output.textures_delta);
        let list = Head {
            serial,
            answers: frame.number,
            next,
            cursor: cursor_of(output.platform_output.cursor_icon),
            flags,
        };
        let copied = output.platform_output.commands.iter().find_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.as_str()),
            _ => None,
        });
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.write(out, &list, &primitives, copied.unwrap_or(""))
    }

    /// Keeps the pass's texture changes until the app holds them (module doc, Textures).
    fn keep(&mut self, serial: u64, mut textures: egui::TexturesDelta) {
        let managed = |id: TextureId| match id {
            TextureId::Managed(id) => Some(id),
            TextureId::User(_) => None,
        };
        for (id, deltas) in std::mem::take(&mut textures.set) {
            let Some(id) = managed(id) else { continue };
            self.changes.extend(deltas.into_iter().map(|d| Change { serial, id, delta: Some(d) }));
        }
        for id in std::mem::take(&mut textures.free) {
            self.changes.extend(managed(id).map(|id| Change { serial, id, delta: None }));
        }
    }

    /// Sorts the pass's meshes into their groups (module doc, Anchors).
    fn sort(&mut self, primitives: &[ClippedPrimitive]) {
        self.groups.clear();
        self.own.clear();
        for primitive in primitives {
            let clip = primitive.clip_rect;
            let holds = |anchor: &Anchor| rect_of(anchor.rect).expand(SLACK).contains_rect(clip);
            let group = self.anchors.iter().position(holds);
            if let (None, Primitive::Mesh(mesh)) = (group, &primitive.primitive) {
                let bounds = mesh.calc_bounds().intersect(clip);
                if bounds.is_positive() && self.own.len() < paint::MAX_OWN {
                    self.own.push([bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]);
                }
            }
            self.groups.push(group);
        }
    }

    fn write(
        &mut self,
        out: &mut [u8],
        head: &Head,
        primitives: &[ClippedPrimitive],
        copied: &str,
    ) -> Result<usize, Short> {
        self.sort(primitives);
        let mut list = paint::Writer::new(out, head, &self.own)?;
        let mut rgba = Vec::new();
        for change in &self.changes {
            let (kind, at, size) = match &change.delta {
                None => (Texture::FREE, [0; 2], [0; 2]),
                Some(delta) => {
                    let egui::ImageData::Color(image) = &delta.image;
                    rgba.clear();
                    rgba.extend(image.pixels.iter().flat_map(egui::Color32::to_array));
                    let pixels = |n: usize| u32::try_from(n).map_err(|_| Short);
                    let size = [pixels(image.size[0])?, pixels(image.size[1])?];
                    match delta.pos {
                        None => (Texture::WHOLE, [0; 2], size),
                        Some(at) => (Texture::PART, [pixels(at[0])?, pixels(at[1])?], size),
                    }
                }
            };
            let rgba = if change.delta.is_some() { rgba.as_slice() } else { &[] };
            list.texture(&Texture { serial: change.serial, id: change.id, kind, at, size, rgba })?;
        }
        list.groups()?;
        let groups = (0..self.anchors.len()).map(Some).chain([None]);
        for group in groups {
            let (id, origin, wanted) = match group {
                Some(at) => {
                    let anchor = &self.anchors[at];
                    (anchor.id, Vec2::new(anchor.rect[0], anchor.rect[1]), self.wanted[at])
                }
                None => (FLOATING, Vec2::ZERO, [0.0; 2]),
            };
            list.group(id, wanted)?;
            for (primitive, _) in primitives.iter().zip(&self.groups).filter(|(_, g)| **g == group)
            {
                let Primitive::Mesh(mesh) = &primitive.primitive else { continue };
                let Some(texture) = (match mesh.texture_id {
                    TextureId::Managed(id) => Some(id),
                    TextureId::User(_) => None,
                }) else {
                    continue;
                };
                let clip = primitive.clip_rect.translate(-origin);
                let clip = [clip.min.x, clip.min.y, clip.max.x, clip.max.y];
                let bytes = list.mesh(clip, texture, mesh.vertices.len(), mesh.indices.len())?;
                let (vertices, indices) = bytes.split_at_mut(mesh.vertices.len() * paint::VERTEX);
                for (slot, vertex) in
                    vertices.as_chunks_mut::<{ paint::VERTEX }>().0.iter_mut().zip(&mesh.vertices)
                {
                    let pos = vertex.pos - origin;
                    slot[..4].copy_from_slice(&pos.x.to_le_bytes());
                    slot[4..8].copy_from_slice(&pos.y.to_le_bytes());
                    slot[8..12].copy_from_slice(&vertex.uv.x.to_le_bytes());
                    slot[12..16].copy_from_slice(&vertex.uv.y.to_le_bytes());
                    slot[16..].copy_from_slice(&vertex.color.to_array());
                }
                for (slot, index) in indices.as_chunks_mut::<4>().0.iter_mut().zip(&mesh.indices) {
                    slot.copy_from_slice(&index.to_le_bytes());
                }
            }
        }
        list.finish(copied)
    }
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
