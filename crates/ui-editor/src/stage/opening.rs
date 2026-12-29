//! Opening a clip on the stage, leaving it, and opening it again after a cut.

use std::sync::Arc;

use bsp_store::library::ClipEntry;

use super::remote::{self, RemoteClip};
use super::session::{Course, Session};
use super::{Editor, OpenClip, ahead, choice, jobs, recorded};

/// Opens `clip` in place of the open one, from its file or from the copy.
pub(super) fn open(editor: &mut Editor, clip: OpenClip, copy: Option<RemoteClip>) {
    let plays = std::mem::take(&mut editor.plays_on);
    leave(editor);
    let OpenClip { entry, title, previous, next, place } = clip;
    editor.opens += 1;
    if let Some(copy) = copy {
        let ctx = editor.env.spawner.ctx();
        let wake = Arc::new(move || ctx.request_repaint());
        editor.remote = Some(remote::Remote::start(copy, wake));
    } else {
        editor.player.open(&entry.video_path);
        jobs::facts(entry.id, &entry.video_path, (&editor.env.spawner, &editor.done));
    }
    let now = editor.env.clock.wall_now();
    let mut session =
        Session::new((entry, title, place), [previous, next], now, editor.env.utc_offset_minutes);
    session.course = if plays { Course::PlayWhenReady } else { Course::Plays };
    if let Some(draft) = editor.drafts.get(&session.entry.id) {
        session.restore(*draft);
    }
    editor.session = Some(session);
    recorded::attach(editor);
    editor.full.switched();
    ahead::strips(editor);
    ahead::firsts(editor);
}

/// Leaves the open clip: the points the user set and did not save stay with the stage (module
/// doc, Points not saved yet), the player closes.
pub(super) fn leave(editor: &mut Editor) {
    choice::flush(editor, true);
    if let Some(session) = editor.session.take() {
        editor.exports.left(session.entry.id);
        match session.draft().filter(|_| !session.legacy) {
            Some(draft) => {
                editor.drafts.insert(session.entry.id, draft);
            }
            None => {
                editor.drafts.remove(&session.entry.id);
            }
        }
    }
    editor.player.close();
    if let Some(remote) = editor.remote.take() {
        remote.close();
    }
}

/// Opens the open clip again from `entry`, whose video a cut just replaced: a new session on
/// the new file with the neighbours, the title and the place of the old one, on the page the
/// app opened.
pub(super) fn again(editor: &mut Editor, entry: ClipEntry) {
    let Some(old) = editor.session.take() else { return };
    editor.drafts.remove(&entry.id);
    editor.opens += 1;
    editor.player.open(&entry.video_path);
    jobs::facts(entry.id, &entry.video_path, (&editor.env.spawner, &editor.done));
    let now = editor.env.clock.wall_now();
    let offset = editor.env.utc_offset_minutes;
    let session = Session::new((entry, old.title, old.place_at), old.neighbours, now, offset);
    editor.session = Some(session);
    recorded::attach(editor);
    editor.mode = editor.opened_as;
    editor.full.switched();
    ahead::strips(editor);
}
