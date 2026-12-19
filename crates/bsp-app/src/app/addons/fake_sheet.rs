//! A stand-in sheet view for the walkthroughs: a small egui runner, as an add-on's program has
//! one (`bsp_addon_kit::view`, which the base may not link), that draws a form like a sharing
//! add-on's upload sheet with the app's own widgets and answers each frame-in through the real
//! section. It keeps the `Focus` events it heard and what its fields hold ([`Seen`]), so a test
//! sees the keyboard and the text arrive. Its words say what it is: a stand-in, not the add-on's
//! sheet, whose own look is the add-on's shots. It serves an add-on's page as well.
//!
//! As the kit's runner does (`bsp_addon_kit::view`, Input and The look), it hands the frame-in's
//! events to egui (Copy and Cut come as keys of those names), takes the look of each frame-in
//! and asks for its next frame from its own egui pass, so a test of the app sees the input and
//! the frames a real view would. Copied text is where it differs from the kit's runner.
//!
//! **Copied text is kept until the app holds it; the kit's runner does not keep it.** The app takes
//! only the newest list (`view::Transport::take`), and a frame-in follows in every frame of the app
//! while an event is unanswered, so the list with the copied text is often followed by another
//! before the app's next frame looks, and the text would go with the list nobody took. The stand-in
//! therefore puts the text into every list from the pass that copied it until a frame-in says the
//! app holds one of them (`bsp_addon::frame::Head::holds`), as it does with a texture change; the
//! app puts the same text on the clipboard again when two such lists reach it. The kit's runner
//! (`bsp_addon_kit::view::runner`) writes the text into the one list of the pass that copied it. A
//! walkthrough that copies through the stand-in therefore proves the app's half (a list's text
//! reaches the clipboard) and says nothing of whether a real add-on's copied text survives a list
//! the app never took: that is not shown until the runner keeps the text the same way and has its
//! own test.

use std::sync::{Arc, Mutex};

