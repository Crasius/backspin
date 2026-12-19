//! What the user asks of the open clip's files, from the headers, the side panels, Trim's control
//! row and the keys: write the kept part as a new clip (Save as new clip), cut the clip's own file
//! down to it (Trim this clip), rename, add or remove a tag, add to or remove from the favourites,
//! delete, copy the file, show it in its folder; and the track levels kept for the next clips.
//!
//! Trim saves in two ways and no third: a start and an end are in a file or nowhere.
//! - **Save as new clip** (Enter) is the lossless export of the kept part to a new file beside the
//!   source with the audio tracks whose keep switch is on. The source stays as it is.
//! - **Both carry the input layer**: the cut of the clip's input track and the overlay's look go
//!   with the kept part, so the new clip's layer still switches on and off.
//! - **Trim this clip** replaces the clip's own video with the same lossless cut ([`Op::Cut`]):
//!   what lies outside the kept part, and a track whose keep switch is off, is gone for good. It
//!   asks once ([`super::dialog`]), and the player lets go of the file while it is written. The
//!   clip opens again afterwards: cut when it worked, as it was when it failed.
//!
//! **A clip only on a copy** has no video here to save from: both saves make their plan as for a
//! file and hand it to the app ([`super::on_copy`]), which gets the video, saves and sends the
//! result up again.
//!
//! The writes run one at a time on the app's workers ([`super::jobs`]); what shows meanwhile is
//! pending (a new name dimmed, the favourite and the tags as asked) until the write lands or
//! fails.

use bsp_model::clip::Label;
use bsp_model::clip::tags;
use bsp_model::ids::ClipId;
use ui_player::PlayerState;

use super::act::Intent;
use super::jobs::{self, Op};
use super::on_copy::{self, CopySave};
use super::receive::Saving;
use super::session::{Cut, Delete};
use super::{Editor, EditorAction, TrackLevel, overlay};
use crate::logic::export::{CutPlan, ExportPlan, Made, verdict};

/// Why neither of Trim's saves can run now; `None` when they can.
pub(super) fn export_blocker(editor: &Editor) -> Option<&'static str> {
    let session = editor.session.as_ref()?;
    if on_copy::is_busy(editor) {
        return Some(on_copy::BUSY);
    }
    if session.delete == Delete::Writing {
        return Some("The clip is being deleted.");
    }
    if session.cut == Cut::Writing {
        return Some("The clip is being trimmed.");
    }
    if editor.exports.is_exporting(session.entry.id) {
        // The export reads the clip's file until it ends; a cut would pull it away.
        return Some("The clip is being saved with the overlay. Wait for it or cancel it.");
    }
    match editor.player.state() {
        PlayerState::Failed(_) => {
            return Some("This clip cannot be read, so nothing can be saved from it.");
        }
        PlayerState::Empty | PlayerState::Loading => return Some("The clip is still opening."),
        PlayerState::Ready | PlayerState::Playing | PlayerState::Ended => {}
    }
    if editor.player.clip().is_some_and(|clip| clip.truncated) {
        return Some(
            "This recording is still being written or ended early. Trim it once it is complete.",
        );
    }
    if session.range.is_full(&session.grid) {
        return Some("Move the start or the end first: a save keeps the part between them.");
    }
    None
}

/// One flag per audio track of the open clip's file: Trim's keep switches.
fn keep_audio(editor: &Editor) -> Vec<bool> {
    let Some(session) = editor.session.as_ref() else { return Vec::new() };
    let tracks = editor.player.tracks().len().max(session.entry.sidecar.audio.len());
    (0..tracks).map(|track| session.keep.get(track).copied().unwrap_or(true)).collect()
}

/// "Trim this clip": the question opens (module doc). Nothing is written yet.
pub(super) fn ask_cut(editor: &mut Editor) {
    if editor.saving.is_some() || export_blocker(editor).is_some() {
        return;
    }
    let Some(session) = editor.session.as_mut() else { return };
    if session.delete != Delete::Idle || session.cut != Cut::Idle {
        return;
    }
    editor.player.pause();
    session.drag = None;
    session.cut = Cut::Asking { is_new: true };
}

/// The user said yes: the clip's video is cut down to the kept part (module doc). The player lets
/// go of the file first; it takes the keep switches as they stand now.
pub(super) fn cut(editor: &mut Editor) {
    if editor.saving.is_some() || export_blocker(editor).is_some() {
        if let Some(session) = editor.session.as_mut() {
            session.cut = Cut::Idle;
        }
        return;
    }
    let keep_audio = keep_audio(editor);
    let Some(session) = editor.session.as_mut() else { return };
    let sidecar = &session.entry.sidecar;
    let plan = CutPlan::new(sidecar, (session.range, &session.grid), keep_audio, editor.env.labels);
    editor.drafts.remove(&session.entry.id);
    // The look the user set goes into the sidecar before the cut rewrites it.
    overlay::flush(editor, true);
    let Some(session) = editor.session.as_mut() else { return };
    if editor.remote.is_some() {
        // The app cuts it (module doc); the copy plays on until then.
        session.cut = Cut::Idle;
        let save = CopySave::Cut(Box::new(plan));
        editor.actions.push(EditorAction::TrimCopy { clip: session.entry.id, save });
        return;
    }
    session.cut = Cut::Writing;
    editor.player.close();
    editor.writes.push(&session.entry, Op::Cut(plan), (&editor.env.spawner, &editor.done));
}

