//! The view host: an add-on's UI drawn in the app's frame.
//!
//! A [`View`] is one open view of an add-on. In every frame of the app:
//! 1. the app lays out its own UI and calls [`View::anchor`] where the view belongs;
//! 2. after the last anchor, [`View::send`] writes a frame-in with this frame's rectangles and
//!    the input meant for the view, if anything changed for it, and never waits;
//! 3. at the end of the pass, [`View::show`] looks whether the view put a newer paint list out,
//!    copies and checks it, and draws the newest list it holds at this frame's anchors.
//!
//! - [`Transport`] carries the two byte strings: `platform`'s section for a view in an add-on's
//!   program, and `bsp_addon::section::Local` for the in-memory view of the tests.
//! - `check`: the list's check and copy. `place`: textures and meshes into the frame. `route`:
//!   the app's input for the view.
//!
//! # What the app never does
//! It never waits for a view, and without an open view none of this exists: no section, no
//! thread, no texture.
//!
//! # Which anchors a list is checked against
//! A list answers a frame-in, and its groups are for that frame-in's anchors. The answer comes a
//! frame or two later, and the app may have sent another frame-in with other anchors meanwhile
//! (a row of cards scrolled out). So the host keeps the anchors of the last [`KEPT`] frame-ins
//! and checks a list against the set it answers; a list that answers an older one is stale and
//! is skipped, which is no refusal. (Checked against the newest set instead, one list in five
//! was refused while a grid scrolled.)
//!
//! # Focus
//! The first anchor's widget stands in the app's focus order. Tab reaching it hands the view
//! the keyboard with the contract's `Focus` event; while the view holds the keyboard the widget
//! keeps egui's focus, so the app's own Tab and arrows rest; once a list says the focus left,
//! egui's focus moves on in that direction (`View::keyboard`). A sheet takes the focus as it
//! opens ([`View::take_focus`]): its widget asks for egui's focus, and the view hears the same
//! `Focus` event as from a Tab.
//!
//! # The look
//! Every frame-in carries the app's theme and its reduced-motion setting (`bsp_addon::frame`,
//! `LIGHT`, `REDUCED_MOTION`), and a change of either is a reason to send one, so a view follows
//! the user's switch at once (`View::look`).
//!
//! # Layers
//! A view's meshes go on a layer of its own and its floating group on one above
//! ([`View::layers`]). A page's sit among the app's panels; a sheet's are made sublayers of the
//! modal it stands in, so they draw over the modal's frame and under nothing of the app's.
//!
//! # A view that does not answer
//! [`View::state`] is [`ViewState::Opening`] until the first list, [`ViewState::Silent`] once a
//! frame-in has gone unanswered for [`SILENT`], and [`ViewState::Refused`] after a list failed
//! its check; the app draws the state itself, since the view cannot.

pub mod check;
pub mod page;
pub mod place;
pub mod platform;
pub mod route;

use std::sync::Arc;
use std::time::Duration;

use bsp_addon::frame::{self, Anchor, Head};
use bsp_addon::paint::{self, FOCUS_LEFT_BACK, FOCUS_LEFT_FORWARD, Next, Refusal, WANTS_KEYBOARD};
use bsp_addon::section::FRAME_CAP;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use egui::{Context, EventFilter, FocusDirection, Order, Pos2, Rect, Sense, Ui};

use self::check::Held;
use self::place::{Placement, Textures};
use self::route::Route;

/// How long a frame-in may stay unanswered before the view counts as not responding (our own).
pub const SILENT: TimeSpan = TimeSpan::from_millis(250);

/// Frame-ins whose anchors are kept for the check (module doc; our own).
const KEPT: usize = 8;

/// Whether `at` is over the view: inside an anchor and its clip rectangle, or inside one of the
/// rectangles the view called its own.
fn over(anchors: &[Anchor], own: &[Rect], at: Pos2) -> bool {
    let holds = |anchor: &Anchor| {
        let [left, top, right, bottom] = anchor.rect;
        let [clip_left, clip_top, clip_right, clip_bottom] = anchor.clip;
        (left.max(clip_left)..right.min(clip_right)).contains(&at.x)
            && (top.max(clip_top)..bottom.min(clip_bottom)).contains(&at.y)
    };
    anchors.iter().any(holds) || route::within(own, at)
}

/// Whether an anchor is in view: one sent ahead has an empty clip rectangle.
fn in_view(anchor: &Anchor) -> bool {
    anchor.clip[2] > anchor.clip[0]
}

/// Where the anchors of frame-in `number` are kept.
fn slot(number: u64) -> usize {
    usize::try_from(number % KEPT as u64).unwrap_or(0)
}