use bsp_addon::frame::{self, Anchor, FrameIn};
use bsp_addon::paint::{self, FLOATING, Next, Texture, Writer};
use bsp_model::settings::Theme;
use egui::epaint::Primitive;
use egui::{Context, ImageData, RawInput, Rect, RichText, TextureId, Vec2, pos2, vec2};
use ui_theme::theme::{self, icons, motion, tokens::TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::field::{secret_field, text_field};
use ui_widgets::layout::panel::card;

use super::view::platform::Attached;

/// What the stand-in heard and holds.
#[derive(Debug, Default)]
pub struct Seen {
    /// The `Focus` events, forward or not.
    pub focus: Vec<bool>,
    /// The title field's text and the masked key field's.
    pub title: String,
    pub key: String,
    /// The last frame-in said the view holds the keyboard.
    pub keyboard: bool,
    /// The widget of the stand-in's own egui that held the focus after its last pass.
    pub field: Option<egui::Id>,
}

/// The stand-in's [`Seen`], shared with the test.
pub type Heard = Arc<Mutex<Seen>>;

/// How long the stand-in waits for a frame-in before it takes the test as over: longer than a
/// shot takes to render, so a theme switch after one is still answered (our own).
const IDLE_MS: u32 = 30_000;

/// The stand-in on a thread of its own against the section `token`, until no frame-in came for
/// [`IDLE_MS`] (the test is over); what it hears goes to `heard`.
pub fn serve(token: String, heard: Heard) {
    std::thread::spawn(move || {
        let attached = Attached::open(&token).unwrap();
        let mut runner = StandIn::default();
        let (mut frame, mut last, mut out) = (Vec::new(), 0, vec![0; 8 << 20]);
        while let Some(number) = attached.next_frame(last, IDLE_MS, &mut frame) {
            last = number;
            if let Some(len) = runner.answer(&frame, &mut out, &heard) {
                attached.put(runner.serial, &out[..len]);
            }
        }
    });
}

#[derive(Default)]
struct StandIn {
    ctx: Option<Context>,
    serial: u64,
    /// Texture changes not yet known to be with the app: serial, id, change.
    changes: Vec<(u64, u64, Option<egui::epaint::ImageDelta>)>,
    title: String,
    key: String,
    /// The text a pass copied and its list's serial, until the app holds that list (module
    /// doc, Copied text is kept until the app holds it).
    copied: Option<(u64, String)>,
    /// The frame-in whose events were taken last: an event comes again until it is answered.
    handled: u64,
}

impl StandIn {
    fn answer(&mut self, bytes: &[u8], out: &mut [u8], heard: &Heard) -> Option<usize> {
        let parsed = FrameIn::parse(bytes).ok()?;
        let frame_head = parsed.head;
        let (mut anchors, mut events): (Vec<Anchor>, _) = (Vec::new(), Vec::new());
        parsed
            .read(
                |anchor| anchors.push(anchor),
                |number, event| {
                    if number <= self.handled {
                        return;
                    }
                    if let frame::Event::Focus { forward } = event {
                        heard.lock().unwrap().focus.push(forward);
                    }
                    events.extend(event_of(&event));
                },
            )
            .ok()?;
        self.handled = frame_head.number;
        let ctx = self.ctx.get_or_insert_with(|| {
            let ctx = Context::default();
            theme::install(&ctx, Theme::Dark, true);
            ui_widgets::install(&ctx);
            ctx
        });
        let light = frame_head.flags & frame::LIGHT != 0;
        theme::activate(ctx, if light { Theme::Light } else { Theme::Dark });
        motion::set_reduced(ctx, frame_head.flags & frame::REDUCED_MOTION != 0);
        self.changes.retain(|(serial, ..)| *serial > frame_head.holds);
        self.copied.take_if(|(serial, _)| *serial <= frame_head.holds);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), frame_head.size.into())),
            time: Some(frame_head.time),
            events,
            focused: true,
            ..RawInput::default()
        };
        let fields = (&mut self.title, &mut self.key);
        let mut wanted = Vec2::ZERO;
        let anchor = *anchors.first()?;
        let rect = Rect::from_min_max(
            pos2(anchor.rect[0], anchor.rect[1]),
            pos2(anchor.rect[2], anchor.rect[3]),
        );
        let mut output = ctx.run_ui(input, |ui| {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            child.set_clip_rect(rect);
            form(&mut child, (&mut *fields.0, &mut *fields.1));
            wanted = child.min_rect().size();
        });
        // A frame-in without the keyboard takes it from the field that holds it.
        if frame_head.flags & frame::FOCUSED == 0
            && let Some(id) = ctx.memory(egui::Memory::focused)
        {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
        self.serial += 1;
        for (id, deltas) in std::mem::take(&mut output.textures_delta.set) {
            if let TextureId::Managed(id) = id {
                self.changes.extend(deltas.into_iter().map(|delta| (self.serial, id, Some(delta))));
            }
        }
        let root = output.viewport_output.get(&egui::ViewportId::ROOT);
        let next = match root.map(|viewport| viewport.repaint_delay.as_secs_f32()) {
            Some(0.0) => Next::Now,
            Some(seconds) if seconds < 3600.0 => Next::After(seconds),
            _ => Next::Input,
        };
        {
            let mut seen = heard.lock().unwrap();
            seen.title.clone_from(&self.title);
            seen.key.clone_from(&self.key);
            seen.keyboard = frame_head.flags & frame::FOCUSED != 0;
            seen.field = ctx.memory(egui::Memory::focused);
        }
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        self.keep_copied(&output.platform_output.commands);
        let answer = (frame_head.number, anchor.id, rect, wanted, next);
        self.write(out, answer, &primitives)
    }

    /// Keeps the text the pass of this serial copied, for its list and the ones after it
    /// (module doc, Copied text is kept until the app holds it).
    fn keep_copied(&mut self, commands: &[egui::OutputCommand]) {
        let text = commands.iter().find_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        });
        if let Some(text) = text {
            self.copied = Some((self.serial, text));
        }
    }

    /// The list of the pass: its texture changes, then its meshes in the anchor's group, then
    /// the copied text it still keeps.
    fn write(
        &self,
        out: &mut [u8],
        (answers, anchor, rect, wanted, next): (u64, u64, Rect, Vec2, Next),
        primitives: &[egui::epaint::ClippedPrimitive],
    ) -> Option<usize> {
        let list_head = paint::Head { serial: self.serial, answers, next, cursor: 0, flags: 0 };
        let mut list = Writer::new(out, &list_head, &[]).ok()?;
        let mut rgba = Vec::new();
        for (serial, id, delta) in &self.changes {
            let Some(delta) = delta else { continue };
            let ImageData::Color(image) = &delta.image;
            rgba.clear();
            rgba.extend(image.pixels.iter().flat_map(egui::Color32::to_array));
            let size = [u32::try_from(image.size[0]).ok()?, u32::try_from(image.size[1]).ok()?];
            let (kind, at) = match delta.pos {
                None => (Texture::WHOLE, [0, 0]),
                Some(at) => {
                    (Texture::PART, [u32::try_from(at[0]).ok()?, u32::try_from(at[1]).ok()?])
                }
            };
            let texture = Texture { serial: *serial, id: *id, kind, at, size, rgba: &rgba };
            list.texture(&texture).ok()?;
        }
        list.groups().ok()?;
        list.group(anchor, wanted.into()).ok()?;
        let origin = rect.min.to_vec2();
        for primitive in primitives {
            let Primitive::Mesh(mesh) = &primitive.primitive else { continue };
            let TextureId::Managed(texture) = mesh.texture_id else { continue };
            let clip = primitive.clip_rect.intersect(rect).translate(-origin);
            if !clip.is_positive() {
                continue;
            }
            let clip = [clip.min.x, clip.min.y, clip.max.x, clip.max.y];
            let bytes = list.mesh(clip, texture, mesh.vertices.len(), mesh.indices.len()).ok()?;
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
        list.group(FLOATING, [0.0, 0.0]).ok()?;
        list.finish(self.copied.as_ref().map_or("", |(_, text)| text.as_str())).ok()
    }
}

