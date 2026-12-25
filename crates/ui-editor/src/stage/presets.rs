//! The Export list on the stage: Export at the foot of the details card, between Cancel and "Trim
//! this clip" in Trim's control row, and in the full-screen title row, each opening the same list
//! below it (`ui_widgets::controls::menu`): the head line with what is taken, one entry per preset
//! with what it becomes and its digit, "Edit presets…" and the note that it re-encodes a copy. Its
//! head comes from `logic::export::presets`, each entry's columns from
//! `bsp_model::settings::columns`.
//!
//! - **Keys.** X opens the list below its button with the first entry focused (in full screen it
//!   brings the chrome back first, since the list stands under the title row); a digit picks a
//!   preset, the arrows and Enter move and choose, Escape closes it. While it stands open the
//!   stage's own keys rest, so Left, Enter or Space never reach the page behind it. A typed "x"
//!   in the Name field or a tag is text (UI-01: the key map gives nothing while a text field has
//!   the keyboard).
//! - **What a pick asks.** With a selection, both views export the kept part and tracks.
//!   Otherwise the Viewer exports the full clip with the listening mix. The list is built
//!   only while open.
//! - **When it cannot run** ([`blocker`]) the button rests with its reason: the clip is only on a
//!   copy, being deleted or cut, not readable or still opening.

use bsp_model::settings::{Columns, Taken, columns};
use egui::{Response, Ui};
use ui_player::PlayerState;
use ui_widgets::controls::menu::{self, Entry, Menu, Pick};

use super::act::Intent;
use super::session::{Cut, Delete};
use super::{Editor, EditorAction, Mode, Stage};
use crate::logic::export::presets::{self, NOTE, Part};

/// The last entry of the list: Settings, Export.
const EDIT_PRESETS: &str = "Edit presets\u{2026}";

/// The button's tooltip with its key.
pub(super) const TIP: &str = "Export (X)";

/// The list's state across frames.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct List {
    /// X asked for it: it opens below its button the next time the button is drawn.
    pub asked: bool,
    /// It stood open after the last frame: the stage's keys rest (module doc).
    pub is_open: bool,
}

/// Why the list cannot run now; `None` when it can (module doc).
pub(super) fn blocker(editor: &Editor) -> Option<&'static str> {
    let session = editor.session.as_ref()?;
    if editor.remote.is_some() {
        return Some("The video is not on this PC.");
    }
    if session.delete == Delete::Writing {
        return Some("The clip is being deleted.");
    }
    if session.cut == Cut::Writing {
        return Some("The clip is being trimmed.");
    }
    match editor.player.state() {
        PlayerState::Failed(_) => Some("This clip cannot be read, so it cannot be exported."),
        PlayerState::Empty | PlayerState::Loading => Some("The clip is still opening."),
        PlayerState::Ready | PlayerState::Playing | PlayerState::Ended => None,
    }
}

/// What the page takes: the part, its gains per track and Trim's points (`None`: the whole clip).
fn taken(
    mode: Mode,
    session: &super::session::Session,
    player: &ui_player::Player,
) -> (Part, Vec<u16>, Option<bsp_model::clip::Trim>) {
    match mode {
        Mode::Viewer if !session.inline_trim() => {
            let levels = player.tracks().iter().map(|track| (track.volume, track.muted));
            (Part::Whole(session.duration()), presets::viewer_gains(levels), None)
        }
        Mode::Trim | Mode::Viewer => {
            let grid = session.grid;
            let part = Part::Kept(session.range.kept(&grid));
            (part, presets::trim_gains(&session.keep), session.range.to_saved(&grid))
        }
    }
}

/// The list of `owner`, the button that opens it (module doc); `clicked` is that button's click.
/// Picks become intents.
pub(super) fn list(ui: &Ui, stage: &mut Stage<'_>, owner: &Response, clicked: bool) {
    let asked = std::mem::take(&mut stage.list.asked);
    if !(clicked || asked || menu::is_open(ui, owner)) {
        stage.list.is_open = false;
        return;
    }
    let (part, gains, _) = taken(stage.mode, stage.session, stage.player);
    let sidecar = &stage.session.entry.sidecar;
    let facts = presets::facts(sidecar, part, &gains);
    let taken = Taken::One(facts);
    let choices: Vec<Columns> =
        stage.presets.iter().map(|preset| columns(preset, &taken)).collect();
    let kinds: Vec<_> = sidecar.audio.iter().map(|track| track.kind).collect();
    let [left, right] = presets::head(part, &kinds, &gains);
    let entries: Vec<Entry<'_>> = stage
        .presets
        .iter()
        .zip(&choices)
        .zip(1_u8..)
        .map(|((preset, choice), digit)| {
            let entry = Entry::item(preset.label()).columns(&choice.picture, &choice.size);
            match &choice.why {
                Some(why) => entry.digit(digit).disabled_because(why),
                None => entry.digit(digit),
            }
        })
        .chain([Entry::Separator, Entry::item(EDIT_PRESETS)])
        .collect();
    let shown = Menu::new(&entries).head(&left, &right).note(NOTE);
    if clicked {
        menu::toggle_below(ui, owner);
    } else if asked {
        menu::open_below(ui, owner);
        ui_widgets::focus::use_keyboard(ui.ctx());
    }
    let pick = menu::show(ui, owner, &shown);
    stage.list.is_open = menu::is_open(ui, owner);
    match pick {
        Some(Pick { entry, sub: None }) if entry < choices.len() => {
            stage.intents.push(Intent::Export(entry));
        }
        Some(Pick { sub: None, .. }) => stage.intents.push(Intent::EditPresets),
        Some(Pick { sub: Some(_), .. }) | None => {}
    }
}

/// The user picked the preset at `at`: the export of what the page takes (module doc).
pub(super) fn ask(editor: &mut Editor, at: usize) {
    let Some(session) = editor.session.as_ref() else { return };
    let Some(preset) = editor.presets.get(at) else { return };
    let (_, gains, range) = taken(editor.mode, session, &editor.player);
    let clip = session.entry.id;
    editor.actions.push(EditorAction::Export { clip, range, preset: preset.id.clone(), gains });
}

/// X (module doc): the list opens below its button the next time it is drawn; nothing while it
/// cannot run.
pub(super) fn open(editor: &mut Editor) {
    if blocker(editor).is_some() {
        return;
    }
    editor.list.asked = true;
    if editor.fullscreen.is_on {
        editor.full.bring_back();
    }
}
