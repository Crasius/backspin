//! The app's own work of a move, on a thread of its own ([`Worker`]): the look at a clip's files, the
//! copy into a folder and its proof ([`own_work`]), the clip that leaves. A copy of a long recording
//! to a slow drive takes minutes and an unreachable share tens of seconds, which would hold one of
//! the app's few background workers. A thread runs below normal priority, so a game keeps its CPU,
//! stores its answer and then wakes the UI; while it copies it wakes it once per percent.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

use bsp_i18n::{Kept, kept};
use bsp_model::ids::ClipId;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::clip_move::folder::{copy_to_folder, prove_in_folder, renew_in_folder};
use bsp_store::library::{ClipEntry, KeptReason, Trigger, delete_clips_if, read_listed};
use egui::Context;

use super::run::{self, Looked, Run, Unable};
use super::step::Step;

/// How often a clip that changes while it leaves is taken over again (our own).
const TRIES: u8 = 3;

/// What a worker came to.
pub enum Worked {
    Looked(Box<Result<Looked, Unable>>),
    /// The clip is in the folder.
    Copied(Result<(), Unable>),
    /// Whether the folder has the clip as it is here.
    Proven(Result<bool, Unable>),
    /// The clip left this PC: whether it left the library with its video.
    Left(Result<bool, Unable>),
    /// The move is on the disk, and these clips of the one before it are seen to.
    Saved(Result<Vec<ClipId>, Kept>),
    /// The thread did not start or ended without a word.
    Lost,
}

/// What the app and the thread tell each other.
pub struct Heard {
    is_stopped: AtomicBool,
    /// Bytes of the clip that went.
    gone: AtomicU64,
    ctx: Context,
}

impl Heard {
    /// `gone` of the clip's `size` bytes went; whether the work goes on.
    fn told(&self, size: u64, gone: u64) -> bool {
        let percent = |gone: u64| gone.saturating_mul(100) / size.max(1);
        let before = self.gone.swap(gone, Ordering::Relaxed);
        if percent(before) != percent(gone) {
            self.ctx.request_repaint();
        }
        !self.is_stopped.load(Ordering::Relaxed)
    }
}

/// Wakes the UI once the thread is through, after its answer is there.
struct WakesLast(Arc<Heard>);

impl Drop for WakesLast {
    fn drop(&mut self) {
        self.0.ctx.request_repaint();
    }
}

/// One piece of work (module doc). Dropping it stops the work.
pub struct Worker {
    answer: Receiver<Worked>,
    heard: Arc<Heard>,
}

impl Worker {
    pub fn start(ctx: &Context, work: impl FnOnce(&Heard) -> Worked + Send + 'static) -> Self {
        let (sender, answer) = sync_channel(1);
        let (is_stopped, gone) = (AtomicBool::new(false), AtomicU64::new(0));
        let heard = Arc::new(Heard { is_stopped, gone, ctx: ctx.clone() });
        let there = Arc::clone(&heard);
        let run = move || {
            ui_base::platform::lower_thread_priority();
            let there = WakesLast(there);
            // Dropped before the wake, also by a panic.
            let sender = sender;
            // Fails only when the app dropped the move, which then wants no answer.
            let _nobody_waits = sender.send(work(&there.0));
        };
        // Without a thread the sender is gone, and the poll says so.
        let _no_thread = std::thread::Builder::new().name("clip-move".to_owned()).spawn(run);
        Self { answer, heard }
    }

