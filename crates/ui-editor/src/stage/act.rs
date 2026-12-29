//! What the user asked for this frame and how the stage carries it out. Keys become [`Command`]s
//! before the parts draw ([`take_keys`]); the parts record their clicks, drags and switches as
//! [`Intent`]s; [`apply`] carries both out after the frame's widgets, so a key and its button take
//! one path.
//!
//! - **Points** stand on the frame on screen: paused, the player's cursor (a step moves it at once,
//!   before its frame arrives); playing, the frame shown. A stepper's − and + move a point one
//!   frame and show its frame. A dragged handle moves its point and the strip's popup shows the
//!   frame there. The Viewer follows the handle and the dedicated editor keeps the picture still. A
//!   drag on the strip itself scrubs the picture.
//! - **The kept part.** Playback covers the whole clip until the user sets a point. The last kept
//!   frame stops playback or Loop takes it back to the first kept frame.
//! - **Enter** saves the selection as a new clip. Replacing the source needs confirmation.
//! - **The speed** is the player's ([`ui_player::Speed`]): the segmented control picks it, ">" and
//!   "<" step it (0.75 and 1.25 times are on the keys only).
//! - **The listening level** is the player's ([`ui_player::Listening`]): the control row's mute and
//!   volume, M, Up and Down set it. A volume step or a move of the slider unmutes, as the web's
//!   video players do: the user who turns the sound up wants to hear it.
//! - **Escape**, the first that applies: in full screen the keys sheet, then a popup, the menu or
//!   a preview closes (`full`); a drag of the overlay's pad is given up, else its inspector closes
//!   (`overlay`); a drag is given up (the range goes back, UI-07); a tag or collection search
//!   closes; in full screen Trim goes back to the Viewer, staying in full screen, and the Viewer
//!   leaves full screen; then the page goes back: Trim to the Viewer it came from with its points
//!   kept (UW-07). The Viewer drops a pending cut before returning to the library. The delete question and the trim question take
//!   their own keys while they are open.
//! - **Keys in full screen** are the Viewer's with I and O, which go to Trim and set their point
//!   (`keys`, Full screen); "?" opens the keys sheet, F2 leaves full screen for the Name field. A
//!   key stops the end card's countdown and answers with its pill or the play flash (`full`).
//! - **Left and Right** on both pages ask the app for the previous or next clip in the library's
//!   order ([`EditorAction::Open`]); at either end of the library they do nothing. The next clip
//!   plays when this one played ([`super`], Playing on), on the page this one showed; Trim's
//!   unsaved points stay with the clip they were set on (UW-07).
//! - **A frame step** ("," and ".", the control row's frame buttons) pauses and shows the frame
//!   before or after.
//! - **Going to a moment** (J, L, a moment's row) lands on the frame of its landing: in the Viewer
//!   two seconds before it, in Trim on it ([`lead_in`]; `moments`, Lead-in).
//! - **A click on the picture** plays or pauses as Space does; a double-click is two clicks and
//!   switches full screen, so the playing state comes back where it was.
//! - **X** opens the Export list below its button (`presets`); while the list stands open it has
//!   the keyboard and the stage takes no key.
//! - **The end card** (`full`): the Viewer in full screen that stops on the clip's last frame
//!   shows it; its countdown or Play next opens the next clip playing.

use bsp_model::collection::Edit;
use bsp_model::time::TimeSpan;
use egui::{Context, Event, Id};
use ui_player::{Listening, Player, PlayerState, Speed};
use ui_theme::toasts::take_retry;

use super::receive::SAVE_RETRY;
use super::session::{Course, Cut, Delete, Drag, Grab};
use super::{Editor, EditorAction, Mode, files, full, mode, overlay, presets, strip};
use crate::logic::keys::{self, Command, Focus};
use crate::logic::moments;
use crate::logic::trim::TrimRange;
use crate::logic::words::Step;

