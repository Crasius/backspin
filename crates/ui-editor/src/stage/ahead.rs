//! What the stage asks for ahead of the user: the strips of the open clip and its neighbours and
//! the neighbours' first frames (US-02).
//!
//! A clip is opened while the stage is still hidden, when the pointer rests on its card. Until the
//! click only what it needs itself is asked for: a pointer that wanders over the wall starts no
//! work for the clips beside each card.
//!
//! A clip only on a copy has no file on this PC. Its strip is the kept one, else made from the copy
//! (`crate::strips`); as a neighbour it gets its kept strip and no first frame, so its missing
//! video is never opened (such a job once failed on every open and filled the log).

use std::sync::mpsc::Sender;

use super::jobs::Done;
use super::{Editor, Tick, remote};
use crate::firsts::FirstKey;
use crate::strips::{Made, Stores, StripKey};

/// The strip of the open clip.
pub(super) fn strip(editor: &mut Editor) {
    let Some(session) = &editor.session else { return };
    let maker = editor.remote.as_ref().and_then(remote::Remote::strip);
    let key = StripKey::of(&session.entry, editor.strip_height);
    let stores = Stores { cold: editor.env.cold.clone(), kept: editor.env.kept.clone() };
    let from = (&stores, editor.remote.is_none(), maker);
    let jobs = (&editor.env.spawner, strip_to(&editor.done));
    editor.strips.want(key, &session.entry.video_path, jobs, from);
}

/// Where a strip job puts what it made. The editor is gone when nobody listens; the strip is not needed
/// then.
fn strip_to(done: &Sender<Done>) -> impl FnOnce(Made) + Send + use<> {
    let done = done.clone();
    move |(key, result)| drop(done.send(Done::Strip { key, result }))
}

/// The strips of the open clip's neighbours, and the first frames of those on this PC.
pub(super) fn neighbours(editor: &mut Editor) {
    let Some(session) = &editor.session else { return };
    let jobs = (&editor.env.spawner, &editor.done);
    let stores = Stores { cold: editor.env.cold.clone(), kept: editor.env.kept.clone() };
    for near in session.neighbours.iter().flatten() {
        let key = StripKey::of(&near.entry, editor.strip_height);
        let own = (&editor.env.spawner, strip_to(&editor.done));
        editor.strips.want(key, &near.entry.video_path, own, (&stores, near.here, None));
        if near.here {
            editor.firsts.want(&near.entry, jobs);
        }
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
