//! The replay buffer's storage per session: memory mode, or SSD mode with its ring file
//! and the thread that writes the ring's closed blocks to it (`bsp_ring`'s `spill`, the ring's
//! side of it).
//!
//! - **When SSD mode runs.** The setting says SSD, the drive of the ring file's folder is an SSD
//!   (`bsp_store::AppPaths::check_replay_buffer_drive`), the file was made and the thread started.
//!   Otherwise the session runs in memory mode and one log line says why; a stored SSD choice on
//!   another drive is no error.
//! - **A held ring** ([`session_ring_holding`]; `crate::config`, The hold). A session
//!   whose game's match report asks for a whole match tries SSD mode with that plan first; when
//!   that cannot run (no SSD, a volume without room for the long file) it falls back to the
//!   user's plan as above, SSD mode first, then memory. Memory mode never gets the held plan: a
//!   match at the game's bitrate does not belong in RAM.
//! - **The file.** One per session (`AppPaths::replay_buffer_file`), in the local folder, sized
//!   to its slots when the session starts and made longer when the session's ring takes a larger
//!   budget ([`SpillThread::reserve`], before the ring gets the slots); it never gets shorter, so
//!   after a smaller budget its last slots stay unused until the session ends. It is deleted when
//!   its last handle closes
//!   (`FILE_FLAG_DELETE_ON_CLOSE`): after the session ended and the last clip that reads it is
//!   written, or by Windows when the process ends, a crash included. Only a power loss leaves one
//!   behind, and the next session's start removes every file of the folder that is not open
//!   ([`remove_leftovers`]). It is opened exclusively (no sharing) and without the system cache
//!   ([`FileIo`]): each block is written once and read at most once, by a clip, so a cached copy
//!   would only take RAM. Its one handle serves the spill thread's writes and the clip writers'
//!   reads; a synchronous handle runs one call at a time, so a read waits for at most one
//!   block's write.
//! - **The spill thread** writes each closed block the ring hands over, in background mode or
//!   not ([`FileIo`]), logs the first failed write (the ring counts them all, PL-02), and ends
//!   when the ring is gone. The session logs the ring's SSD counters at its stop
//!   ([`log_session`]) and does not wait for the thread: a write takes as long as a hanging
//!   drive does, and the control thread has the next game to record.
//! - **Block size** ([`SSD_BLOCK`]). RAM holds the ring's head, its spill queue and a spare block
//!   (`bsp_ring`, `SSD_RAM_BLOCKS`), and a clip's reader three more, so the block size sets SSD
//!   mode's RAM. Our own number, chosen by the measurement in `spill_measure_tests`.
//! - **A drive that falls behind** ([`RAM_LIMIT`]). Blocks wait in RAM up to the limit; past it
//!   the ring gives up the oldest of them in whole groups of pictures (`bsp_ring`, The limit).
//!   Health says how much is missing while the hole is in the buffer
//!   (`HealthIssue::BufferDriveBehind`), and a clip that would take the RAM the buffer needs to
//!   go on is refused with that reason. The files of all rings lie in one folder, so the limit is
//!   one for the process ([`RAM`]): the running game's, the parked ones' and what the spill
//!   threads of ended sessions still hold.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::thread::{self, JoinHandle};

use bsp_model::settings::{BufferStorage, RecordingSettings};
use bsp_model::units::ByteSize;
use bsp_ring::{RamLimit, ReplayRing, RingStats, SPILL_ALIGN, SlotStore, SpillWorker, spill_slots};
use bsp_store::AppPaths;

use crate::clips::platform::begin_background_mode;
use crate::clock::SharedClock;
use crate::config::RingPlan;

/// SSD mode's block size (module doc, Block size).
pub(crate) const SSD_BLOCK: ByteSize = ByteSize::from_mib(4);
/// The RAM all blocks of the rings in SSD mode may take while their drive falls behind (module
/// doc), decided by the maintainer: 20 s of 100 Mbit/s.
pub(crate) const RAM_LIMIT: ByteSize = ByteSize::from_mib(256);
/// What the rings of this process count against [`RAM_LIMIT`].
static RAM: LazyLock<RamLimit> = LazyLock::new(|| RamLimit::new(RAM_LIMIT));
/// How the ring file is opened and written (module doc): the measured choice.
pub(crate) const FILE_IO: FileIo = FileIo { unbuffered: true, background: true };