/// What a part of the stage asks for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Intent {
    /// A button's command.
    Command(Command),
    /// A key's command or a click on the picture (Space's): full screen answers it with its pill
    /// or the play flash, and it stops the end card's countdown.
    Key(Command),
    /// The end card's Play next and its countdown: the next clip opens playing.
    PlayNext,
    /// A click on the strip, the frame there; or on a moment, the frame of its landing.
    Seek(TimeSpan),
    /// A press on the strip took `Grab` at the time under the pointer.
    Grab(Grab, TimeSpan, f32),
    DragTo(TimeSpan),
    DragEnd(TimeSpan),
    /// A stepper's − or +: the start moves this many frames.
    StepStart(i64),
    /// The same for the end.
    StepEnd(i64),
    Volume(usize, f32),
    Mute(usize, bool),
    /// The control row's volume or mute: what the user hears.
    Listen(Listening),
    /// A speed picked in the segmented control.
    Speed(Speed),
    /// Trim's keep switch of a track.
    Keep(usize, bool),
    /// Trim's "Snap to moments".
    Snap(bool),
    /// Trim's Loop.
    Loop(bool),
    /// The Name field's text, left or confirmed.
    RenameTo(String),
    /// A tag added (`true`) or taken off.
    Tag(String, bool),
    BatchTags(String),
    Membership(Edit),
    CreateCollection(String),
    FindTags,
    Undo,
    Favourite(bool),
    CopyFile,
    /// The Viewer's picture dragged: the clip's file leaves as a file drag.
    DragFile,
    ConfirmDelete,
    CancelDelete,
    /// "Remove input data", answered with yes.
    RemoveInput,
    /// "Save with overlay", and the Cancel of the one that runs.
    ExportOverlay,
    CancelExport,
    /// The preset at this place of the Export list (`presets`).
    Export(usize),
    /// "Edit presets…" under the Export list.
    EditPresets,
    /// Trim's "Trim this clip": its question opens.
    AskCut,
    ConfirmCut,
    CancelCut,
    /// Open the clip again (a failed or still growing file).
    Reopen,
    ShowInFolder,
    OpenFolder,
    /// The header's back button.
    Back,
    /// The header's "Try again" on the clip's failed upload.
    TryUploadAgain,
    /// Trim's Cancel: the points the user set are dropped.
    Cancel,
    /// Trim's "Save as new clip".
    SaveNew,
    /// The full screen button or a double-click on the picture.
    Fullscreen,
}

/// Applies the user's levels once the clip's tracks are known, and plays a clip that opened after
/// one that played.
pub(super) fn sync(editor: &mut Editor) {
    let Some(session) = editor.session.as_mut() else { return };
    if !session.has_levels && !editor.player.tracks().is_empty() {
        let kinds: Vec<_> = editor.player.tracks().iter().map(|track| track.info.kind).collect();
        for (track, kind) in kinds.into_iter().enumerate() {
            if let Some(level) = editor.levels.iter().find(|level| level.kind == kind) {
                editor.player.set_volume(track, level.volume);
                editor.player.set_muted(track, level.muted);
            }
        }
        session.has_levels = true;
    }
    if session.course == Course::PlayWhenReady && editor.player.state() == PlayerState::Ready {
        session.course = Course::Plays;
        editor.player.play();
    }
}

/// The frame's end: a clip that plays on and became ready in this frame's draw (the player takes
/// the decode thread's answer there, after [`sync`]) asks for the next frame, which plays it.
/// Nothing else asks for a frame of a ready, paused clip, so the next clip stood still until the
/// pointer moved.
pub(super) fn ask_to_play(editor: &Editor, ctx: &Context) {
    let Some(session) = editor.session.as_ref() else { return };
    if session.course == Course::PlayWhenReady && editor.player.state() == PlayerState::Ready {
        ctx.request_repaint();
    }
}

/// The kept part's end while playing (module doc): stop on its last frame, or with Trim's Loop go
/// round to its start. A frame that finds the player past the end, or at the file's end, puts it
/// back on the kept part's last frame.
pub(super) fn bounds(editor: &mut Editor, now: f64) {
    let Some(session) = editor.session.as_ref() else { return };
    let state = editor.player.state();
    if !matches!(state, PlayerState::Playing | PlayerState::Ended) || session.drag.is_some() {
        return;
    }
    let Some(Playing { range, .. }) = Playing::of(editor) else { return };
    let grid = session.grid;
    let is_past = state == PlayerState::Ended || editor.player.position() >= range.kept_end(&grid);
    if !is_past {
        return;
    }
    let trimming = editor.mode == Mode::Trim || session.inline_trim();
    let loops = trimming && editor.switches.loops;
    if loops {
        editor.player.seek(range.start());
        editor.player.play();
    } else {
        if state == PlayerState::Playing {
            editor.player.pause();
        }
        editor.player.seek(range.end());
        if !trimming {
            let has_next = session.neighbours[Step::Next.slot()].is_some();
            editor.full.ended(now, has_next);
        }
    }
}

