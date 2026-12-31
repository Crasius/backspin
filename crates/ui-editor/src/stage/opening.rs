//! Opening a clip on the stage, leaving it, and opening it again after a cut.

use std::sync::Arc;

use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use ui_player::PlayerState;

use super::remote::{self, RemoteClip};
use super::session::{Course, Session};
use super::{Editor, OpenClip, ahead, jobs, overlay};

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
    session.course =
        if plays { Course::PlayWhenReady(editor.player.take_over()) } else { Course::Plays };
    if let Some(draft) = editor.drafts.get(&session.entry.id) {
        session.restore(*draft);
    }
    editor.session = Some(session);
    overlay::attach(editor);
    editor.full.switched();
    ahead::strip(editor);
}

/// "Try again" on a clip that does not play, from its file or its copy: it opens anew at the moment it stood
/// at. One that played when it failed, or was to play once it was there, plays on; a paused one stays paused.
pub(super) fn try_again(editor: &mut Editor) {
    let Some(session) = editor.session.as_mut() else { return };
    let player = &mut editor.player;
    let is_waiting = matches!(session.course, Course::PlayWhenReady(_));
    let plays = is_waiting || player.broke_off() || player.state() == PlayerState::Playing;
    if let Some(remote) = &mut editor.remote {
        remote.try_again(player);
    } else {
        let at = player.position();
        player.open(&session.entry.video_path);
        if at > TimeSpan::ZERO {
            player.bring(at);
        }
        editor.opens += 1;
    }
    let turn = player.take_over();
    session.course = if plays { Course::PlayWhenReady(turn) } else { Course::Plays };
    session.has_levels = false;
}

/// Leaves the open clip: the points the user set and did not save stay with the stage (module
/// doc, Points not saved yet), the player closes.
pub(super) fn leave(editor: &mut Editor) {
    overlay::flush(editor, true);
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
    overlay::attach(editor);
    editor.mode = editor.opened_as;
    editor.full.switched();
    ahead::strip(editor);
}