/// `GENERIC_READ`, `GENERIC_WRITE` and `DELETE` of `CreateFileW`: the file's handle reads, writes
/// and deletes it on close.
const ACCESS: u32 = 0x8000_0000 | 0x4000_0000 | 0x0001_0000;
/// `FILE_FLAG_DELETE_ON_CLOSE` of `CreateFileW` (module doc, The file).
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
/// `FILE_FLAG_NO_BUFFERING` of `CreateFileW` (module doc, The file).
const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;

/// Recording sessions of this process, so each ring file has its own name.
static SESSIONS: AtomicU64 = AtomicU64::new(0);

/// The ring file's I/O (module doc): the production choice is [`FILE_IO`]; the measurement tries
/// the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileIo {
    /// Past the system cache (`FILE_FLAG_NO_BUFFERING`).
    pub(crate) unbuffered: bool,
    /// The spill thread in background mode: low CPU, I/O and memory priority.
    pub(crate) background: bool,
}

/// The ring file: slots of one block each (module doc, The file).
pub(crate) struct RingFile {
    file: File,
    slot_len: u64,
    /// The writes begun so far, for the tests' wait ([`RingFile::await_writes`]).
    #[cfg(test)]
    begun: (std::sync::Mutex<u32>, std::sync::Condvar),
    /// Behind `file`, so it drops once the handle is closed.
    #[cfg(test)]
    _open: seam::Open,
}

impl RingFile {
    /// Makes `path` (which must not exist) for `slots` slots of `slot_len` bytes.
    pub(crate) fn create(path: &Path, slots: u32, slot_len: u64, io: FileIo) -> io::Result<Self> {
        let mut flags = FILE_FLAG_DELETE_ON_CLOSE;
        if io.unbuffered {
            flags |= FILE_FLAG_NO_BUFFERING;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .access_mode(ACCESS)
            .share_mode(0)
            .custom_flags(flags)
            .open(path)?;
        file.set_len(u64::from(slots).saturating_mul(slot_len))?;
        Ok(Self {
            file,
            slot_len,
            #[cfg(test)]
            begun: Default::default(),
            #[cfg(test)]
            _open: seam::Open::new(),
        })
    }

    /// Blocks until `writes` writes began (a test seam). The spill thread hands a write's result
    /// to the ring before it takes the next job, so once write `n + 1` began, the ring's next
    /// push takes the first `n` back.
    #[cfg(test)]
    pub(crate) fn await_writes(&self, writes: u32) {
        let (count, changed) = &self.begun;
        let count = count.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _begun = changed
            .wait_while(count, |count| *count < writes)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }

    /// Makes the file long enough for `slots` slots; one that already is stays as it is.
    fn reserve(&self, slots: u32) -> io::Result<()> {
        let len = self.offset(slots);
        if len > self.file.metadata()?.len() {
            self.file.set_len(len)?;
        }
        Ok(())
    }

    fn offset(&self, slot: u32) -> u64 {
        u64::from(slot).saturating_mul(self.slot_len)
    }
}

impl SlotStore for RingFile {
    fn write(&self, slot: u32, mut bytes: &[u8]) -> io::Result<()> {
        #[cfg(test)]
        {
            let (count, changed) = &self.begun;
            *count.lock().unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
            changed.notify_all();
        }
        let mut at = self.offset(slot);
        while !bytes.is_empty() {
            let written = self.file.seek_write(bytes, at)?;
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            bytes = bytes.get(written..).unwrap_or_default();
            at += u64::try_from(written).unwrap_or(u64::MAX);
        }
        Ok(())
    }