/// Takes the key presses the stage answers as commands (UI-01: plain keys only, never while
/// typing; the delete question keeps its keys).
pub(super) fn take_keys(editor: &mut Editor, ctx: &Context) {
    let Some(session) = &editor.session else { return };
    let is_removing = session
        .overlay
        .as_ref()
        .is_some_and(|overlay| matches!(overlay.removal, overlay::Removal::Asking { .. }));
    let is_asking = matches!(session.delete, Delete::Asking { .. })
        || matches!(session.cut, Cut::Asking { .. })
        || is_removing;
    // The Export list has the keyboard while it stands open (`presets`, Keys).
    if is_asking || editor.list.is_open {
        return;
    }
    // egui lets go of a focused field when Escape comes in, before the stage reads the keys: the
    // field that had the keyboard last frame still owns that Escape (it puts the name back).
    let was_typing = session.name.is_editing;
    // Inside the keys the picture keeps the arrows and Delete even with no cap focused: an
    // arrow focuses a cap there (`ui_overlay::arrange`), never the next clip.
    let is_arranging = session.overlay.as_ref().is_some_and(|overlay| overlay.edit.is_in_keys());
    let focus = if ctx.text_edit_focused() || was_typing {
        Focus::Text
    } else {
        match ctx.memory(egui::Memory::focused) {
            None if is_arranging => Focus::Slider,
            None => Focus::Nothing,
            Some(id) if editor.sliders.contains(&id) => Focus::Slider,
            Some(id) if id == Id::unique(strip::SURFACE) => Focus::Nothing,
            Some(_) => Focus::Button,
        }
    };
    let map = match editor.mode {
        Mode::Viewer => keys::viewer_command,
        Mode::Trim => keys::trim_command,
    };
    let is_viewer = editor.mode == Mode::Viewer;
    let intents = &mut editor.intents;
    if is_viewer
        && session.organizer.undo.is_some()
        && focus != Focus::Text
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Z))
    {
        intents.push(Intent::Undo);
    }
    ctx.input_mut(|input| {
        input.events.retain(|event| {
            let typed = match event {
                Event::Text(text) if text == "#" && is_viewer && focus != Focus::Text => {
                    intents.push(Intent::FindTags);
                    return false;
                }
                Event::Text(text) => keys::typed(text, focus),
                // Ctrl+C reaches egui as a copy: in the Viewer it copies the clip's file
                // (`Action::CopyFile`); a text field copies its own text.
                Event::Copy if is_viewer && focus != Focus::Text => {
                    intents.push(Intent::CopyFile);
                    return false;
                }
                _ => None,
            };
            if let Some(command) = typed {
                intents.push(Intent::Key(command));
                return false;
            }
            let Event::Key { key, pressed: true, repeat, modifiers, .. } = event else {
                return true;
            };
            let Some(command) = map(*key, *modifiers, focus) else { return true };
            let repeats =
                matches!(command, Command::Step(_) | Command::Jump(_) | Command::Volume(_));
            if !*repeat || repeats {
                intents.push(Intent::Key(command));
            }
            false
        });
    });
}

