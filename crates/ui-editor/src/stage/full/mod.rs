//! The full-screen player: the clip over the whole screen, and over it a chrome that comes with the
//! pointer and goes while the clip plays on its own.
//!
//! - **The chrome** is the title row at the top ([`title`]) and the dock at the foot ([`dock`]):
//!   the 64 px filmstrip in the picture's look and the control row, each over its scrim. It shows
//!   and hides by `logic::chrome` and only fades (120 ms in, 240 ms out, none under reduced
//!   motion): no control moves. Hidden, it takes no pointer, the pointer itself hides over the
//!   picture, and the 3 px rest line at the foot shows the position and the moments.
//! - **Popups** ([`popups`]): Moments and Sound over the control row, the More menu and the
//!   Export list (`super::presets`; X brings the chrome back for it) under the title row, and the previews of the previous and next clip ([`title`]). One at a time; Escape
//!   or a press outside closes it.
//! - **What answers a key** ([`overlays`]): a key never brings the chrome back; it answers with one
//!   feedback pill (`logic::feedback`), Space and a click on the picture with the play flash.
//! - **The keys sheet** ("?", More › Keys) over everything, its rows from `logic::sheet`.
//! - **Trim** stays in full screen: the strip shows the kept part and its handles, and the trim
//!   bar stands over the kept part ([`dock`]).
//! - **The end card**: the Viewer that reached the kept part's end dims the picture and offers
//!   Replay and the next clip, which opens playing after a five second countdown ([`overlays`]).
//! - **Add-ons** stand around and beside its rows and in the place of the end card ([`areas`]).
//! - **The ambient fill** (`super::video`): beside a clip of another aspect, the clip's own picture
//!   blurred and darkened instead of black bars (UL-11).
//!
//! Idle (UR-03, UR-04): paused with the chrome hidden asks for no frame; the hide timer is one
//! timed repaint; the fades, the pill, the flash and the countdown ask for frames only while they
//! run.

pub(super) mod areas;
mod dock;
mod overlays;
mod popups;
mod title;

use bsp_model::time::TimeSpan;
use egui::{Context, CursorIcon, Id, Pos2, Rect, Ui, pos2};
use ui_player::PlayerState;
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::motion;
use ui_theme::theme::tokens::{self, full as sizes};
use ui_widgets::picture::{self, Edge};

use super::areas::Laid;
use super::layout::Places;
use super::session::{Cut, Delete};
use super::{Editor, EditorAction, Mode, Stage, video};
use crate::logic::chrome::{self, Countdown, Holds, Seen, Shown};
use crate::logic::feedback::{self, Pill, Said};
use crate::logic::keys::Command;
use crate::logic::words::Step;

/// What stands open over the chrome: one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Popup {
    Moments,
    Sound,
    More,
}

/// The end card: the countdown while it runs, none without a next clip or once stopped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct End {
    pub countdown: Option<Countdown>,
}

/// The pointer on Previous or Next: since when, and whether Escape closed its preview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Peek {
    pub step: Step,
    pub since: f64,
    pub is_closed: bool,
}

/// Where a button stood in the last frame drawn: the popup by it stands there.
#[derive(Clone, Copy, Debug)]
pub(super) struct Anchor(pub Rect);

impl Default for Anchor {
    fn default() -> Self {
        Self(Rect::NOTHING)
    }
}

/// The full-screen player's own state (module doc); the stage keeps it across frames.
#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "full screen, an entry, a switch, the sheet")]
pub(super) struct Full {
    is_on: bool,
    shown: Shown,
    /// Full screen was entered: the next frame counts it as a pointer move.
    entered: bool,
    pointer: Option<Pos2>,
    moved_at: f64,
    /// A clip opened in full screen; its first frame takes the time.
    switching: bool,
    switched_at: Option<f64>,
    pub popup: Option<Popup>,
    /// The buttons the popups stand by: Moments, the sound group, More.
    pub anchors: [Anchor; 3],
    pub peek: Option<Peek>,
    /// The button the preview stands by.
    pub peek_anchor: Anchor,
    pub sheet: bool,
    said: Option<(Said, Pill, f64)>,
    flash: Option<(Icon, f64)>,
    pub end: Option<End>,
    /// The Moments popup's count and the Sound popup's levels, rewritten when they change
    /// (UR-02).
    pub count: (Option<usize>, String),
    pub levels: [(Option<u8>, String); 3],
}

impl Full {
    /// Follows the stage's full screen: entering starts afresh with the chrome shown, leaving
    /// closes everything that stood over the picture.
    pub fn follow(&mut self, is_on: bool) {
        if is_on && !self.is_on {
            *self = Self { is_on: true, entered: true, ..Self::default() };
        } else if !is_on && self.is_on {
            *self = Self::default();
        }
    }

    /// A clip opened in full screen (Previous, Next, the end card): its title row shows alone for
    /// a while, and what stood open for the clip before closes.
    pub fn switched(&mut self) {
        if self.is_on {
            self.switching = true;
            self.popup = None;
            self.peek = None;
            self.end = None;
        }
    }

