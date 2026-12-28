//! The app's own work of a move, on a thread of its own ([`Worker`]): the look at a clip's files, the
//! copy into a folder and its proof ([`own_work`]), the clip that leaves. A copy of a long recording
//! to a slow drive takes minutes and an unreachable share tens of seconds, which would hold one of
//! the app's few background workers. A thread runs below normal priority, so a game keeps its CPU,
//! stores its answer and then wakes the UI; while it copies it wakes it once per percent.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

use bsp_i18n::{Kept, kept};
use bsp_store::library::clip_move::folder::{copy_to_folder, prove_in_folder};
use bsp_store::library::{ClipEntry, Trigger, delete_clips};
use egui::Context;

use super::run::{self, Looked, Run, Unable};
use super::step::Step;

/// What a worker came to.
pub enum Worked {
    Looked(Box<Result<Looked, Unable>>),
    /// The clip is in the folder.
    Copied(Result<(), Unable>),
    /// Whether the folder has the clip as it is here.
    Proven(Result<bool, Unable>),
    /// The clip left this PC: whether it left the library with its video.
    Left(Result<bool, Kept>),
    Saved(Result<(), Kept>),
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
pub fn own_work(step: Step, run: &Run, entry: &ClipEntry, heard: &Heard) -> Worked {
    let Some(folder) = run.to.folder() else { return Worked::Lost };
    let size = entry.size.as_bytes();
    let told = |gone| heard.told(size, gone);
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
        Step::Leave => Worked::Left(leave(entry)),
        _ => Worked::Lost,
    }
}

/// Takes the video of `entry` off this PC, and the whole clip when no other place holds it.
fn leave(entry: &ClipEntry) -> Result<bool, Kept> {
    let is_elsewhere = entry.standing_copy_of_video().is_some();
    let trigger = if is_elsewhere {
        Trigger::CopyStays { why: "the user moved it to a folder" }
    } else {
        Trigger::MovedOut
    };
    let outcome = delete_clips(std::slice::from_ref(entry), trigger);
    match outcome.kept_reason(entry.id) {
        Some(reason) => Err(kept!("moves.not_left", error = reason.to_string())),
        None => Ok(!is_elsewhere),
    }
}
