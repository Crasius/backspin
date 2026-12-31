//! What the window shows ([`Page`]): the app, egui, and on the way between them and the window its
//! input and facts in, its commands out. It neither knows what paints nor when.
//!
//! - **A pass** is one of two. [`Page::draw`] runs the app's logic and its page. [`Page::tick`] runs
//!   the logic alone, when nothing can be drawn; egui keeps its state for the next drawn pass.
//! - **Input that arrives while nobody sees the window** is not kept for later: a key pressed or a file
//!   dropped then would act when the window comes back. What lets go is ([`lets_go`]): without it a
//!   button or key would stay pressed for egui. A window in sight whose frame is late keeps all of it
//!   ([`Unseen`]) for that frame.
//! - **The window's facts** (place, size, focus, maximized) cost a dozen system calls, so they are read
//!   only for a pass after an event that may have changed them, or on another scale.
//! - **A window that moves** looks as before, so the desktop shows its last frame at the new place and egui
//!   asks for none. The app keeps the place, though, and hears of it with a frame: one is due a moment
//!   later ([`MOVED`]), so a window under the hand is drawn a few times a second and not for each step.
//! - **Pictures.** egui names a picture once, when it is made. One that never reached a device, or was
//!   lost with it, is therefore gone until its owner makes it again: [`Page::forget`] lets go of the
//!   app's ([`App::forget_pictures`]), and [`Page::start_over`] also has egui build its font atlas anew.
//!   egui does that when the largest side a picture may have changes, so the side alternates by one
//!   texel: once before a frame and not twice, which would leave it as it was.

use std::time::Duration;

use egui::epaint::Primitive;
use egui::{Context, RawInput, ViewportCommand, ViewportEvent, ViewportId, ViewportInfo};
use egui_winit::{ActionRequested, accesskit_winit};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use super::screen::CardInfo;
use crate::films;
use crate::{App, Frame};

/// How long after a move of the window the app hears of its place at the latest.
const MOVED: Duration = Duration::from_millis(250);

pub(crate) struct Page {
    app: Box<dyn App>,
    ctx: Context,
    state: egui_winit::State,
    info: ViewportInfo,
    /// The scale `info` was read on; none when something else may have changed since.
    read_at: Option<f32>,
    /// What passes that drew nothing leave for the next one that does.
    left: RawInput,
    /// How often the font atlas started over.
    starts: usize,
    is_closing: bool,
    /// The app asked for a drawn pass although nobody sees the window.
    is_wanted: bool,
}

/// What a drawn pass gives the painter.
pub(crate) struct Drawn {
    pub(crate) jobs: Vec<egui::ClippedPrimitive>,
    pub(crate) pictures: egui::TexturesDelta,
    pub(crate) pixels_per_point: f32,
}

impl Drawn {
    /// Whether a part of it moves by itself (`crate::films`).
    pub(crate) fn moves(&self) -> bool {
        self.jobs.iter().any(|job| match &job.primitive {
            Primitive::Mesh(_) | Primitive::Clear(_) => false,
            Primitive::Callback(call) => films::moves(call),
        })
    }
}

impl Drop for Drawn {
    fn drop(&mut self) {
        // egui complains of pictures nobody took; those of a frame that failed are lost with the
        // device, and the page starts over.
        self.pictures.clear();
    }
}

/// What the app gets to know with a drawn pass besides its window.
#[derive(Clone, Copy)]
pub(crate) struct Facts<'a> {
    /// The window's size in pixels.
    pub(crate) size: [u32; 2],
    pub(crate) cpu: Option<Duration>,
    pub(crate) card: Option<&'a CardInfo>,
    /// The largest side of a picture the card takes.
    pub(crate) largest: usize,
}

/// Why a pass draws nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unseen {
    /// Nobody sees the window.
    Minimized,
    /// The desktop takes no frame at the moment.
    Late,
}

impl Page {
    pub(crate) fn new(app: Box<dyn App>, state: egui_winit::State) -> Self {
        Self {
            app,
            ctx: state.egui_ctx().clone(),
            state,
            info: ViewportInfo::default(),
            read_at: None,
            left: RawInput::default(),
            starts: 0,
            is_closing: false,
            is_wanted: false,
        }
    }