/// What carries a view's frame-ins and paint lists.
pub trait Transport: Send {
    /// Hands the view a frame-in. Never waits.
    fn send(&mut self, frame_in: &[u8]);
    /// The serial of the newest paint list the view put out; 0 before the first.
    fn newest(&self) -> u64;
    /// Copies the newest paint list into `out` when its serial is above `holds`.
    fn take(&mut self, holds: u64, out: &mut Vec<u8>) -> Option<u64>;
    /// Whether the app's wake for the newest paint list is still on its way (the tests' rest).
    #[cfg(test)]
    fn wake_pending(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewState {
    /// No list yet.
    Opening,
    Ready,
    /// The view has not answered for [`SILENT`].
    Silent,
    /// The view's last list failed the check.
    Refused(Refusal),
}

/// What [`View::show`] did in one frame, for the host's assertions.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown {
    /// Bytes of a new list the frame copied and checked; 0 when it took none.
    #[cfg_attr(not(test), expect(dead_code, reason = "the tests' measure of a frame's copy"))]
    pub bytes: u32,
    pub placed: Placement,
    /// The frame-in the shown list answers.
    pub answers: u64,
}

pub struct View {
    transport: Box<dyn Transport>,
    clock: Arc<dyn Clock>,
    place: (u64, Order),
    /// This frame's anchors, and the last frame's.
    anchors: Vec<Anchor>,
    before: Vec<Anchor>,
    /// The anchors of the newest frame-in.
    sent: Vec<Anchor>,
    /// The anchors of the last frame-ins by `number % KEPT`, with the number.
    kept: [(u64, Vec<Anchor>); KEPT],
    /// Lists skipped because they answered a frame-in older than those kept.
    pub stale: u64,
    /// Lists that failed the check.
    pub refusals: u64,
    route: Route,
    /// The view said the focus left, forward or not: egui's focus moves on next frame.
    left: Option<bool>,
    /// The first anchor's widget asks for egui's focus in its next frame (a sheet that opens).
    focus_wanted: bool,
    /// The look the newest frame-in carried (module doc, The look); none before the first.
    look: Option<u8>,
    number: u64,
    /// When the oldest unanswered frame-in was sent.
    waiting_since: Option<Timestamp>,
    /// When the view wants its next frame, in the app's egui time.
    next: Option<f64>,
    refused: Option<Refusal>,
    held: Held,
    textures: Textures,
    list: Vec<u8>,
    out: Vec<u8>,
}

impl View {
    /// A view numbered `id` among the app's, drawn on a layer of `order`.
    pub fn new(
        transport: Box<dyn Transport>,
        clock: Arc<dyn Clock>,
        id: u64,
        order: Order,
    ) -> Self {
        Self {
            transport,
            clock,
            place: (id, order),
            anchors: Vec::new(),
            before: Vec::new(),
            sent: Vec::new(),
            kept: Default::default(),
            stale: 0,
            refusals: 0,
            route: Route::default(),
            left: None,
            focus_wanted: false,
            look: None,
            number: 0,
            waiting_since: None,
            next: Some(0.0),
            refused: None,
            held: Held::default(),
            textures: Textures::default(),
            list: Vec::new(),
            out: vec![0; FRAME_CAP],
        }
    }

    /// Step 1: the view has an anchor `id` at `rect` in this frame. `shown` false: an anchor just
    /// outside what is visible, sent so its picture exists when it scrolls in.
    pub fn anchor(&mut self, ui: &mut Ui, id: u64, rect: Rect, shown: bool) {
        let clip = ui.clip_rect();
        self.anchors.push(Anchor {
            id,
            rect: [rect.min.x, rect.min.y, rect.max.x, rect.max.y],
            clip: if shown { [clip.min.x, clip.min.y, clip.max.x, clip.max.y] } else { [0.0; 4] },
        });
        if shown {
            let first = self.anchors.len() == 1;
            if first && let Some(forward) = self.left.take() {
                // Before the widget says it wants the focus: egui moves a Next or Previous on as
                // the focused widget registers (`Memory::move_focus`).
                let direction =
                    if forward { FocusDirection::Next } else { FocusDirection::Previous };
                ui.memory_mut(|memory| memory.move_focus(direction));
            }
            // The view's place is the view's: nothing of the app underneath reacts.
            let response = ui.interact(
                rect.intersect(clip),
                ui.scope_id().with(("bsp-view", self.place.0, id)),
                Sense::click_and_drag(),
            );
            if first {
                if std::mem::take(&mut self.focus_wanted) {
                    response.request_focus();
                }
                self.keyboard(ui, &response);
            }
        }
    }

