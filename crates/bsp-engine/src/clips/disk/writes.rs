//! What is being written, clips and recordings ([`Writes`]): one owner for the program, across the
//! engines it starts, because a drive may take longer over a file than a session lasts.
//!
//! - **The disk thread** starts with the first engine and stays. An engine queues its jobs here
//!   ([`Writes::submit`]).
//! - **Every result once.** What the disk thread and the recordings' writers report waits here until
//!   the engine that listens takes it ([`Writes::take`]); the message to its control thread only
//!   wakes it. The one that started the work need not be the one that hears of it: a clip or a
//!   recording that a stop left behind is announced, counted and told to the add-ons by the next.
//! - **A stop** leaves what is still under way ([`Writes::leave`]) and the next engine takes it over
//!   ([`Writes::listen`]): the recordings' runs, by numbers no two recordings of the program share.
//! - **The end** ([`Writes::finish`]). The program waits as long as the disk thread makes a step
//!   (`super`, A drive that hangs). Nobody hears what is written by then.
//! - **Bound.** No more results than jobs that were queued ([`DISK_JOBS`](super::DISK_JOBS), two for
//!   each) and recordings that ran. At rest none.

use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_model::clip::ClipKind;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;

use super::{DiskJob, DiskReport, DiskThread, HANGS_AFTER, Progress};
use crate::control::{ControlMessage, std_duration};
use crate::recording::RecordingRun;
use crate::recording::writer::RecordingOutcome;

/// Module doc. Every clone is the same.
#[derive(Clone, Default)]
pub struct Writes(Arc<Inner>);

#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    /// Rung at the end of each job and of each recording.
    ended: Condvar,
    progress: Progress,
    #[cfg(test)]
    tap: std::sync::OnceLock<Tap>,
}

/// Sees each report of a job on the disk thread before anybody else.
#[cfg(test)]
type Tap = Box<dyn Fn(&DiskReport) + Send + Sync>;

#[derive(Default)]
struct State {
    disk: Option<DiskThread>,
    /// The engine that listens.
    wake: Option<SyncSender<ControlMessage>>,
    /// What no engine took yet, the oldest first.
    results: VecDeque<Written>,
    /// The jobs queued that have not ended.
    jobs: usize,
    /// The clips queued whose result no engine took.
    clips: Vec<Queued>,
    /// The recordings of the engine before that had not ended with it.
    left: Vec<(u64, RecordingRun)>,
    /// The number of the last recording.
    recordings: u64,
    /// An engine asked for the start-up scan.
    has_started: bool,
}

struct Queued {
    id: ClipId,
    game: GameId,
    /// What it takes of its game's auto clips per day.
    counted: ByteSize,
}

/// Something that was written, or why it was not.
#[derive(Debug)]
pub(crate) enum Written {
    Disk(DiskReport),
    /// The recording of this number.
    Recording(u64, RecordingOutcome),
}

impl State {
    /// Whether something is still being written; a recording of a running engine is not looked at.
    fn is_busy(&self) -> bool {
        let ended = |number: u64| {
            let is_its =
                |own: &Written| matches!(own, Written::Recording(own, _) if *own == number);
            self.results.iter().any(is_its)
        };
        self.jobs > 0 || self.left.iter().any(|(number, _)| !ended(*number))
    }

    fn wake(&self) -> Option<SyncSender<ControlMessage>> {
        self.wake.clone()
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn report(&self, report: DiskReport) {
        #[cfg(test)]
        if let Some(tap) = self.tap.get()
            && !matches!(report, DiskReport::Done)
        {
            tap(&report);
        }
        let mut state = self.lock();
        if matches!(report, DiskReport::Done) {
            state.jobs = state.jobs.saturating_sub(1);
        } else {
            state.results.push_back(Written::Disk(report));
        }
        self.tell(state);
    }

    /// Something ended or was written.
    fn tell(&self, state: MutexGuard<'_, State>) {
        let wake = state.wake();
        drop(state);
        self.ended.notify_all();
        // A full channel wakes the control thread soon anyway, and it looks here each wake; one that
        // is gone has the next one take it.
        let _full_or_gone = wake.map(|wake| wake.try_send(ControlMessage::Written));
    }
}

impl Writes {
    /// An engine starts: `wake` is told of every result from now on. The recordings the one before
    /// left are this one's now.
    pub(crate) fn listen(
        &self,
        wake: SyncSender<ControlMessage>,
    ) -> io::Result<Vec<(u64, RecordingRun)>> {
        let mut state = self.0.lock();
        if state.disk.is_none() {
            // The thread ends with the last clone, so it does not keep one itself.
            let inner = Arc::downgrade(&self.0);
            let report = move |report| {
                if let Some(inner) = inner.upgrade() {
                    inner.report(report);
                }
            };
            state.disk = Some(DiskThread::spawn(report, self.0.progress.clone())?);
        }
        state.wake = Some(wake);
        Ok(std::mem::take(&mut state.left))
    }

    /// The engine stops, with `recordings` that have not ended yet.
    pub(crate) fn leave(&self, recordings: Vec<(u64, RecordingRun)>) {
        let mut state = self.0.lock();
        state.wake = None;
        state.left = recordings;
    }