/// Carries out this frame's intents.
pub(super) fn apply(editor: &mut Editor, ctx: &Context) {
    if take_retry(ctx, Id::unique(SAVE_RETRY)) {
        editor.intents.push(Intent::SaveNew);
    }
    let now = ctx.input(|input| input.time);
    let mut intents = std::mem::take(&mut editor.intents);
    for intent in intents.drain(..) {
        match intent {
            Intent::Command(command) => run(editor, command),
            Intent::Key(command) => {
                editor.full.stop();
                let before = (editor.mode, editor.player.position());
                run(editor, command);
                if editor.fullscreen.is_on {
                    full::answer(editor, command, before, now);
                }
            }
            Intent::PlayNext => full::play_next(editor),
            Intent::Volume(track, volume) => {
                editor.player.set_volume(track, volume);
                files::remember(editor, track);
            }
            Intent::Mute(track, is_muted) => {
                editor.player.set_muted(track, is_muted);
                files::remember(editor, track);
            }
            Intent::Listen(listening) => editor.player.set_listening(listening),
            Intent::Speed(speed) => editor.player.set_speed(speed),
            Intent::Snap(is_on) => editor.switches.snaps = is_on,
            Intent::Loop(is_on) => editor.switches.loops = is_on,
            Intent::ConfirmDelete => files::delete(editor),
            Intent::RemoveInput => overlay::remove(editor),
            Intent::ExportOverlay => overlay::export::start(editor, ctx),
            Intent::CancelExport => overlay::export::cancel(editor),
            Intent::Export(at) => presets::ask(editor, at),
            Intent::EditPresets => editor.actions.push(EditorAction::EditPresets),
            Intent::AskCut => files::ask_cut(editor),
            Intent::ConfirmCut => files::cut(editor),
            Intent::RenameTo(title) => files::rename(editor, &title),
            Intent::Tag(tag, is_added) => {
                files::tags(editor, std::iter::once(tag.as_str()), is_added);
            }
            Intent::BatchTags(tags) => files::tags(editor, tags.split([',', ';', '\n']), true),
            Intent::Favourite(is_favourite) => files::favourite(editor, is_favourite),
            Intent::SaveNew => files::save_new(editor),
            Intent::Back => mode::back(editor),
            Intent::TryUploadAgain => {
                let clip = editor.session.as_ref().map(|session| session.entry.id);
                editor.actions.extend(clip.map(EditorAction::TryUploadAgain));
            }
            Intent::Fullscreen => editor.fullscreen.set(!editor.fullscreen.is_on),
            Intent::FindTags => organize(editor, true),
            Intent::Membership(edit) => membership(editor, edit, true),
            Intent::CreateCollection(path) => {
                if let Some(session) = editor.session.as_mut() {
                    session.organizer.undo = None;
                    editor
                        .actions
                        .push(EditorAction::CreateCollection { clip: session.entry.id, path });
                }
            }
            Intent::Undo => undo(editor),
            Intent::ShowInFolder
            | Intent::OpenFolder
            | Intent::Reopen
            | Intent::CopyFile
            | Intent::DragFile => {
                files::file(editor, &intent);
            }
            other => points(editor, &other),
        }
    }
    // The vector keeps its room for the next frame.
    editor.intents = intents;
    overlay::tick(editor, ctx);
}

fn organize(editor: &mut Editor, tags: bool) {
    if let Some(session) = editor.session.as_mut() {
        if editor.fullscreen.is_on {
            editor.fullscreen.set(false);
        }
        editor.mode = Mode::Viewer;
        session.organizer.open(tags);
    }
}

fn undo(editor: &mut Editor) {
    match editor.session.as_mut().and_then(|s| s.organizer.undo.take()) {
        Some(super::viewer::Undo::Tags(tags)) => files::set_tags(editor, tags),
        Some(super::viewer::Undo::Membership(edit)) => membership(editor, edit, false),
        None => {}
    }
}

/// Queue one change and keep the inverse edit for Undo.
fn membership(editor: &mut Editor, edit: Edit, remember: bool) {
    if let Some(session) = editor.session.as_mut() {
        session.organizer.undo =
            remember.then(|| super::viewer::Undo::Membership(super::viewer::reverse(edit)));
        editor.actions.push(EditorAction::Membership { clip: session.entry.id, edit });
    }
}

/// F toggles the clip's star.
fn turn_favourite(editor: &mut Editor) {
    let Some(session) = editor.session.as_ref() else { return };
    let is_favourite = !session.is_favourite();
    files::favourite(editor, is_favourite);
}