    /// Whether the app let the window close.
    pub(crate) fn is_closing(&self) -> bool {
        self.is_closing
    }

    /// Whether the app wants a drawn pass although nobody sees the window.
    pub(crate) fn is_wanted(&self) -> bool {
        self.is_wanted
    }

    /// [`App::is_whole`].
    pub(crate) fn is_whole(&self) -> bool {
        self.app.is_whole()
    }

    /// Takes an event of the window for the next pass.
    pub(crate) fn event(&mut self, window: &Window, event: &WindowEvent) {
        let answer = self.state.on_window_event(window, event);
        match event {
            WindowEvent::CloseRequested => self.info.events.push(ViewportEvent::Close),
            // They come a thousand times a second and change nothing of the window.
            WindowEvent::CursorMoved { .. } | WindowEvent::MouseWheel { .. } => {}
            _ => self.read_at = None,
        }
        if answer.repaint || matches!(event, WindowEvent::CloseRequested) {
            self.ctx.request_repaint();
        } else if matches!(event, WindowEvent::Moved(_)) {
            self.ctx.request_repaint_after(MOVED);
        }
    }

    /// What a screen reader or another program that reads the window asks.
    pub(crate) fn access(&mut self, event: accesskit_winit::WindowEvent) {
        match event {
            accesskit_winit::WindowEvent::InitialTreeRequested => self.ctx.enable_accesskit(),
            accesskit_winit::WindowEvent::ActionRequested(request) => {
                self.state.on_accesskit_action_request(request);
            }
            accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                self.ctx.disable_accesskit();
                return;
            }
        }
        self.ctx.request_repaint();
    }

    /// A pass that draws the page. `events` is none inside a message Windows waits for.
    pub(crate) fn draw(
        &mut self,
        window: &Window,
        events: Option<&ActiveEventLoop>,
        facts: Facts<'_>,
    ) -> Drawn {
        self.is_wanted = false;
        let mut raw = self.input(window);
        raw.max_texture_side = Some(facts.largest - self.starts % 2);
        fill(&self.ctx, &mut raw, facts.size);
        let is_close = raw.viewport().close_requested();
        let (app, frame) = (&mut self.app, Frame::new(window, facts.cpu).on(facts.card));
        let mut full = self.ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx());
            app.ui(ui, &frame);
        });
        let commands = full.viewport_output.remove(&ViewportId::ROOT).map(|out| out.commands);
        self.follow(window, commands.unwrap_or_default(), is_close);
        let output = full.platform_output;
        match events {
            Some(events) => {
                self.state.handle_platform_output_with_event_loop(window, events, output);
            }
            None => self.state.handle_platform_output(window, output),
        }
        Drawn {
            jobs: self.ctx.tessellate(full.shapes, full.pixels_per_point),
            pictures: full.textures_delta,
            pixels_per_point: full.pixels_per_point,
        }
    }

    /// A pass that draws nothing: the app's logic alone.
    pub(crate) fn tick(&mut self, window: &Window, why: Unseen) {
        // Nobody tells of what changes on a window out of sight.
        self.read_at = None;
        let mut raw = self.input(window);
        let is_close = raw.viewport().close_requested();
        let app = &mut self.app;
        let mut out = self.ctx.run_logic(&raw, |ctx| app.logic(ctx));
        if why == Unseen::Minimized {
            raw.events.retain(lets_go);
            raw.hovered_files.clear();
            raw.dropped_files.clear();
        }
        self.left = raw;
        let commands = out.viewport_commands.remove(&ViewportId::ROOT).unwrap_or_default();
        self.follow(window, commands, is_close);
        self.state.handle_platform_output(window, out.platform_output);
    }

    /// Lets go of the app's pictures, because none is on a device any more.
    pub(crate) fn forget(&mut self) {
        self.app.forget_pictures(&self.ctx);
    }

    /// Has the next frame bring every picture, the font atlas too.
    pub(crate) fn start_over(&mut self) {
        self.starts += 1;
        self.forget();
    }

    /// The input for a pass that begins.
    fn input(&mut self, window: &Window) -> RawInput {
        let scale = egui_winit::pixels_per_point(&self.ctx, window);
        if self.read_at.replace(scale) != Some(scale) {
            egui_winit::update_viewport_info(&mut self.info, &self.ctx, window, false);
        }
        let mut raw = std::mem::take(&mut self.left);
        raw.append(self.state.take_egui_input(window));
        raw.viewports = std::iter::once((ViewportId::ROOT, self.info.clone())).collect();
        self.info.events.clear();
        self.app.raw_input_hook(&self.ctx, &mut raw);
        raw
    }

    /// Does what the app asked of the window in a pass; `is_close`: the pass heard that the window
    /// is to close.
    fn follow(&mut self, window: &Window, commands: Vec<ViewportCommand>, is_close: bool) {
        self.is_closing |= is_close && !commands.contains(&ViewportCommand::CancelClose);
        if commands.is_empty() {
            return;
        }
        self.read_at = None;
        let mut actions = Vec::new();
        let info = &mut self.info;
        egui_winit::process_viewport_commands(&self.ctx, info, commands, window, &mut actions);
        let mut has_news = !self.info.events.is_empty();
        for action in actions {
            has_news = true;
            self.act(&action);
        }
        if has_news {
            // The next pass hears of it, whether or not anything else asks for one.
            self.ctx.request_repaint();
        }
    }

    fn act(&mut self, action: &ActionRequested) {
        let event = match action {
            ActionRequested::Cut => Some(egui::Event::Cut),
            ActionRequested::Copy => Some(egui::Event::Copy),
            ActionRequested::Paste => self.pasted(),
            ActionRequested::PaintWhileHidden => {
                self.is_wanted = true;
                None
            }
            ActionRequested::Screenshot(_) => {
                tracing::warn!("the window takes no pictures of itself");
                None
            }
        };
        self.state.egui_input_mut().events.extend(event);
    }

    /// What the clipboard holds, as egui takes it.
    fn pasted(&mut self) -> Option<egui::Event> {
        if let Some(text) = self.state.clipboard_text() {
            let text = text.replace("\r\n", "\n");
            return (!text.is_empty()).then_some(egui::Event::Paste(text));
        }
        let image = self.state.clipboard_image()?;
        Some(egui::Event::PasteImage(std::sync::Arc::new(image)))
    }
}