    /// Queues `job`; `false` when the queue is full (the job is dropped).
    pub(crate) fn submit(&self, job: DiskJob) -> bool {
        let clip = match &job {
            DiskJob::Clip(clip) | DiskJob::Limited(clip, _) => Some(Queued {
                id: clip.draft.id,
                game: clip.draft.game.clone(),
                counted: match clip.draft.kind {
                    ClipKind::Auto => clip.snapshot.bytes(),
                    _ => ByteSize::ZERO,
                },
            }),
            DiskJob::Startup { .. } => None,
        };
        let mut state = self.0.lock();
        let is_queued = state.disk.as_ref().is_some_and(|disk| disk.submit(job));
        if is_queued {
            state.jobs += 1;
            state.clips.extend(clip);
        }
        is_queued
    }

    /// The next result, for the engine that listens.
    pub(crate) fn take(&self) -> Option<Written> {
        let mut state = self.0.lock();
        let written = state.results.pop_front()?;
        if let Written::Disk(DiskReport::Clip { id, .. } | DiskReport::UsedUp { id, .. }) = &written
        {
            state.clips.retain(|own| own.id != *id);
        }
        Some(written)
    }

    /// Whether a clip of `game` waits for the disk.
    pub(crate) fn holds(&self, game: &GameId) -> bool {
        self.0.lock().clips.iter().any(|own| own.game == *game)
    }

    /// What the queued clips of `game` take of its auto clips per day.
    pub(crate) fn counted(&self, game: &GameId) -> ByteSize {
        let state = self.0.lock();
        let own = state.clips.iter().filter(|own| own.game == *game);
        own.fold(ByteSize::ZERO, |sum, own| sum.saturating_add(own.counted))
    }

    /// Whether every job ended and every result was taken.
    pub(crate) fn is_idle(&self) -> bool {
        let state = self.0.lock();
        state.jobs == 0 && state.results.is_empty()
    }

    /// Whether the program's first engine asks: only then can a recording lie there that a crash
    /// left behind. Later the one on record may still be written.
    pub(crate) fn is_first_start(&self) -> bool {
        !std::mem::replace(&mut self.0.lock().has_started, true)
    }

    /// The number of a recording that starts.
    pub(crate) fn next_recording(&self) -> u64 {
        let mut state = self.0.lock();
        state.recordings += 1;
        state.recordings
    }

    /// The writer of the recording `number` ended.
    pub(crate) fn recorded(&self, number: u64, outcome: RecordingOutcome) {
        let mut state = self.0.lock();
        state.results.push_back(Written::Recording(number, outcome));
        self.0.tell(state);
    }

    /// The program ends, after its last engine (module doc, The end).
    pub fn finish(&self) {
        let mut state = self.0.lock();
        while state.is_busy() {
            let steps = self.0.progress.steps();
            let waited = self.0.ended.wait_timeout(state, std_duration(HANGS_AFTER));
            let (held, timeout) = waited.unwrap_or_else(PoisonError::into_inner);
            state = held;
            if timeout.timed_out() && self.0.progress.steps() == steps {
                tracing::error!("a drive hangs: what was being written is lost");
                return;
            }
        }
    }

    /// Blocks until every job queued so far ended.
    #[cfg(test)]
    pub(crate) fn await_idle(&self) {
        let state = self.0.lock();
        let ended = self.0.ended.wait_while(state, |state| state.jobs > 0);
        drop(ended.unwrap_or_else(PoisonError::into_inner));
    }

    /// Writes whose disk thread shows each report to `tap` first, and waits for it.
    #[cfg(test)]
    pub(crate) fn tapped(tap: impl Fn(&DiskReport) + Send + Sync + 'static) -> Self {
        let writes = Self::default();
        assert!(writes.0.tap.set(Box::new(tap)).is_ok());
        writes
    }

    /// How many recordings started.
    #[cfg(test)]
    pub(crate) fn recordings(&self) -> u64 {
        self.0.lock().recordings
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use bsp_model::time::WallTime;
    use bsp_store::AppPaths;
    use bsp_store::library::catalogue::Catalogue;

    use super::*;

    /// The recorder ends after its last engine left a job to a slow drive.
    #[test]
    fn the_programs_end_waits_for_what_the_last_engine_left() {
        let root = std::env::temp_dir().join(format!("bsp-engine-writes-{}", std::process::id()));
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        let (tell, told) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        let (gate, written) = (Mutex::new(gate), tell.clone());
        let writes = Writes::tapped(move |_report| {
            let _released = gate.lock().unwrap_or_else(PoisonError::into_inner).recv();
            written.send("written").unwrap();
        });
        let (wake, _engine) = mpsc::sync_channel(1);
        assert!(writes.listen(wake).unwrap().is_empty());
        let local_now = WallTime::from_unix_millis(1_700_000_000_000);
        let recovers = writes.is_first_start();
        let library = Catalogue::of(&paths);
        let job = DiskJob::Startup { recovers, library, local_now, utc_offset_minutes: 0 };
        assert!(recovers && !writes.is_first_start() && writes.submit(job));
        writes.leave(Vec::new());
        let ending = std::thread::spawn(move || {
            tell.send("ends").unwrap();
            writes.finish();
            tell.send("ended").unwrap();
        });
        assert_eq!(told.recv().unwrap(), "ends");
        drop(release);
        ending.join().unwrap();
        assert_eq!(told.iter().collect::<Vec<_>>(), ["written", "ended"]);
        let _absent = std::fs::remove_dir_all(root);
    }
}