    /// Focus (module doc): the first anchor's widget is the view's stop in the app's focus
    /// order. Tab reaching it hands the view the keyboard; while the view holds it the widget
    /// keeps egui's focus and its keys, and once the view says the focus left, egui's focus
    /// moves on in the same direction (`anchor`).
    fn keyboard(&mut self, ui: &Ui, response: &egui::Response) {
        if response.gained_focus() && !self.route.focused {
            let forward = !ui.input(|input| input.modifiers.shift);
            self.route.focus_in(self.number + 1, forward);
        }
        if self.route.focused {
            if !response.has_focus() {
                response.request_focus();
            }
            let filter = EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
        }
    }

    fn inside(&self, at: Pos2) -> bool {
        over(&self.anchors, &self.held.shown.own, at)
    }

    /// Step 2 (module doc); whether a frame-in went out with input for the view.
    pub fn send(&mut self, ctx: &Context) -> bool {
        let number = self.number + 1;
        let (anchors, own) = (&self.anchors, &self.held.shown.own);
        let input = self.route.collect(ctx, number, |at| over(anchors, own, at));
        let time = ctx.input(|input| input.time);
        let due = self.next.is_some_and(|at| time >= at);
        let look = Self::look(ctx);
        let restyled = self.look != Some(look);
        if !(input || due || restyled || self.anchors != self.sent || !self.route.kept.is_empty()) {
            return false;
        }
        let window = ctx.content_rect();
        let head = Head {
            number,
            holds: self.held.textured,
            time,
            step: ctx.input(|input| input.predicted_dt),
            size: [window.width(), window.height()],
            pixels_per_point: ctx.pixels_per_point(),
            flags: look | if self.route.focused { frame::FOCUSED } else { 0 },
        };
        let events = self.route.kept.iter().map(|(number, kept)| (*number, kept.wire()));
        let Ok(len) = frame::encode(&mut self.out, &head, &self.anchors, events) else {
            return false;
        };
        self.sent.clone_from(&self.anchors);
        self.look = Some(look);
        if let Some(kept) = self.kept.get_mut(slot(number)) {
            kept.0 = number;
            kept.1.clone_from(&self.anchors);
        }
        self.transport.send(self.out.get(..len).unwrap_or_default());
        self.number = number;
        self.waiting_since.get_or_insert(self.clock.now());
        self.next = None;
        input
    }

    /// The app's theme and reduced motion as a frame-in's flags (module doc, The look).
    fn look(ctx: &Context) -> u8 {
        let light = if ctx.theme() == egui::Theme::Light { frame::LIGHT } else { 0 };
        let still = if ui_theme::theme::motion::is_on(ctx) { 0 } else { frame::REDUCED_MOTION };
        light | still
    }

    /// Takes over what a checked list says beside its meshes.
    fn accept(&mut self, ctx: &Context, head: &paint::Head) {
        self.refused = None;
        self.textures.apply(ctx, &mut self.held);
        self.route.answered(head.answers);
        if head.flags & (FOCUS_LEFT_FORWARD | FOCUS_LEFT_BACK) != 0 {
            self.route.focused = false;
            self.left = Some(head.flags & FOCUS_LEFT_FORWARD != 0);
        }
        let time = ctx.input(|input| input.time);
        self.next = match head.next {
            Next::Input => None,
            Next::After(seconds) => Some(time + f64::from(seconds)),
            Next::Now => Some(time),
        };
        let answered = head.answers >= self.number;
        self.waiting_since = if answered { None } else { Some(self.clock.now()) };
        if !self.held.shown.copied.is_empty() {
            ctx.copy_text(self.held.shown.copied.clone());
        }
    }

    /// Copies and checks the newest list when the view put out one newer than the shown one.
    fn take_newest(&mut self, ctx: &Context) -> u32 {
        let holds = self.held.shown.head.map_or(0, |head| head.serial);
        if self.transport.newest() <= holds || self.transport.take(holds, &mut self.list).is_none()
        {
            return 0;
        }
        let answers = paint::head(&self.list).map_or(0, |head| head.answers);
        let Some((number, anchors)) = self.kept.get(slot(answers)) else { return 0 };
        if *number != answers && answers != 0 {
            self.stale += 1;
        } else {
            match self.held.take(&self.list, anchors, ctx.content_rect()) {
                Ok(head) => self.accept(ctx, &head),
                Err(refusal) => {
                    self.refusals += 1;
                    self.refused = Some(refusal);
                }
            }
        }
        u32::try_from(self.list.len()).unwrap_or(u32::MAX)
    }