    fn read(&self, slot: u32, mut buf: &mut [u8]) -> io::Result<()> {
        let mut at = self.offset(slot);
        while !buf.is_empty() {
            let read = self.file.seek_read(buf, at)?;
            if read == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            buf = buf.get_mut(read..).unwrap_or_default();
            at += u64::try_from(read).unwrap_or(u64::MAX);
        }
        Ok(())
    }
}

/// The thread that writes the ring's closed blocks (module doc, The spill thread).
pub(crate) struct SpillThread {
    thread: JoinHandle<()>,
    /// The file it writes, kept to make it longer ([`SpillThread::reserve`]).
    file: Arc<RingFile>,
    /// The ring's block size, which a slot holds.
    block: ByteSize,
}

impl SpillThread {
    fn spawn(
        worker: SpillWorker,
        (file, block): (Arc<RingFile>, ByteSize),
        clock: SharedClock,
        io: FileIo,
    ) -> io::Result<Self> {
        let thread =
            thread::Builder::new().name("bsp-engine spill".to_owned()).spawn(move || {
                if io.background
                    && let Err(error) = begin_background_mode()
                {
                    tracing::warn!("the spill thread stays at normal priority: {error}");
                }
                let mut logged = false;
                worker.run(&clock, |slot, error| {
                    if !logged {
                        logged = true;
                        tracing::error!(
                            "the replay buffer's file failed a write (slot {slot}); its blocks \
                         wait in RAM for another: {error}"
                        );
                    }
                });
            })?;
        Ok(Self { thread, file, block })
    }

    /// Makes the ring file long enough for a ring of `budget` (module doc, The file); the ring
    /// takes the budget after it.
    pub(crate) fn reserve(&self, budget: ByteSize) -> io::Result<()> {
        self.file.reserve(spill_slots(budget, self.block))
    }

