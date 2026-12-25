//! Writing `settings.json` off the UI thread and telling the recorder (crate doc, The page model).
//!
//! [`Saver::schedule`] marks the settings dirty, now or [`SAVE_DELAY`] later; [`Saver::poll`],
//! called every frame the app draws, starts the write once it is due and none runs, and sends
//! `ReloadSettings` once it is on disk. The write runs as a kept job, so closing the app right
//! after a change still writes it. While a write waits for its delay the page asks for one frame
//! at its due time; otherwise it asks for none (idle frames stay idle).
//!
//! A full command queue is retried every [`RETRY_AFTER`] up to [`RETRIES`] times; a recorder
//! that is not connected needs nothing, it reads the file when it starts.

use bsp_i18n::{Kept, kept};
use std::io;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use bsp_ipc::{Command, IpcError};
use bsp_model::settings::Settings;
use bsp_store::AppPaths;
use egui::Context;
use ui_base::runtime::Spawner;

use crate::link::RecorderLink;

/// Seconds a slider rests before its value is written (our own number: past a keyboard step's
/// repeat, short enough that the recorder follows the user's hand).
pub const SAVE_DELAY: f64 = 0.4;
/// Between two sends of `ReloadSettings` to a full queue, and how often (our own numbers: the
/// recorder drains its queue within milliseconds unless it hangs).
const RETRY_AFTER: Duration = Duration::from_millis(250);
const RETRIES: u8 = 8;

/// When a change is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// A switch, a choice, an entered field, a drag that ended.
    Now,
    /// A slider that may move again.
    Soon,
}

/// What a frame's poll brought for the page to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The write failed, and why.
    Failed(Kept),
    /// Saved, but the recorder is not connected; it applies the file when it starts.
    Offline,
    /// The recorder took no command for [`RETRIES`] tries.
    Unanswered,
}

pub struct Saver {
    spawner: Spawner,
    due: Option<f64>,
    writing: Option<Receiver<io::Result<()>>>,
    /// Sends of `ReloadSettings` tried so far; `None` when none is waiting.
    reload: Option<u8>,
    /// The recorder was offline at the last send; logged once until a send goes through.
    offline: bool,
}

impl Saver {
    pub fn new(spawner: Spawner) -> Self {
        Self { spawner, due: None, writing: None, reload: None, offline: false }
    }

    /// The settings changed at `now` (egui's input time).
    pub fn schedule(&mut self, when: When, now: f64) {
        let at = match when {
            When::Now => now,
            When::Soon => now + SAVE_DELAY,
        };
        // A later slider step moves the time on; a commit pulls it in.
        self.due = Some(match (when, self.due) {
            (When::Now, _) | (When::Soon, None) => at,
            (When::Soon, Some(due)) => due.max(at),
        });
    }

    /// True while a write waits or runs, or the recorder has not taken the change.
    pub fn is_busy(&self) -> bool {
        self.due.is_some() || self.writing.is_some() || self.reload.is_some()
    }

    /// Advances the save of `settings` to `paths`; see the module doc.
    pub fn poll(
        &mut self,
        ctx: &Context,
        (paths, settings): (&AppPaths, &Settings),
        link: &dyn RecorderLink,
    ) -> Option<Outcome> {
        if let Some(outcome) = self.finish_write(paths) {
            return Some(outcome);
        }
        if self.writing.is_some() {
            // The job wakes the UI when it ends (UR-05).
            return None;
        }
        let now = ctx.input(|input| input.time);
        match self.due {
            Some(due) if now >= due => {
                self.due = None;
                self.start_write(paths, settings);
                return None;
            }
            Some(due) => {
                ctx.request_repaint_after(Duration::from_secs_f64(due - now));
                return None;
            }
            None => {}
        }
        self.send_reload(ctx, link)
    }

    fn start_write(&mut self, paths: &AppPaths, settings: &Settings) {
        let (sender, receiver) = mpsc::sync_channel(1);
        // The job needs its own copy; the user may change the settings while it writes.
        let (paths, settings) = (paths.clone(), settings.clone());
        self.spawner.spawn_kept(move || {
            // Fails only when the page is gone; then nobody waits for the result.
            let _page_gone = sender.try_send(bsp_store::settings_file::save(&paths, &settings));
        });
        self.writing = Some(receiver);
    }

    fn finish_write(&mut self, paths: &AppPaths) -> Option<Outcome> {
        let result = match self.writing.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            // The job ended without an answer; no write reports this kind.
            Err(TryRecvError::Disconnected) => Err(io::ErrorKind::Interrupted.into()),
        };
        self.writing = None;
        match result {
            Ok(()) => {
                self.reload = Some(0);
                None
            }
            Err(error) => Some(Outcome::Failed(plain(&error, &paths.settings_file()))),
        }
    }

    fn send_reload(&mut self, ctx: &Context, link: &dyn RecorderLink) -> Option<Outcome> {
        let tries = self.reload?;
        match link.send(&Command::ReloadSettings) {
            Ok(()) => {
                self.reload = None;
                self.offline = false;
                None
            }
            Err(IpcError::QueueFull) if tries + 1 < RETRIES => {
                self.reload = Some(tries + 1);
                ctx.request_repaint_after(RETRY_AFTER);
                None
            }
            Err(IpcError::QueueFull) => {
                self.reload = None;
                Some(Outcome::Unanswered)
            }
            Err(_) => {
                self.reload = None;
                let first = !self.offline;
                self.offline = true;
                first.then_some(Outcome::Offline)
            }
        }
    }
}

/// Why a write failed, with the file's path (UW-03): the end of a sentence.
fn plain(error: &io::Error, path: &Path) -> Kept {
    let path = path.display().to_string();
    match error.kind() {
        io::ErrorKind::PermissionDenied => kept!("save.denied", path),
        io::ErrorKind::StorageFull => kept!("save.full", path),
        io::ErrorKind::ReadOnlyFilesystem => kept!("save.read_only", path),
        io::ErrorKind::Interrupted => kept!("save.stopped", path),
        _ => {
            let reason = error.to_string();
            let reason = reason.split(" (os error").next().unwrap_or(&reason).trim_end_matches('.');
            format!("{reason} ({path})").into()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_later_step_moves_the_save_on_and_a_commit_pulls_it_in() {
        let background = ui_base::runtime::Background::new(Context::default());
        let mut saver = Saver::new(background.spawner());
        let due_at = |saver: &Saver, at: f64| saver.due.is_some_and(|due| (due - at).abs() < 1e-9);
        saver.schedule(When::Soon, 1.0);
        saver.schedule(When::Soon, 1.2);
        assert!(due_at(&saver, 1.2 + SAVE_DELAY));
        saver.schedule(When::Now, 1.3);
        assert!(due_at(&saver, 1.3));
        assert!(saver.is_busy());
    }

    #[test]
    fn write_errors_read_as_sentences_with_the_path() {
        let path = PathBuf::from(r"C:\Users\me\AppData\Roaming\Backspin\settings.json");
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(
            plain(&denied, &path).said(),
            r"Windows denied access to C:\Users\me\AppData\Roaming\Backspin\settings.json"
        );
        let raw = io::Error::from_raw_os_error(112);
        let words = plain(&raw, &path).said();
        assert!(!words.contains("os error"), "{words}");
    }
}