/// Save as new clip: the kept part as a new clip beside the source, with the tracks whose keep
/// switch is on.
pub(super) fn save_new(editor: &mut Editor) {
    if editor.saving.is_some() || export_blocker(editor).is_some() {
        return;
    }
    let keep_audio = keep_audio(editor);
    let Some(session) = editor.session.as_ref() else { return };
    let clock = editor.env.clock.as_ref();
    let created = clock.wall_now();
    let local = created.with_offset_minutes(editor.env.utc_offset_minutes);
    let made = Made { id: ClipId::new(clock), created, local };
    let sidecar = &session.entry.sidecar;
    let source = (sidecar, session.entry.video_path.as_path());
    let mut plan = ExportPlan::new(
        source,
        (session.range, &session.grid),
        keep_audio,
        made,
        editor.env.labels,
    );
    if let Some(tags) = &session.pending_tags {
        plan.sidecar.tags.clone_from(tags);
    }
    if let Some(overlay) = &session.overlay {
        // The look as the user has it now, also while its write is on its way.
        plan.sidecar.overlay.clone_from(&overlay.own);
    }
    if editor.remote.is_some() {
        let save = CopySave::New(Box::new(plan));
        editor.actions.push(EditorAction::TrimCopy { clip: session.entry.id, save });
        return;
    }
    editor.saving =
        Some(Saving { source: session.entry.clone(), label: plan.source_label.clone() });
    let jobs = (&editor.env.spawner, &editor.done);
    let source = (session.entry.id, session.entry.video_path.as_path());
    jobs::save(source, plan, &editor.env.files, jobs);
}

/// Deletes the clip for good, after its label (DT-10). The player lets go of the
/// file first.
pub(super) fn delete(editor: &mut Editor) {
    let Some(session) = editor.session.as_mut() else { return };
    session.delete = Delete::Writing;
    editor.player.close();
    let label = verdict(&session.entry.sidecar, Label::Deleted, editor.env.labels);
    editor.writes.push(&session.entry, Op::Delete(label), (&editor.env.spawner, &editor.done));
}

pub(super) fn rename(editor: &mut Editor, title: &str) {
    let Some(session) = editor.session.as_mut() else { return };
    let title = title.trim();
    if title.is_empty() || title == session.shown_title() {
        return;
    }
    session.pending_title = Some(title.to_owned());
    editor.writes.push(
        &session.entry,
        Op::Rename(title.to_owned()),
        (&editor.env.spawner, &editor.done),
    );
}

/// Adds the tag `raw` names, or takes it off with `is_added` false.
pub(super) fn tags<'a>(editor: &mut Editor, raw: impl Iterator<Item = &'a str>, is_added: bool) {
    let Some(session) = editor.session.as_mut() else { return };
    let before = session.tags().to_vec();
    let change = if is_added { tags::with_tag } else { tags::without_tag };
    let after = raw.fold(before.clone(), change);
    if after == before {
        return;
    }
    session.organizer.undo = Some(super::viewer::Undo::Tags(before));
    set_tags(editor, after);
}

pub(super) fn set_tags(editor: &mut Editor, after: Vec<String>) {
    let Some(session) = editor.session.as_mut() else { return };
    session.pending_tags = Some(after.clone());
    editor.writes.push(&session.entry, Op::Tags(after), (&editor.env.spawner, &editor.done));
}

/// Adds the clip to the favourites or takes it out.
pub(super) fn favourite(editor: &mut Editor, is_favourite: bool) {
    let Some(session) = editor.session.as_mut() else { return };
    if session.is_favourite() == is_favourite {
        return;
    }
    session.pending_favourite = Some(is_favourite);
    let op = Op::Favourite(is_favourite);
    editor.writes.push(&session.entry, op, (&editor.env.spawner, &editor.done));
}

/// The ways out of a state about the clip's file, the header's file buttons and the Viewer's
/// picture drag.
pub(super) fn file(editor: &mut Editor, intent: &Intent) {
    let Some(session) = editor.session.as_mut() else { return };
    let path = &session.entry.video_path;
    match intent {
        Intent::Reopen => {
            session.has_levels = false;
            editor.opens += 1;
            editor.player.open(path);
        }
        Intent::OpenFolder => {
            let folder = path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
            editor.actions.push(EditorAction::OpenFolder(folder));
        }
        Intent::CopyFile => editor.actions.push(EditorAction::CopyFile(path.clone())),
        Intent::DragFile => editor.actions.push(EditorAction::DragFile(path.clone())),
        _ => editor.actions.push(EditorAction::ShowInFolder(path.clone())),
    }
}

/// Keeps the level of `track`'s kind for the next clips.
pub(super) fn remember(editor: &mut Editor, track: usize) {
    let Some(entry) = editor.player.tracks().get(track) else { return };
    let level = TrackLevel { kind: entry.info.kind, volume: entry.volume, muted: entry.muted };
    match editor.levels.iter_mut().find(|known| known.kind == level.kind) {
        Some(known) => *known = level,
        None => editor.levels.push(level),
    }
}
