//! What the stage asks for ahead of the user: the strips of the open clip and its neighbours and
//! the neighbours' first frames (US-02).
//!
//! A clip only on a copy has no file on this PC. Its strip is the kept one, else made from the copy
//! (`crate::strips`); as a neighbour it gets its kept strip and no first frame, so its missing
//! video is never opened (such a job once failed on every open and filled the log).

use super::{Editor, Tick, remote};
use crate::firsts::FirstKey;
use crate::strips::{Stores, StripKey};

/// The strips of the open clip first, then its neighbours'.
pub(super) fn strips(editor: &mut Editor) {
    let Some(session) = &editor.session else { return };
    let jobs = (&editor.env.spawner, &editor.done);
    let stores = Stores { cold: editor.env.cold.clone(), kept: editor.env.kept.clone() };
    let maker = editor.remote.as_ref().and_then(remote::Remote::strip);
    let open = (&session.entry, editor.remote.is_none(), maker);
    let near = session.neighbours.iter().flatten().map(|near| (&near.entry, near.here, None));
    for (entry, here, maker) in std::iter::once(open).chain(near) {
        let key = StripKey::of(entry, editor.strip_height);
        editor.strips.want(key, &entry.video_path, jobs, (&stores, here, maker));
    }
}

/// The first frames of the open clip's neighbours that are on this PC.
pub(super) fn firsts(editor: &mut Editor) {
    let Some(session) = &editor.session else { return };
    let jobs = (&editor.env.spawner, &editor.done);
    for neighbour in session.neighbours.iter().flatten().filter(|neighbour| neighbour.here) {
        editor.firsts.want(&neighbour.entry, jobs);
    }
}

/// Lets go of the strips and first frames of clips that are no longer the open one or its
/// neighbours.
pub(super) fn keep(editor: &mut Editor, tick: Tick) {
    let Some(session) = &editor.session else { return };
    let height = editor.strip_height;
    let mut strips = [StripKey::of(&session.entry, height); 3];
    let mut firsts = [FirstKey::of(&session.entry); 3];
    for (slot, neighbour) in session.neighbours.iter().enumerate() {
        if let Some(neighbour) = neighbour {
            strips[slot + 1] = StripKey::of(&neighbour.entry, height);
            firsts[slot + 1] = FirstKey::of(&neighbour.entry);
        }
    }
    editor.strips.keep_only(&strips, (tick.pass, tick.now));
    editor.firsts.keep_only(&firsts, (tick.pass, tick.now));
}