    /// Leaves the thread to its end, once the ring is gone and the write it is in is done (module
    /// doc, The spill thread). The handle is for a caller that wants to see it.
    pub(crate) fn leave(self) -> JoinHandle<()> {
        self.thread
    }
}

/// The ring of a session in the storage its settings and drive allow (module doc); the spill
/// thread runs while it is in SSD mode, whose blocks are `block` ([`SSD_BLOCK`] in the recorder).
pub(crate) fn session_ring(
    recording: &RecordingSettings,
    budget: ByteSize,
    paths: &AppPaths,
    clock: &SharedClock,
    block: ByteSize,
) -> (ReplayRing, Option<SpillThread>) {
    remove_leftovers(paths);
    let memory = || ReplayRing::new(budget, recording.replay_buffer);
    if recording.buffer_storage == BufferStorage::Memory {
        return (memory(), None);
    }
    match ssd_ring(recording, budget, paths, clock, (block, FILE_IO)) {
        Ok((ring, thread)) => {
            tracing::info!(
                "the replay buffer keeps its closed blocks on the SSD (blocks of {} KiB)",
                block.as_bytes() >> 10
            );
            (ring, Some(thread))
        }
        Err(why) => {
            tracing::info!("the replay buffer stays in RAM: {why}");
            (memory(), None)
        }
    }
}

/// The ring of a session that should hold a match (module doc, A held ring): SSD mode on
/// `held` when the settings say SSD and it can run, else [`session_ring`] on `owner`, whose
/// span is the settings' buffer length. The plan the ring runs on comes back with it.
pub(crate) fn session_ring_holding(
    recording: &RecordingSettings,
    (owner, held): (RingPlan, Option<RingPlan>),
    paths: &AppPaths,
    clock: &SharedClock,
    block: ByteSize,
) -> (ReplayRing, Option<SpillThread>, RingPlan) {
    if let Some(held) = held.filter(|_| recording.buffer_storage == BufferStorage::Ssd) {
        remove_leftovers(paths);
        let ring = paths
            .check_replay_buffer_drive()
            .map_err(|e| format!("its file's drive is no SSD: {e}"))
            .and_then(|()| file_ring(held, paths, clock, (block, FILE_IO)));
        match ring {
            Ok((ring, thread)) => {
                tracing::info!(
                    "the replay buffer holds a whole match on the SSD: {} within {}",
                    held.span,
                    held.budget
                );
                return (ring, Some(thread), held);
            }
            Err(why) => tracing::warn!(
                "the replay buffer keeps its own length of {}, not a match of {}: {why}",
                owner.span,
                held.span
            ),
        }
    }
    let (ring, thread) = session_ring(recording, owner.budget, paths, clock, block);
    (ring, thread, owner)
}

/// The ring in SSD mode with blocks of `block` and its file's `io` (the production choice is
/// [`SSD_BLOCK`] and [`FILE_IO`]), or why it cannot run.
pub(crate) fn ssd_ring(
    recording: &RecordingSettings,
    budget: ByteSize,
    paths: &AppPaths,
    clock: &SharedClock,
    layout: (ByteSize, FileIo),
) -> Result<(ReplayRing, SpillThread), String> {
    paths.check_replay_buffer_drive().map_err(|e| format!("its file's drive is no SSD: {e}"))?;
    file_ring(RingPlan { span: recording.replay_buffer, budget }, paths, clock, layout)
}

/// The ring of `plan` with a new ring file and its spill thread, on whatever drive the file's
/// folder is ([`ssd_ring`] asks first).
pub(crate) fn file_ring(
    plan: RingPlan,
    paths: &AppPaths,
    clock: &SharedClock,
    (block, io): (ByteSize, FileIo),
) -> Result<(ReplayRing, SpillThread), String> {
    let session = SESSIONS.fetch_add(1, Ordering::Relaxed);
    let path = paths.replay_buffer_file(session).map_err(|e| format!("its folder: {e}"))?;
    let slots = spill_slots(plan.budget, block);
    let file = RingFile::create(&path, slots, slot_len(block), io)
        .map_err(|e| format!("its file {}: {e}", path.display()))?;
    let file = Arc::new(file);
    let store = Arc::clone(&file);
    let layout = (block, RAM.clone());
    let (ring, worker) = ReplayRing::with_spill(plan.budget, plan.span, store, layout);
    let thread = SpillThread::spawn(worker, (file, block), clock.clone(), io)
        .map_err(|e| format!("its thread: {e}"))?;
    Ok((ring, thread))
}

/// A slot's bytes: `block`, a multiple of [`SPILL_ALIGN`] as unbuffered I/O needs.
fn slot_len(block: ByteSize) -> u64 {
    let align = u64::try_from(SPILL_ALIGN).unwrap_or(4096);
    block.as_bytes().next_multiple_of(align)
}

/// Logs what SSD mode did in a session that ends (module doc, The spill thread): the counters
/// the status carries in short (`PipelineStats`), and the failed writes and the packets larger
/// than a block it does not. Each such packet stays in RAM (`bsp_ring`, a jumbo block), so their
/// count says whether [`SSD_BLOCK`] holds the game's keyframes.
pub(crate) fn log_session(stats: &RingStats) {
    let ms = |span: bsp_model::time::TimeSpan| span.as_secs_f64() * 1000.0;
    tracing::info!(
        "the replay buffer's session on the SSD ended: {} blocks written, {} kept in RAM ({} \
         with no free slot, {} failed writes), {} packets given up, {} clips refused, {} packets \
         larger than a block, writes {:.2} ms mean, {:.2} ms at most",
        stats.blocks_spilled,
        stats.blocks_kept_in_ram,
        stats.slots_exhausted,
        stats.spill_failures,
        stats.packets_given_up,
        stats.cuts_refused,
        stats.jumbo_blocks,
        ms(stats.mean_write()),
        ms(stats.spill_write_max),
    );
}

/// Removes every file in the ring files' folder that is not open (module doc, The file).
pub(crate) fn remove_leftovers(paths: &AppPaths) {
    let Ok(entries) = fs::read_dir(paths.replay_buffer_dir()) else { return };
    let removed = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        // A ring file still open (another session's, a clip writer's) refuses: it stays.
        .filter(|entry| fs::remove_file(entry.path()).is_ok())
        .count();
    if removed > 0 {
        tracing::info!("removed {removed} replay buffer file(s) a power loss left behind");
    }
}

/// The test seam of the ring files' ends: a session leaves its spill thread (module doc), so its
/// file is deleted a moment after the session, or as much later as the drive's last write takes.
/// The files of the whole process count, so the tests that use it run one at a time.
#[cfg(test)]
pub(crate) mod seam {
    use std::sync::{Condvar, Mutex, PoisonError};

    static OPEN: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

    fn count(change: impl FnOnce(&mut usize)) {
        change(&mut OPEN.0.lock().unwrap_or_else(PoisonError::into_inner));
        OPEN.1.notify_all();
    }

    /// An open ring file; dropped once its handle is closed.
    pub(super) struct Open;

    impl Open {
        pub(super) fn new() -> Self {
            count(|open| *open += 1);
            Self
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            count(|open| *open -= 1);
        }
    }

    /// Blocks until at most `files` ring files are open.
    pub(crate) fn await_open(files: usize) {
        let open = OPEN.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _open =
            OPEN.1.wait_while(open, |open| *open > files).unwrap_or_else(PoisonError::into_inner);
    }
}

#[cfg(test)]
#[path = "spill_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "spill_measure_tests.rs"]
mod measure_tests;