    /// The Viewer reached the kept part's end at `now`: the end card, counting down when there is
    /// a next clip.
    pub fn ended(&mut self, now: f64, has_next: bool) {
        if self.is_on && self.end.is_none() {
            self.end = Some(End { countdown: has_next.then_some(Countdown { started: now }) });
        }
    }

    /// Writes its kept words again, in the language in use now.
    pub fn write_words(&mut self) {
        self.count = Default::default();
        self.levels = Default::default();
        if let Some((said, pill, _)) = &mut self.said {
            *pill = feedback::pill(*said);
        }
    }

    /// Stops the end card's countdown (a key, Stay here); the card stays.
    pub fn stop(&mut self) {
        if let Some(end) = self.end.as_mut() {
            end.countdown = None;
        }
    }

    /// Escape's first steps in full screen: the keys sheet, then a popup, the menu or a preview;
    /// whether one closed.
    pub fn escape(&mut self) -> bool {
        if std::mem::take(&mut self.sheet) {
            return true;
        }
        if let Some(peek) = self.peek.as_mut().filter(|peek| !peek.is_closed) {
            peek.is_closed = true;
            return true;
        }
        self.popup.take().is_some()
    }

    /// Answers with the pill of `said` from `now`, in place of the one before.
    fn say(&mut self, said: Said, now: f64) {
        self.said = Some((said, feedback::pill(said), now));
    }

    /// X in full screen (`super::presets`): the chrome comes back as on a pointer move, since the
    /// Export list stands under the title row.
    pub fn bring_back(&mut self) {
        if self.is_on {
            self.entered = true;
        }
    }

    /// Whether a popup, the menu or a preview stands open.
    fn is_open(&self) -> bool {
        self.popup.is_some() || self.peek.is_some_and(|peek| !peek.is_closed)
    }
}

/// Draws the full-screen player as it is `laid` out (module doc), the picture first; where its parts
/// are.
pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, laid: &Laid) -> Places {
    let places = &laid.places;
    let ctx = ui.ctx().clone();
    let shown = chrome_of(ui, stage, places);
    keep_end(&ctx, stage);
    video::show(ui, stage, places.picture, video::Frame::Bare);
    if stage.full.end.is_some() {
        overlays::dim(ui, places.picture);
    }
    let title_alpha = fade(&ctx, "title", shown != Shown::Hidden);
    let dock_alpha = fade(&ctx, "dock", shown == Shown::All);
    let is_asking = stage.session.delete != Delete::Idle || stage.session.cut != Cut::Idle;
    if !stage.full.sheet && !is_asking && dock_alpha < 1.0 {
        overlays::rest_line(ui, stage, places.picture, 1.0 - dock_alpha);
    }
    let picture = places.picture;
    if title_alpha > 0.0 {
        let high = sizes::SCRIM_TOP + places.head.height() - sizes::TITLE_HEIGHT;
        let top = Rect::from_min_size(picture.min, egui::vec2(picture.width(), high));
        layer(ui, title_alpha, |ui| {
            picture::scrim(ui.painter(), top, Edge::Top);
            areas::show(ui, stage, areas::TITLE, places.head);
        });
    }
    if dock_alpha > 0.0 {
        let high = sizes::SCRIM_BOTTOM + places.controls.height() - sizes::CONTROLS;
        let bottom = Rect::from_min_max(pos2(picture.left(), picture.bottom() - high), picture.max);
        layer(ui, dock_alpha, |ui| {
            picture::scrim(ui.painter(), bottom, Edge::Bottom);
            dock::show(ui, stage, places);
        });
    }
    if stage.full.end.is_some() {
        areas::end(ui, stage, places);
    }
    if shown == Shown::All {
        popups::show(ui, stage);
        title::peek(ui, stage);
    }
    let pill_foot = if shown == Shown::All {
        places.strip.top() - tokens::PLAYHEAD_OVERHANG - sizes::PILL_ABOVE_DOCK
    } else {
        picture.bottom() - sizes::PILL_ABOVE_REST
    };
    overlays::feedback(ui, stage, pos2(picture.center().x, pill_foot));
    if stage.full.sheet {
        overlays::sheet(ui, stage);
    }
    let pointer = ctx.input(|input| input.pointer.latest_pos());
    let over_picture = pointer.is_some_and(|pos| picture.contains(pos));
    if shown == Shown::Hidden
        && over_picture
        && !stage.full.sheet
        && !is_asking
        && stage.full.end.is_none()
    {
        ctx.set_cursor_icon(CursorIcon::None);
    }
    *places
}

/// Draws `add` into a layer of the chrome at `alpha`.
fn layer(ui: &mut Ui, alpha: f32, add: impl FnOnce(&mut Ui)) {
    let picture = ui.max_rect();
    ui_widgets::within(ui, picture, |ui| {
        ui.multiply_opacity(alpha);
        add(ui);
    });
}

/// The opacity of a part of the chrome: 120 ms in, 240 ms out, none under reduced motion.
fn fade(ctx: &Context, part: &str, on: bool) -> f32 {
    let duration = if on { sizes::CHROME_IN } else { sizes::CHROME_OUT };
    motion::fade(ctx, Id::unique(("full screen chrome", part)), on, duration)
}