/// Has the page of the pass that takes `raw` fill a window of that many pixels. The scale is the one `raw`
/// brings: until that pass, `ctx` has the one of the pass before, and none before the first.
#[expect(clippy::cast_precision_loss, reason = "a window has at most 16384 pixels a side")]
fn fill(ctx: &Context, raw: &mut RawInput, [width, height]: [u32; 2]) {
    let scale = ctx.zoom_factor() * raw.viewport().native_pixels_per_point.unwrap_or(1.0);
    let size = egui::vec2(width as f32, height as f32) / scale;
    raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
}

/// Whether an event only ends something: held back until a drawn pass, it does no harm, and dropped,
/// egui would believe a button or key still pressed.
fn lets_go(event: &egui::Event) -> bool {
    use egui::Event;
    match event {
        Event::Key { pressed, .. } | Event::PointerButton { pressed, .. } => !pressed,
        Event::PointerGone | Event::WindowFocused(_) => true,
        Event::Touch { phase, .. } => {
            matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: the first page of a start, and the first one on another display, was laid out for the
    /// scale before it. On a display at 150 % a third of it lay beyond the window's edge.
    #[test]
    fn a_page_fills_the_window_from_its_first_pass_on_a_display_of_any_scale() {
        let ctx = Context::default();
        for scale in [1.5, 1.0, 2.0, 1.25] {
            for pass in ["first", "second"] {
                let mut raw = RawInput::default();
                raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point =
                    Some(scale);
                fill(&ctx, &mut raw, [1800, 1200]);
                let mut page = egui::Vec2::ZERO;
                let mut drawn = ctx.run_ui(raw, |ui| {
                    page = ui.max_rect().size() * ui.ctx().pixels_per_point();
                });
                drawn.textures_delta.clear();
                assert_eq!(page, egui::vec2(1800.0, 1200.0), "the {pass} pass at {scale}");
            }
        }
    }
}
