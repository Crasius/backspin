//! The clip stage (`ui_editor::Editor`), the Viewer and Trim: a click on a card, or Enter on it,
//! opens the clip in the Viewer with its neighbours in the library's order (US-02) and its place in
//! it ("3 of 42"), as an overlay over the library, which stays drawn under it without the pointer
//! and the keys ([`Stage::stands_over`], `frame`). There is no player bar. E or the Viewer's Trim
//! opens Trim on the same clip as a page over the window, and Trim's back, its Save and its Cancel
//! come back to the Viewer. The library is not drawn while Trim or the Viewer's full screen stands,
//! so it neither reflows nor loses its scroll (UL-10), and comes back as it was when the stage
//! closes.
//!
//! A clip the Viewer deleted makes way for the next clip in the library's order, or the previous
//! at its end; the stage closes when none is left.
//!
//! A rest on a card (`Prefetch`) opens that clip in the hidden editor, so its first frame is
//! there when the click comes (US-01); the editor holds at most that one clip until the pointer
//! leaves the card (`LetGo`), the next rest, the click or a navigation (UM-02).
//!
//! The stage is not a history entry. Escape, the Viewer's Close, a click on its scrim and Back
//! return to the library with the keyboard focus it had; every other navigation closes the stage on
//! the way (UI-13, `actions::navigate`). The stage keeps the user's unsaved start and end in the
//! clip's sidecar when it closes (UW-07).
//!
//! One editor and its player live for the app's lifetime; closing the stage closes the clip and
//! frees its decoder and strips (UM-02). On frames the stage is not drawn, the editor still takes
//! its finished jobs (a save that ends after the user left).
//!
//! # Closing the window
//! A close while the stage saves a new clip or writes a clip's files waits for that work,
//! up to [`EXIT_HOLD`], and says so in a toast; a second close goes at once. The bound is our own:
//! a new clip copies the kept samples without decoding or encoding, which takes seconds even
//! for a long recording, and a minute also covers a slow or busy drive. Past it the window
//! closes, and the app's exit waits only `ui_base::runtime::EXIT_WAIT` for the kept jobs.
//!
//! The hold runs in every pass's logic, because a minimized window gets only logic passes, a
//! close from the taskbar included. Only a drawn pass lets the editor take its finished work, so
//! while the close waits a hidden window's logic pass asks for a drawn one
//! (`ViewportCommand::RequestPaintWhileHidden`), once until that pass came: egui repaints at once
//! after every command to the window, so one in each pass would repaint without end.
//!
//! Nothing looks again on a timer: the job's end wakes the window (`ui_base::runtime`, after the
//! job sent its result), that pass draws and the editor takes the result, and since the pass's
//! logic ran before, the stage asks for one more pass, whose logic closes the window. Beside
//! that the hold asks for one frame at its bound. The bound runs on the app's clock: a minimized
//! window's input time stands still.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::addons::stream::strip::Viewed;

use bsp_i18n::{Kept, t, text};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_store::library::ClipEntry;
use bsp_store::library::films::shelf::Shelf;
use egui::{Id, ViewportCommand};
use ui_base::platform::PickPicture;
use ui_base::runtime::{ColdTier, Spawner};
use ui_editor::strips::StripMaker;
use ui_editor::{
    ClipFiles, Editor, EditorAction, EditorEnv, Labels, Mode, Neighbour, OpenClip, Opener,
    Playback, RemoteClip, RemoteStream,
};
use ui_library::Library;
use ui_library::logic::place;

use super::addons::Streamer;
use super::addons::ui::Streaming;
use super::exports::Exports;
use super::host::saved::Notes;
use super::ui_state::UiState;
use ui_library::logic::words;
use ui_player::{Env, OneDecoder, Place, Player, Sound};
use ui_settings::SettingsPage;
use ui_theme::toasts::Toasts;
use ui_view::Painter;

/// How long a close waits for the editor's work (module doc).
pub const EXIT_HOLD: TimeSpan = TimeSpan::from_secs(60);

/// The open stage.
struct Open {
    /// The widget that had the keyboard focus when the stage opened.
    focus: Option<Id>,
}