/// What of the chrome shows this frame (`logic::chrome`); asks for the frame its rest ends.
fn chrome_of(ui: &Ui, stage: &mut Stage<'_>, places: &Places) -> Shown {
    let now = stage.tick.now;
    let pointer = ui.ctx().input(|input| input.pointer.latest_pos());
    let full = &mut *stage.full;
    let moved = std::mem::take(&mut full.entered) || (pointer.is_some() && pointer != full.pointer);
    full.pointer = pointer;
    if moved {
        full.moved_at = now;
    }
    if std::mem::take(&mut full.switching) {
        full.switched_at = Some(now);
    }
    let picture = places.picture;
    let title = Rect::from_min_max(picture.min, pos2(picture.right(), places.head.bottom()));
    let dock_top = places.strip.top() - tokens::PLAYHEAD_OVERHANG;
    let dock = Rect::from_min_max(pos2(picture.left(), dock_top), picture.max);
    // What an add-on has there, and the user is in the middle of.
    let is_used =
        ui_theme::surfaces::popup_is_open(ui.ctx()) || ui_theme::keys::is_typing(ui.ctx());
    let is_over = pointer.is_some_and(|pos| title.contains(pos) || dock.contains(pos));
    let holds = Holds {
        is_over,
        is_open: full.is_open() || stage.list.is_open || is_used,
        is_dragging: stage.session.drag.is_some(),
        is_trim: stage.mode == Mode::Trim,
        has_ended: full.end.is_some(),
    };
    let is_playing = stage.player.state() == PlayerState::Playing;
    let (moved_at, switched_at) = (full.moved_at, full.switched_at);
    let seen = Seen { now, moved, moved_at, switched_at, is_playing, holds };
    let chrome = chrome::chrome(full.shown, &seen);
    full.shown = chrome.shown;
    if let Some(wake) = chrome.wake {
        ui.ctx().request_repaint_after_secs(ui_theme::narrow(wake - now));
    }
    chrome.shown
}

/// The end card stands while the Viewer rests on the kept part's end: playing, a seek or Trim
/// takes it away. Its countdown asks for the next clip once it ran out, and for frames while it
/// runs (UR-03).
fn keep_end(ctx: &Context, stage: &mut Stage<'_>) {
    let Some(end) = stage.full.end else { return };
    let is_playing = stage.player.state() == PlayerState::Playing;
    let is_before = stage.player.position() < stage.session.whole().end();
    if is_playing || is_before || stage.mode == Mode::Trim {
        stage.full.end = None;
        return;
    }
    let Some(countdown) = end.countdown else { return };
    let now = stage.tick.now;
    if countdown.is_done(now) {
        stage.full.stop();
        stage.intents.push(super::act::Intent::PlayNext);
    } else if motion::is_on(ctx) {
        ctx.request_repaint();
    } else {
        let next_second = countdown.left(now).fract();
        ctx.request_repaint_after_secs(ui_theme::narrow(if next_second > 0.0 {
            next_second
        } else {
            1.0
        }));
    }
}

/// The end card's Play next and its countdown: the next clip opens playing.
pub(super) fn play_next(editor: &mut Editor) {
    let Some(session) = editor.session.as_ref() else { return };
    if let Some(next) = session.neighbours[Step::Next.slot()].as_ref() {
        editor.plays_on = true;
        editor.actions.push(EditorAction::Open(next.entry.id));
    }
}

/// Answers a key's `command` in full screen (module doc): the flash for play and pause, else the
/// pill of what it did. `before` is the page and the position before it ran; a moment key that
/// moved nothing says nothing.
pub(super) fn answer(editor: &mut Editor, command: Command, before: (Mode, TimeSpan), now: f64) {
    let player = &editor.player;
    let Some(session) = editor.session.as_ref() else { return };
    let said = match command {
        Command::TogglePlay => {
            let icon =
                if player.state() == PlayerState::Playing { icons::PLAY } else { icons::PAUSE };
            editor.full.flash = Some((icon, now));
            return;
        }
        Command::Jump(seconds) => Said::Seek { seconds, at: player.position() },
        Command::Step(frames) => Said::Step { frames, at: player.position() },
        Command::Faster | Command::Slower => Said::Speed(player.speed().percent()),
        Command::Volume(_) => Said::Volume(player.listening().volume),
        Command::Mute => Said::Mute(player.listening().muted),
        Command::PreviousMoment | Command::NextMoment if player.position() != before.1 => {
            let here = player.position();
            let lead = super::act::lead_in(editor.mode);
            let distance = |at: TimeSpan| (at - lead - here).as_hns().unsigned_abs();
            let groups = session.groups.iter().enumerate();
            let Some((index, _)) = groups.min_by_key(|(_, group)| distance(group.at)) else {
                return;
            };
            Said::Moment { index, count: session.groups.len(), from: here }
        }
        Command::Favourite => Said::Favourite(session.is_favourite()),
        _ => return,
    };
    editor.full.say(said, now);
}