    /// Step 3 (module doc).
    pub fn show(&mut self, ctx: &Context) -> Shown {
        let mut shown = Shown { bytes: self.take_newest(ctx), ..Shown::default() };
        if let Some(head) = self.held.shown.head {
            shown.answers = head.answers;
            if let Some(icon) = egui::CursorIcon::ALL.get(usize::from(head.cursor))
                && *icon != egui::CursorIcon::Default
                && ctx.pointer_latest_pos().is_some_and(|at| self.inside(at))
            {
                ctx.set_cursor_icon(*icon);
            }
        }
        if self.refused.is_none() {
            let before = &self.before;
            let fresh = |id: u64| !before.iter().any(|anchor| anchor.id == id);
            let in_sight = self.anchors.iter().filter(|anchor| in_view(anchor));
            shown.placed = place::place(
                ctx,
                self.place,
                &mut self.held,
                &self.textures,
                &self.anchors,
                |id| fresh(id) && in_sight.clone().any(|anchor| anchor.id == id),
            );
        }
        self.input_method(ctx);
        // The view's next frame and the look at a silent view need a frame of the app.
        let time = ctx.input(|input| input.time);
        if let Some(at) = self.next {
            ctx.request_repaint_after(Duration::from_secs_f64((at - time).max(0.0)));
        }
        if self.waiting_since.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        std::mem::swap(&mut self.before, &mut self.anchors);
        self.before.retain(in_view);
        self.anchors.clear();
        shown
    }

    /// While the view holds the keyboard and its list says a field wants it, the window's input
    /// method is on at the view's place (`route`, Text from an input method). The view's own
    /// cursor stays in the add-on, so the method's window opens at the view's top left corner.
    fn input_method(&self, ctx: &Context) {
        let wants = self.held.shown.head.is_some_and(|head| head.flags & WANTS_KEYBOARD != 0);
        let Some(first) = self.anchors.iter().find(|anchor| in_view(anchor)) else { return };
        if !(self.route.focused && wants) {
            return;
        }
        let [left, top, right, bottom] = first.rect;
        let rect = Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom));
        let cursor_rect = Rect::from_min_size(rect.min, egui::vec2(1.0, 20.0));
        let ime = egui::output::IMEOutput {
            purpose: egui::IMEPurpose::Normal,
            rect,
            cursor_rect,
            should_interrupt_composition: false,
        };
        ctx.output_mut(|output| output.ime = Some(ime));
    }

    /// The view takes the keyboard in its next frame, as from a Tab (module doc, Focus).
    pub fn take_focus(&mut self) {
        self.focus_wanted = true;
    }

    /// The size the shown list says anchor `id` would like: a sheet's content.
    pub fn wanted(&self, id: u64) -> Option<egui::Vec2> {
        self.held.group(id).map(|group| group.wanted)
    }

    /// The layer of the view's meshes and the one of its floating group (module doc, Layers).
    pub fn layers(&self) -> [egui::LayerId; 2] {
        place::layers(self.place.0, self.place.1)
    }

    pub fn state(&self) -> ViewState {
        match (self.refused, self.waiting_since, self.held.shown.head) {
            (Some(refusal), ..) => ViewState::Refused(refusal),
            (None, Some(since), _) if self.clock.now().since(since) >= SILENT => ViewState::Silent,
            (None, _, None) => ViewState::Opening,
            _ => ViewState::Ready,
        }
    }

    /// Where the view's first anchor stood in the last frame.
    #[cfg(test)]
    pub fn shown_at(&self) -> Option<Rect> {
        let [left, top, right, bottom] = self.before.first()?.rect;
        Some(Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom)))
    }

    /// Frame-ins sent to the view so far.
    #[cfg(test)]
    pub fn sent(&self) -> u64 {
        self.number
    }

    /// Whether the view answered every frame-in sent to it.
    #[cfg(test)]
    pub fn answered_all(&self) -> bool {
        self.waiting_since.is_none()
    }

    /// Whether nothing is under way between the app and the view: every frame-in and every
    /// event is answered, the view asked for no frame of its own, and the wake for its last
    /// list has reached the app. Until the app's next input or change for the view, no
    /// frame-in goes out, no list comes and nothing asks the app for a frame.
    #[cfg(test)]
    pub fn rests(&self) -> bool {
        self.waiting_since.is_none()
            && self.next.is_none()
            && self.route.kept.is_empty()
            && !self.transport.wake_pending()
    }

    /// Textures of the app this view holds.
    #[cfg(test)]
    pub fn textures(&self) -> usize {
        self.textures.len()
    }

    /// Frees what the view holds in the app's frame; the transport goes with the view.
    pub fn close(mut self, ctx: &Context) {
        self.textures.free(ctx);
    }
}