/// The editor's environment: the app's clock and workers, the strip cache, its writes next to
/// a clip and what it needs for the user's own pictures over one. Verdict labels (DT-10) start as the settings' opt-in at start; [`Stage::set_labels`]
/// follows its changes.
pub fn env(
    clock: &Arc<dyn Clock>,
    (spawner, cold, kept): (Spawner, Option<Arc<ColdTier>>, Option<PathBuf>),
    utc_offset_minutes: i32,
    verdict_labels: bool,
    (files, (shelf, pick_picture)): (Arc<dyn ClipFiles>, (Shelf, PickPicture)),
) -> EditorEnv {
    EditorEnv {
        clock: Arc::clone(clock),
        spawner,
        cold,
        kept,
        utc_offset_minutes,
        labels: Labels::opted_in(verdict_labels),
        files,
        shelf,
        pick_picture,
    }
}

/// Where a close of the window stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Exit {
    Open,
    /// The close waits for the editor's work since this time on the app's clock.
    Holding {
        since: Timestamp,
    },
    /// The window may close.
    Leaving,
}

/// What the shell tells the window this pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    None,
    /// Keep the window: the editor's work runs.
    Cancel,
    /// The work ended or the wait ran out: close now.
    Close,
}

/// What opens a clip's copy.
type CopyOf = Box<dyn Fn(&ClipEntry) -> RemoteClip>;

/// Opens copies (`ui_editor::RemoteClip`) through the add-on that serves each, by `streamer`; `game` says
/// whether one may run.
fn through(streamer: Option<Streamer>, game: Arc<AtomicBool>) -> CopyOf {
    Box::new(move |entry| {
        let standing = entry.sidecar.copies.iter().find(|copy| copy.stands_for_video);
        let label = standing
            .map_or_else(|| text!("its_copy").into(), |copy| Kept::from(place::short(&copy.label)));
        let viewed = Arc::new(Viewed::new(streamer.clone(), entry.clone(), Arc::clone(&game)));
        let played = Arc::clone(&viewed);
        let open: Opener = Arc::new(move || {
            let prepared = played.open()?;
            Ok((prepared.clip, Box::new(Streaming::new(prepared.stream)) as Box<dyn RemoteStream>))
        });
        // The strip of a clip that left before strips were kept: the copy's keyframes through
        // the player's stream, on a strip job, and never beside a game.
        let strip: StripMaker = Arc::new(move |cells, height| viewed.strip(cells, height));
        RemoteClip { label, open, strip: Some(strip) }
    })
}

pub struct Stage {
    editor: Editor,
    open: Option<Open>,
    /// The user closed it, and the add-ons beside the player have not heard so yet.
    has_closed: bool,
    exit: Exit,
    /// The held close asked for a drawn pass of the hidden window that has not come yet.
    asked_paint: bool,
    clock: Arc<dyn Clock>,
    /// Opens a clip that is only on a copy.
    copies: CopyOf,
    /// A game may run (`set_game`): no strip is made from a copy meanwhile.
    game: Arc<AtomicBool>,
}

