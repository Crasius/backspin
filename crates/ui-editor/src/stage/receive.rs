//! What the stage does with a finished job (module doc of [`super::jobs`]): the frame count moves
//! the points onto the exact grid, a strip goes to the GPU, a new clip from Trim toasts and joins
//! the library, a write updates the clip or is reported with its reason and the clip's folder
//! (UW-01, UW-03), and a clip whose video was cut opens again from its new file. Only the user's
//! own actions toast (UW-02): a strip that fails is logged.

use bsp_model::clip::Label;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::{Context, Id};
use ui_base::platform::open_folder_action;
use ui_theme::toasts::{ToastAction, Toasts, WaysOut};

use super::jobs::{Done, Op, OpKind, Written};
use super::session::{Cut, Delete};
use super::{Editor, EditorAction, Tick, overlay};

/// The Retry of a "Save as new clip" that failed.
pub(super) const SAVE_RETRY: &str = "editor save retry";

/// The new clip being written: its source, and the label the source earns once it lands.
pub(super) struct Saving {
    pub source: ClipEntry,
    pub label: Option<Label>,
}

/// Takes every finished job.
pub(super) fn receive(editor: &mut Editor, ctx: &Context, toasts: &mut Toasts, tick: Tick) {
    while let Ok(done) = editor.inbox.try_recv() {
        match done {
            Done::Facts { id, frames } => {
                if let (Some(session), Some(frames)) = (editor.session.as_mut(), frames)
                    && session.entry.id == id
                {
                    session.counted(frames);
                }
            }
            Done::Strip { key, result } => {
                editor.strips.arrived(ctx, key, result, (tick.pass, tick.now));
            }
            Done::First { key, result } => {
                editor.firsts.arrived(ctx, key, result, (tick.pass, tick.now));
            }
            Done::Saved { source, result } => saved(editor, source, result, toasts, tick.now),
            Done::Wrote { id, op, result } => wrote(editor, id, op, result, toasts, tick.now),
            Done::Exported { source, result } => {
                overlay::export::ended(editor, source, result, (toasts, tick.now));
            }
            Done::Input { id, arrived } => overlay::arrived(editor, id, arrived),
        }
    }
}

fn saved(
    editor: &mut Editor,
    source: ClipId,
    result: Result<Box<ClipEntry>, String>,
    toasts: &mut Toasts,
    now: f64,
) {
    let Some(saving) = editor.saving.take().filter(|saving| saving.source.id == source) else {
        return;
    };
    let folder =
        saving.source.video_path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    match result {
        Ok(entry) => {
            toasts.success(now, "Saved as a new clip.", Some(open_folder_action(folder)));
            if let Some(label) = saving.label {
                let current = editor.session.as_ref().map(|session| &session.entry);
                let entry = current.filter(|entry| entry.id == source).unwrap_or(&saving.source);
                editor.writes.push(entry, Op::Label(label), (&editor.env.spawner, &editor.done));
            }
            editor.actions.push(EditorAction::Saved(*entry));
        }
        Err(reason) => {
            let ways = WaysOut::new(ToastAction::retry(Id::unique(SAVE_RETRY)))
                .and(open_folder_action(folder));
            toasts.error(now, format!("The new clip was not saved. {reason}"), ways);
        }
    }
}

fn wrote(
    editor: &mut Editor,
    id: ClipId,
    op: OpKind,
    result: Result<Written, String>,
    toasts: &mut Toasts,
    now: f64,
) {
    let more_tags = op == OpKind::Tags && editor.writes.tags_queued(id);
    editor.writes.finished(id, &result, (&editor.env.spawner, &editor.done));
    let is_open = editor.session.as_ref().is_some_and(|session| session.entry.id == id);
    let title = editor.session.as_ref().filter(|_| is_open).map(|session| session.title.clone());
    let named =
        title.map_or_else(|| "the clip".to_owned(), |title| format!("\u{201c}{title}\u{201d}"));
    let folder = folder_of(editor, id);
    match result {
        Ok(Written::Entry(entry)) if op == OpKind::Cut => {
            toasts.success(now, format!("Trimmed {named}."), None);
            if is_open {
                editor.reopen(ClipEntry::clone(&entry));
            }
            editor.actions.push(EditorAction::Updated(*entry));
        }
        Ok(Written::Entry(entry)) => {
            if let Some(session) = editor.session.as_mut().filter(|_| is_open) {
                if !more_tags {
                    session.settled(op);
                }
                session.updated(ClipEntry::clone(&entry));
                match op {
                    OpKind::Overlay => overlay::settled(session, true),
                    OpKind::RemoveInput => {
                        overlay::removed(session, true);
                        toasts.success(now, format!("Removed the input data of {named}."), None);
                    }
                    _ => {}
                }
            }
            editor.actions.push(EditorAction::Updated(*entry));
        }
        Ok(Written::Deleted(outcome)) if outcome.deleted.contains(&id) => {
            toasts.success(now, format!("Deleted {named} permanently."), None);
            if is_open {
                editor.session = None;
                editor.strips.clear();
                editor.firsts.clear();
            }
            editor.actions.push(EditorAction::Deleted(id));
        }
        Ok(Written::Deleted(_)) => {
            // The user's delete keeps a clip only when Windows kept a file of it.
            let text = format!("Windows kept {named}. Another program may have its files open.");
            toasts.error(now, text, WaysOut::new(open_folder_action(folder)));
            reopen_unchanged(editor, is_open);
        }
        Err(reason) => {
            let text = match op {
                OpKind::Rename => format!("Could not rename {named}. {reason}"),
                OpKind::Favourite => {
                    format!("Could not change the favourites for {named}. {reason}")
                }
                OpKind::Cut => format!("Could not trim {named}; it is as it was. {reason}"),
                OpKind::Tags => format!("Could not change the tags of {named}. {reason}"),
                OpKind::Label => format!("Could not label {named}. {reason}"),
                OpKind::Delete => format!("Could not delete {named}. {reason}"),
                OpKind::Overlay => format!("Could not save the overlay of {named}. {reason}"),
                OpKind::RemoveInput => {
                    format!("Could not remove the input data of {named}. {reason}")
                }
            };
            toasts.error(now, text, WaysOut::new(open_folder_action(folder)));
            if let Some(session) = editor.session.as_mut().filter(|_| is_open) {
                session.settled(op);
                session.pending_tags = None;
                match op {
                    OpKind::Overlay => overlay::settled(session, false),
                    OpKind::RemoveInput => overlay::removed(session, false),
                    _ => {}
                }
            }
            if matches!(op, OpKind::Delete | OpKind::Cut) {
                reopen_unchanged(editor, is_open);
            }
        }
    }
}

/// A delete or a cut that did not land: the player, which let go of the file for it, opens the
/// clip again.
fn reopen_unchanged(editor: &mut Editor, is_open: bool) {
    if let Some(session) = editor.session.as_mut().filter(|_| is_open) {
        session.delete = Delete::Idle;
        session.cut = Cut::Idle;
        editor.opens += 1;
        editor.player.open(&session.entry.video_path);
        session.has_levels = false;
    }
}

/// The folder of the clip `id`, as far as the editor knows it.
fn folder_of(editor: &Editor, id: ClipId) -> std::path::PathBuf {
    let session = editor.session.as_ref().map(|session| &session.entry);
    let saving = editor.saving.as_ref().map(|saving| &saving.source);
    session
        .into_iter()
        .chain(saving)
        .find(|entry| entry.id == id)
        .and_then(|entry| entry.video_path.parent())
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default()
}