fn run(editor: &mut Editor, command: Command) {
    let mode = editor.mode;
    if matches!(command, Command::SetIn | Command::SetOut) && editor.fullscreen.is_on {
        // I and O on the full-screen Viewer go to Trim first (module doc, Keys in full screen).
        mode::trim(editor);
    }
    let here = here(editor);
    let Some(playing) = Playing::of(editor) else { return };
    let range = playing.range;
    let Some(session) = editor.session.as_mut() else { return };
    let grid = session.grid;
    match command {
        Command::TogglePlay if editor.player.state() == PlayerState::Playing => {
            editor.player.pause();
        }
        Command::TogglePlay => {
            if here < range.start() || here >= range.end() {
                editor.player.seek(range.start());
            }
            editor.player.play();
        }
        Command::Step(frames) => {
            editor.player.step(i32::try_from(frames).unwrap_or(0));
            let at = editor.player.position();
            if playing.within(at) != at {
                editor.player.seek(playing.within(at));
            }
        }
        Command::Jump(seconds) => {
            let at = here + TimeSpan::from_secs(seconds);
            editor.player.seek(playing.within(at));
        }
        Command::PreviousMoment | Command::NextMoment => {
            let lead = lead_in(editor.mode);
            let to = if command == Command::NextMoment {
                moments::next(&session.moments, here, lead)
            } else {
                moments::previous(&session.moments, here, lead)
            };
            if let Some(at) = to {
                editor.player.seek(playing.within(grid.snap(at)));
            }
        }
        Command::SetIn | Command::SetOut if editor.player.clip().is_some() => {
            session.begin_edit(mode);
            if command == Command::SetIn {
                session.range.set_in(here, &grid);
            } else {
                session.range.set_out(here, &grid);
            }
        }
        Command::Save if editor.mode == Mode::Trim || session.inline_trim() => {
            files::save_new(editor);
        }
        Command::Delete if session.delete == Delete::Idle && session.cut == Cut::Idle => {
            editor.player.pause();
            session.delete = Delete::Asking { is_new: true };
        }
        Command::Rename => {
            // The Name field stands in the Viewer's side panel, outside full screen.
            if editor.fullscreen.is_on {
                editor.fullscreen.set(false);
                editor.mode = Mode::Viewer;
            }
            session.name.wants_focus = true;
        }
        Command::Keys => editor.full.sheet = editor.fullscreen.is_on && !editor.full.sheet,
        Command::Favourite => turn_favourite(editor),
        Command::Trim => mode::trim(editor),
        Command::Overlay => overlay::toggle(editor),
        Command::Collect => organize(editor, false),
        Command::Export => presets::open(editor),

        Command::SetIn | Command::SetOut | Command::Delete | Command::Save => {}
        Command::Previous | Command::Next => neighbour(editor, command),
        Command::Volume(_) | Command::Mute | Command::Faster | Command::Slower => {
            listen(&mut editor.player, command);
        }
        Command::Escape => escape(editor),
    }
}

fn neighbour(editor: &mut Editor, command: Command) {
    let Some(session) = editor.session.as_ref() else { return };
    let step = if command == Command::Previous { Step::Previous } else { Step::Next };
    if let Some(neighbour) = session.neighbours[step.slot()].as_ref() {
        editor.plays_on = editor.player.state() == PlayerState::Playing;
        editor.actions.push(EditorAction::Open(neighbour.entry.id));
    }
}

/// The listening level and the speed (module doc).
fn listen(player: &mut Player, command: Command) {
    let listening = player.listening();
    match command {
        Command::Volume(steps) => {
            let volume = listening.volume + f32::from(steps) * Listening::STEP;
            player.set_listening(Listening { muted: false, ..listening }.with_volume(volume));
        }
        Command::Mute => player.set_listening(Listening { muted: !listening.muted, ..listening }),
        Command::Faster => player.set_speed(player.speed().faster()),
        Command::Slower => player.set_speed(player.speed().slower()),
        _ => {}
    }
}

/// Escape (module doc): the first of the full-screen sheet and popups, the overlay's drag and
/// inspector, a drag, a tag or collection search, full-screen Trim, full screen and the page.
fn escape(editor: &mut Editor) {
    if editor.full.escape() {
        return;
    }
    if editor.layers.escape() {
        return;
    }
    let Some(session) = editor.session.as_mut() else { return };
    if overlay::escape(session, &mut editor.overlay_defaults) {
        return;
    }
    if let Some(drag) = session.drag.take() {
        session.range = drag.before;
        session.legacy = drag.was_legacy;
        if editor.mode == Mode::Viewer {
            editor.player.seek(drag.position);
        }
        return;
    }
    if session.organizer.picking() {
        session.organizer.close();
        return;
    }
    if editor.fullscreen.is_on {
        if editor.mode == Mode::Trim {
            editor.mode = Mode::Viewer;
        } else {
            editor.fullscreen.set(false);
        }
        return;
    }
    if editor.mode == Mode::Viewer && session.inline_trim() {
        session.cancel();
        editor.drafts.remove(&session.entry.id);
        return;
    }
    mode::back(editor);
}