impl Stage {
    /// The app's one editor on `env`, with its own player on `sound` whose film stands below the
    /// interface and which has `decoder` by turns with the clips in views of add-ons, and the levels, the
    /// listening level and the speed the app kept.
    pub fn new(
        ctx: &egui::Context,
        env: EditorEnv,
        (sound, decoder): (Sound, &OneDecoder),
        kept: &UiState,
    ) -> Self {
        let clock = Arc::clone(&env.clock);
        let env_of_player = Env::new(ctx, Arc::clone(&clock), sound).sharing(decoder);
        let player = Player::new(env_of_player, Place::Below);
        let mut editor = Editor::new(env, player);
        editor.set_levels(kept.levels.clone());
        editor.set_playback(kept.playback);
        editor.set_panel(kept.player_panel.clone());
        editor.set_panel_width(kept.panel_width);
        let game = Arc::new(AtomicBool::new(true));
        Self {
            editor,
            open: None,
            has_closed: false,
            exit: Exit::Open,
            asked_paint: false,
            clock,
            copies: through(None, Arc::clone(&game)),
            game,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether the stage stands as the Viewer over the library (`frame`): open, in the Viewer
    /// and not in full screen. Trim and full screen are pages over the whole window.
    pub fn stands_over(&self) -> bool {
        self.is_open() && self.editor.mode() == Mode::Viewer && !self.editor.is_fullscreen()
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    /// What opens a clip only on a copy, from the add-on host whenever its links change.
    pub fn set_streamer(&mut self, streamer: Streamer) {
        self.copies = through(Some(streamer), Arc::clone(&self.game));
    }

    /// Whether a game may run now (`retention::game_may_run`); until the app says, one may.
    pub fn set_game(&self, may_run: bool) {
        self.game.store(may_run, Ordering::Relaxed);
    }

    /// Opens clip `id` again from what `library` holds now, on a stage that stands on it or
    /// let go of its file ([`Self::release`]): a clip whose video came to this PC plays from
    /// its file, one whose video left plays from its copy (`addons::trim`).
    pub fn reload(&mut self, library: &Library, id: ClipId) {
        if self.is_open() && self.editor.clip().is_none_or(|clip| clip.id == id) {
            self.editor.close();
            self.load(library, id);
        }
    }

    /// The app cut the video of clip `id` (`addons::trim`): the editor drops its points.
    pub fn trimmed(&mut self, id: ClipId) {
        self.editor.was_cut(id);
    }

    /// Lets go of the file of clip `id` while the stage stays open, before its video leaves
    /// this PC; whether the stage stood on it. [`Self::reload`] opens the clip again.
    pub fn release(&mut self, id: ClipId) -> bool {
        let stands = self.is_open() && self.editor.clip().is_some_and(|clip| clip.id == id);
        if stands {
            self.editor.close();
        }
        stands
    }

    /// The user's opt-in to verdict labels from the settings (DT-10).
    pub fn set_labels(&mut self, opted_in: bool) {
        self.editor.set_labels(Labels::opted_in(opted_in));
    }

    /// The input overlay of the clips without their own, from the settings, with the names of their games.
    pub fn set_overlay_defaults(&mut self, settings: &SettingsPage) {
        let name_of = |game: &GameId| settings.game_name(game).to_owned();
        self.editor.set_overlay_defaults(&settings.settings().overlay, name_of);
    }

    /// The export presets the editor's Export list offers, from the settings.
    pub fn set_presets(&mut self, presets: &[bsp_model::settings::ExportPreset]) {
        self.editor.set_presets(presets);
    }

    /// The keys each game records ("Keys to record"), from the settings: the key picker marks the
    /// open clip's game's others.
    pub fn set_recorded_keys(&mut self, settings: &bsp_model::settings::Settings) {
        self.editor.set_recorded_keys(|game| settings.recording_for(game).input_keys);
    }

    /// Opens clip `id` of `library` in the hidden editor, ahead of a click; the stage stays
    /// closed.
    pub fn prefetch(&mut self, library: &Library, id: ClipId) {
        if !self.is_open() {
            self.load(library, id);
        }
    }

    /// Opens the viewer on clip `id` of `library` (a card's click or Enter); a clip the library
    /// no longer holds opens nothing.
    pub fn open(&mut self, ctx: &egui::Context, library: &Library, id: ClipId) {
        if !self.is_open() {
            self.editor.enter(Mode::Viewer);
        }
        if self.load(library, id) {
            self.editor.take_over();
            self.remember_focus(ctx);
        }
    }

    /// The open clip's inspector shows `part` of what lies over it.
    pub fn customize(&mut self, part: ui_overlay::Part) {
        self.editor.customize(part);
    }

    /// The open clip stands at `at`, once it is loaded.
    pub fn seek(&mut self, at: TimeSpan) {
        self.editor.seek(at);
    }

    /// Opens Trim on clip `id` of `library` straight away (the library menu's Trim), as the page
    /// the app opened: its back button returns to the library.
    pub fn open_trim(&mut self, ctx: &egui::Context, library: &Library, id: ClipId) {
        self.open(ctx, library, id);
        if self.is_open() {
            self.editor.enter(Mode::Trim);
        }
    }

    /// Opens clip `id` in the page that stands (Previous, Next); a clip the library no longer
    /// holds opens nothing.
    pub fn step_to(&mut self, ctx: &egui::Context, library: &Library, id: ClipId) {
        if self.load(library, id) {
            self.editor.take_over();
            self.remember_focus(ctx);
        }
    }

    /// The Viewer deleted clip `id` of `library`, which still lists it: the next clip in the
    /// library's order shows, or the previous at its end; the stage closes when none is left.
    pub fn deleted(&mut self, ctx: &egui::Context, library: &Library, id: ClipId) {
        if !self.is_open() {
            return;
        }
        let (previous, next) = library.neighbours(id);
        match next.or(previous) {
            Some(other) if self.editor.mode() == Mode::Viewer => self.step_to(ctx, library, other),
            _ => self.leave(ctx),
        }
    }

    /// The focus the library had under the stage, kept while one clip replaces another.
    fn remember_focus(&mut self, ctx: &egui::Context) {
        // A clip opened over the stage keeps the focus the library had under it.
        let focus = match self.open.take() {
            Some(open) => open.focus,
            None => ctx.memory(egui::Memory::focused),
        };
        self.open = Some(Open { focus });
    }

    /// Clip `id` in the editor with the clips before and after it, unless the editor holds it as
    /// the library has it already (a prefetch); false when the library no longer holds it.
    fn load(&mut self, library: &Library, id: ClipId) -> bool {
        let Some(entry) = library.entry(id) else { return false };
        if self.editor.clip() != Some(entry) {
            let (previous, next) = library.neighbours(id);
            let around = |id: Option<ClipId>| {
                let entry = id.and_then(|id| library.entry(id))?;
                let here = library.is_here(entry.id);
                Some(Neighbour { title: words::title(&entry.sidecar), entry: entry.clone(), here })
            };
            let (previous, next) = (around(previous), around(next));
            let title = words::title(&entry.sidecar);
            let place = library.position(id);
            let clip = OpenClip { entry: entry.clone(), title, previous, next, place };
            if library.is_here(id) {
                self.editor.open(clip);
            } else {
                self.editor.open_remote(clip, (self.copies)(entry));
            }
        }
        true
    }

    /// What opens `entry`'s copy, for another player than the editor's.
    pub fn copy_of(&self, entry: &ClipEntry) -> RemoteClip {
        (self.copies)(entry)
    }

    /// Has `copies` open the copies, in place of the add-ons.
    #[cfg(test)]
    pub fn set_copies(&mut self, copies: impl Fn(&ClipEntry) -> RemoteClip + 'static) {
        self.copies = Box::new(copies);
    }

    /// Names the open clip and its neighbours again, in the language in use now.
    pub fn retitle(&mut self) {
        self.editor.retitle(|entry| ui_library::logic::words::title(&entry.sidecar));
    }

    /// Closes the stage and a prefetched clip on the way to another page; the next card opens
    /// the viewer again, and a rest on a card loads it for the viewer.
    pub fn close(&mut self) {
        self.has_closed |= self.open.take().is_some();
        self.editor.close();
        self.editor.enter(Mode::Viewer);
    }

    /// Whether anybody sees the window: while nobody does the clip's sound plays on, and no picture is
    /// made.
    pub fn set_unseen(&mut self, is_unseen: bool) {
        self.editor.set_unseen(is_unseen);
    }

    /// Whether something stands over the Viewer that has the keys for itself.
    pub fn set_covered(&mut self, is_covered: bool) {
        self.editor.set_covered(is_covered);
    }

    /// How loud the user hears clips, and what else holds for every clip the editor opens.
    pub fn set_playback(&mut self, playback: Playback) {
        self.editor.set_playback(playback);
    }

    /// The film of the open clip stands still.
    pub fn pause(&mut self) {
        self.editor.pause();
    }

    /// Lets the pictures of the open clip go; they are made anew when they are drawn next.
    pub fn forget_pictures(&mut self) {
        self.editor.forget_pictures();
    }

    /// Whether the user closed it since the last time; the app tells the add-ons.
    pub fn take_closed(&mut self) -> bool {
        std::mem::take(&mut self.has_closed)
    }

    /// The pointer left the card of clip `id`, or the library deleted it: a prefetched copy of it
    /// closes, its decoder and its file let go (module doc).
    pub fn let_go(&mut self, id: ClipId) {
        if !self.is_open() && self.editor.clip().is_some_and(|clip| clip.id == id) {
            self.editor.close();
        }
    }

    /// Mouse Back and Alt+Left follow the Back button on the overlay settings page.
    pub fn back(&mut self, ctx: &egui::Context) {
        if !self.editor.back_to_details() {
            self.leave(ctx);
        }
    }

    /// Closes the stage back to the library under it, which gets its keyboard focus back.
    fn leave(&mut self, ctx: &egui::Context) {
        let focus = self.open.as_ref().and_then(|open| open.focus);
        self.close();
        if let Some(id) = focus {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
    }

    /// What add-ons wrote into the open clip, for what the stage makes of it.
    pub fn follow(&mut self, library: &Library) {
        let id = self.editor.clip().map(|entry| entry.id);
        if let Some(entry) = id.and_then(|id| library.entry(id)) {
            self.editor.follow(entry);
        }
    }

    /// What the open clip's copies do now, for the Viewer's header (`addons::ui::copy_line`),
    /// and the app's trim of its copy, for the line over the picture (`addons::trim`).
    pub fn set_copy_lines(
        &mut self,
        line: Option<ui_editor::CopyLine>,
        job: Option<ui_editor::CopyJob>,
    ) {
        self.editor.set_copy_line(line);
        self.editor.set_copy_job(job);
    }

    /// Draws the open stage into `ui`, and the export card with the toasts above it into the
    /// room it leaves for them (UL-14); the editor's actions for the shell. `painter` draws what
    /// add-ons add, also at the note about a clip of `library` that was saved.
    pub fn show<'a>(
        &mut self,
        ui: &mut egui::Ui,
        (toasts, exports): (&mut Toasts, &mut Exports),
        (mut painter, library): (Painter<'a>, &'a Library),
    ) -> Vec<EditorAction> {
        let shown = self.editor.show(ui, toasts, Some(painter.borrowed()));
        self.wake_held_close(ui.ctx());
        exports.show_with(ui, (toasts, Notes::new(painter, library)), shown.toasts);
        shown.actions
    }

    /// A frame without the stage: the editor's finished jobs and their actions.
    pub fn poll(&mut self, ui: &mut egui::Ui, toasts: &mut Toasts) -> Vec<EditorAction> {
        let actions = self.editor.poll(ui, toasts);
        self.wake_held_close(ui.ctx());
        actions
    }

    /// A drawn pass: when the editor took the last result a close waits for, the next pass's
    /// logic closes (module doc).
    fn wake_held_close(&mut self, ctx: &egui::Context) {
        self.asked_paint = false;
        if matches!(self.exit, Exit::Holding { .. }) && !self.editor.is_busy() {
            ctx.request_repaint();
        }
    }

    /// Once per pass, in its logic, also minimized: holds a close of the window while the
    /// editor's work runs (module doc).
    pub fn hold_exit(&mut self, ctx: &egui::Context, toasts: &mut Toasts) {
        let (asked, shown_at) = ctx.input(|input| (input.viewport().close_requested(), input.time));
        if asked {
            // The clip's unsaved points are written now; the close waits for that write too.
            self.close();
        }
        let now = self.clock.now();
        let (exit, order) = next_exit(self.exit, asked, self.editor.is_busy(), now);
        self.exit = exit;
        match order {
            Order::None => {}
            Order::Cancel => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                toasts.info(shown_at, t!("closes_later"));
            }
            Order::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
        if let Exit::Holding { since } = self.exit {
            let is_hidden = ctx.input(|input| input.viewport().visible() == Some(false));
            if is_hidden && !self.asked_paint {
                self.asked_paint = true;
                ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
            }
            // Its bound; the end of the work wakes the window itself (module doc).
            let left = EXIT_HOLD - now.since(since);
            let hns = u64::try_from(left.as_hns()).unwrap_or(0);
            ctx.request_repaint_after(Duration::from_nanos(hns.saturating_mul(100)));
        }
    }
}

/// The close's next step for a pass at `now`: `asked` is a close of the window this pass,
/// `busy` the editor's running work.
fn next_exit(exit: Exit, asked: bool, busy: bool, now: Timestamp) -> (Exit, Order) {
    match exit {
        Exit::Open if asked && busy => (Exit::Holding { since: now }, Order::Cancel),
        // The user closes again: no more waiting.
        Exit::Holding { .. } if asked => (Exit::Leaving, Order::None),
        Exit::Holding { since } if !busy || now.since(since) >= EXIT_HOLD => {
            (Exit::Leaving, Order::Close)
        }
        other => (other, Order::None),
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::{TimeSpan, Timestamp};

    use super::{EXIT_HOLD, Exit, Order, next_exit};

    #[test]
    fn a_close_waits_for_the_editors_work_up_to_its_bound_and_a_second_close_goes_at_once() {
        let at = |secs: i64| Timestamp::from_hns(0) + TimeSpan::from_secs(secs);
        assert_eq!(next_exit(Exit::Open, true, false, at(1)), (Exit::Open, Order::None), "idle");
        assert_eq!(next_exit(Exit::Open, false, true, at(1)), (Exit::Open, Order::None));
        let holding = Exit::Holding { since: at(1) };
        assert_eq!(next_exit(Exit::Open, true, true, at(1)), (holding, Order::Cancel));
        assert_eq!(next_exit(holding, false, true, at(2)), (holding, Order::None), "saving");
        assert_eq!(next_exit(holding, false, false, at(2)), (Exit::Leaving, Order::Close), "saved");
        let late = at(1) + EXIT_HOLD;
        assert_eq!(next_exit(holding, false, true, late), (Exit::Leaving, Order::Close), "bound");
        assert_eq!(next_exit(holding, true, true, at(2)), (Exit::Leaving, Order::None), "again");
        assert_eq!(next_exit(Exit::Leaving, true, true, at(3)), (Exit::Leaving, Order::None));
    }
}