/// The stand-in's form: a heading, two fields and the two buttons, as the upload sheet lays
/// them out, its height its content's.
fn form(ui: &mut egui::Ui, (title, key): (&mut String, &mut String)) {
    let palette = theme::palette(ui.ctx());
    egui::Frame::new().inner_margin(24).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let heading = RichText::new("Upload a copy (stand-in)").font(TypeRole::Lead.font());
        ui.label(heading.color(palette.text_primary));
        ui.add_space(16.0);
        card(ui, None, |ui, rows| {
            rows.setting(ui, ("Title", None), |ui| {
                text_field(ui, title, ("The video's title", "Title"), vec2(300.0, 32.0))
            });
            rows.setting(ui, ("Secret key", None), |ui| {
                secret_field(ui, key, ("The key", "Secret key"), vec2(300.0, 32.0))
            });
            rows.setting(ui, ("Upload this clip", None), |ui| {
                Button::primary("Upload").with_icon(icons::EXPORT).show(ui);
                Button::secondary("Cancel").show(ui);
            });
        });
    });
}

/// A frame-in's event as egui's (module doc).
fn event_of(event: &frame::Event<'_>) -> Option<egui::Event> {
    let modifiers = |bits: u8| egui::Modifiers {
        alt: bits & frame::ALT != 0,
        ctrl: bits & frame::CTRL != 0,
        shift: bits & frame::SHIFT != 0,
        mac_cmd: false,
        command: bits & frame::CTRL != 0,
    };
    Some(match *event {
        frame::Event::Moved { at } => egui::Event::PointerMoved(at.into()),
        frame::Event::Button { at, button, pressed, modifiers: bits } => {
            let button = if button == 0 {
                egui::PointerButton::Primary
            } else {
                egui::PointerButton::Secondary
            };
            egui::Event::PointerButton {
                pos: at.into(),
                button,
                pressed,
                modifiers: modifiers(bits),
            }
        }
        frame::Event::Gone => egui::Event::PointerGone,
        frame::Event::Wheel { .. } => return None,
        frame::Event::Key { name, pressed, repeat, modifiers: bits } => {
            match egui::Key::from_name(name)? {
                egui::Key::Copy if pressed => egui::Event::Copy,
                egui::Key::Cut if pressed => egui::Event::Cut,
                key => {
                    let modifiers = modifiers(bits);
                    egui::Event::Key { key, physical_key: None, pressed, repeat, modifiers }
                }
            }
        }
        frame::Event::Text(text) => egui::Event::Text(text.to_owned()),
        frame::Event::Paste(text) => egui::Event::Paste(text.to_owned()),
        frame::Event::Focus { forward } => egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: modifiers(if forward { 0 } else { frame::SHIFT }),
        },
    })
}