/// The strip's presses, the steppers and Trim's switches.
fn points(editor: &mut Editor, intent: &Intent) {
    let Some(playing) = Playing::of(editor) else { return };
    let Some(session) = editor.session.as_mut() else { return };
    let grid = session.grid;
    match intent {
        Intent::Seek(at) => editor.player.seek(playing.within(grid.snap(*at))),
        Intent::Grab(grab, at, offset) => {
            if *grab != Grab::Scrub && editor.mode == Mode::Viewer {
                editor.player.pause();
            }
            session.drag = Some(Drag {
                grab: *grab,
                before: session.range,
                was_legacy: session.legacy,
                position: editor.player.position(),
                offset: *offset,
            });
            if *grab != Grab::Scrub {
                session.begin_edit(editor.mode);
            }
            drag_to(editor, *at);
        }
        Intent::DragTo(at) => drag_to(editor, *at),
        Intent::DragEnd(at) => {
            let at = *at;
            drag_to(editor, at);
            let Some(session) = editor.session.as_mut() else { return };
            match session.drag.take().map(|drag| drag.grab) {
                Some(Grab::Scrub) => editor.player.seek(playing.within(grid.snap(at))),
                Some(Grab::Start) if editor.mode == Mode::Viewer => {
                    editor.player.seek(session.range.start());
                }
                Some(Grab::End) if editor.mode == Mode::Viewer => {
                    editor.player.seek(session.range.end());
                }
                _ => {}
            }
        }
        Intent::StepStart(frames) | Intent::StepEnd(frames) => {
            session.begin_edit(editor.mode);
            let is_start = matches!(intent, Intent::StepStart(_));
            if is_start {
                session.range.step_in(*frames, &grid);
            } else {
                session.range.step_out(*frames, &grid);
            }
            let shown = if is_start { session.range.start() } else { session.range.end() };
            editor.player.seek(shown);
        }
        Intent::Keep(track, is_kept) => {
            if let Some(kept) = session.keep.get_mut(*track) {
                *kept = *is_kept;
            }
        }
        Intent::Cancel => {
            session.cancel();
            editor.drafts.remove(&session.entry.id);
            if editor.mode == Mode::Trim {
                mode::back(editor);
            }
        }
        Intent::CancelDelete => session.delete = Delete::Idle,
        Intent::CancelCut => session.cut = Cut::Idle,
        _ => {}
    }
}

/// Moves what the drag holds to `at` (module doc, Points).
fn drag_to(editor: &mut Editor, at: TimeSpan) {
    let Some(playing) = Playing::of(editor) else { return };
    let Some(session) = editor.session.as_mut() else { return };
    let Some(drag) = session.drag else { return };
    let grid = session.grid;
    match drag.grab {
        Grab::Start => {
            session.range.drag_in(at, &grid);
        }
        Grab::End => {
            // The handle stands at the kept part's end, the out frame's end: half a frame back
            // puts the out frame under it.
            let half = TimeSpan::from_hns(grid.frame().as_hns() / 2);
            session.range.drag_out(at - half, &grid);
        }
        Grab::Scrub => editor.player.scrub(playing.within(grid.snap(at))),
    }
    if editor.mode == Mode::Viewer && drag.grab != Grab::Scrub {
        let point =
            if drag.grab == Grab::Start { session.range.start() } else { session.range.end() };
        editor.player.scrub(point);
    }
}

/// Playback follows the selection. Seeking can reach every frame of the original.
#[derive(Clone, Copy, Debug)]
struct Playing {
    range: TrimRange,
    seekable: (TimeSpan, TimeSpan),
}

impl Playing {
    fn of(editor: &Editor) -> Option<Self> {
        let session = editor.session.as_ref()?;
        let range = match editor.mode {
            Mode::Viewer if !session.inline_trim() => session.whole(),
            Mode::Trim | Mode::Viewer => session.range,
        };
        Some(Self { range, seekable: (TimeSpan::ZERO, session.grid.last()) })
    }

    fn within(self, at: TimeSpan) -> TimeSpan {
        at.clamp(self.seekable.0, self.seekable.1)
    }
}

/// How far before a moment going to it lands on `mode`'s page (`moments`, Lead-in).
pub(super) fn lead_in(mode: Mode) -> TimeSpan {
    match mode {
        Mode::Viewer => moments::LEAD_IN,
        Mode::Trim => TimeSpan::ZERO,
    }
}

/// Where a point set now stands (module doc, Points).
fn here(editor: &Editor) -> TimeSpan {
    let shown = editor.player.shown().map(|shown| shown.at);
    match editor.player.state() {
        PlayerState::Playing => shown.unwrap_or_else(|| editor.player.position()),
        _ => editor.player.position(),
    }
}