    /// The answer, once.
    pub fn poll(&self) -> Option<Worked> {
        match self.answer.try_recv() {
            Ok(worked) => Some(worked),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Worked::Lost),
        }
    }

    pub fn stop(&self) {
        self.heard.is_stopped.store(true, Ordering::Relaxed);
    }

    /// Bytes of the clip that went.
    pub fn gone(&self) -> u64 {
        self.heard.gone.load(Ordering::Relaxed)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Takes `step`, one of the app's own, for `entry` in the folder of `run`.
pub fn own_work(
    step: Step,
    (library, run): (&Catalogue, &Run),
    entry: &ClipEntry,
    heard: &Heard,
) -> Worked {
    let Some(folder) = run.to.folder() else { return Worked::Lost };
    let size = entry.size.as_bytes();
    let told = |gone| heard.told(size, gone);
    if step == Step::Leave {
        return Worked::Left(leave(library, (run, folder), entry));
    }
    let sidecar = run::sidecar_there(run, entry);
    match step {
        Step::Copy => {
            let copied = copy_to_folder(folder, entry, &sidecar, &told);
            Worked::Copied(copied.map(drop).map_err(|why| run::unable(folder, why)))
        }
        Step::Prove => {
            let proven = prove_in_folder(folder, entry, &sidecar, &told);
            Worked::Proven(proven.map_err(|why| run::unable(folder, why)))
        }
        _ => Worked::Lost,
    }
}

/// Takes the video of `seen` off this PC, and the whole clip when no other place holds it. The user
/// may have tagged the clip since it was copied and proven, so the folder gets the clip
/// as it is now first, and the clip goes only while it is still that one (`delete_clips_if`): a
/// change in between is taken over and the delete tried again.
fn leave(
    library: &Catalogue,
    (run, folder): (&Run, &Path),
    seen: &ClipEntry,
) -> Result<bool, Unable> {
    let not_left = |why: String| Unable::Clip(kept!("moves.not_left", error = why));
    let mut why = KeptReason::Changed;
    for _ in 0..TRIES {
        let now = read_listed(&seen.video_path).map_err(|error| not_left(error.to_string()))?;
        renew_in_folder(folder, &now, &run::sidecar_there(run, &now))
            .map_err(|why| run::unable(folder, why))?;
        let is_elsewhere = now.standing_copy_of_video().is_some();
        let trigger = if is_elsewhere {
            Trigger::CopyStays { why: "the user moved it to a folder" }
        } else {
            Trigger::MovedOut
        };
        let outcome =
            delete_clips_if(library, std::slice::from_ref(&now), trigger, &|taken, now| {
                taken == now.entry()
            });
        match outcome.kept_reason(now.id) {
            None => return Ok(!is_elsewhere),
            Some(KeptReason::Changed) => {}
            Some(other) => {
                why = other.clone();
                break;
            }
        }
    }
    Err(not_left(why.to_string()))
}

#[cfg(test)]
mod tests {
    use bsp_model::addon::AddonId;
    use bsp_store::library::{read_entry, set_tags};

    use super::super::run::{Goes, Out};
    use super::*;
    use crate::app::walkthrough::{Clip, World};

    fn heard() -> Heard {
        let (is_stopped, gone) = (AtomicBool::new(false), AtomicU64::new(0));
        Heard { is_stopped, gone, ctx: Context::default() }
    }

    /// The user tags a clip while its copy is proven and the one at the place is deleted: the clip
    /// that leaves for the folder has the tags there.
    #[test]
    fn a_clip_leaves_with_what_the_user_changed_meanwhile() {
        let world = World::new("moving-leave");
        let paths = world.scratch.paths();
        let library = Catalogue::of(&paths);
        let entry = Clip::new(1).write(&paths);
        let folder = paths.local_dir().with_file_name("nas");
        std::fs::create_dir_all(&folder).unwrap();
        let to = Goes::Out(Out::Folder(folder.clone()));
        let from = AddonId::new("cloud-s3").unwrap();
        let run = Run::of((from, to, true), vec![entry.id], entry.size.as_bytes());
        assert!(matches!(
            own_work(Step::Copy, (&library, &run), &entry, &heard()),
            Worked::Copied(Ok(()))
        ));
        set_tags(&library, &entry, &["ace".to_owned()]).unwrap();
        let left = own_work(Step::Leave, (&library, &run), &entry, &heard());
        assert!(matches!(left, Worked::Left(Ok(true))));
        assert!(!entry.video_path.exists() && !entry.sidecar_path.exists());
        let game = entry.video_path.parent().unwrap().file_name().unwrap();
        let there = folder.join(game).join(entry.video_path.file_name().unwrap());
        assert_eq!(read_entry(&there).unwrap().sidecar.tags, ["ace"]);
    }
}
