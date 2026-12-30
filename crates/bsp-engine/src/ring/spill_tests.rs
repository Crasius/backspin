//! Tests of a session's ring storage (module doc): the ring file's slots and lifetime, the
//! leftovers of a power loss and the mode a session runs in.

use std::path::PathBuf;

use bsp_model::settings::Settings;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_ring::FrameKind;

use super::*;
use crate::config::RingPlan;

/// A slot of the tests' own ring files.
const SLOT: u64 = 64 * 1024;
/// The sessions' ring budget: a few of [`SSD_BLOCK`].
const BUDGET: ByteSize = ByteSize::from_mib(16);
/// A frame's bytes, each [`MARK`].
const FRAME_BYTES: usize = 100_000;
const MARK: u8 = 7;

/// A test's own data folders under the temp folder, removed at its end.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("bsp-spill-{name}-{}", std::process::id()));
        let _fresh = fs::remove_dir_all(&root);
        Self(root)
    }

    fn paths(&self) -> AppPaths {
        AppPaths::new(self.0.join("config"), self.0.join("local"), self.0.join("clips"))
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.0);
    }
}

/// The names of the files in the ring files' folder.
fn ring_files(paths: &AppPaths) -> Vec<String> {
    let Ok(entries) = fs::read_dir(paths.replay_buffer_dir()) else { return Vec::new() };
    entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

/// A power loss's leftover in the ring files' folder: a ring file nobody holds.
fn leave_behind(paths: &AppPaths) -> PathBuf {
    fs::create_dir_all(paths.replay_buffer_dir()).unwrap();
    let leftover = paths.replay_buffer_dir().join("ring-1-0.bin");
    fs::write(&leftover, [0; 16]).unwrap();
    leftover
}

fn recording(storage: BufferStorage) -> RecordingSettings {
    let mut recording = Settings::default().recording;
    recording.buffer_storage = storage;
    recording
}

fn clock() -> SharedClock {
    SharedClock::new(Arc::new(ManualClock::new(Timestamp::default(), WallTime::default())))
}

/// Pushes the 60 fps frames `frames` of [`FRAME_BYTES`], a keyframe each second.
fn push_frames(ring: &mut ReplayRing, frames: std::ops::Range<i64>) {
    let data = vec![MARK; FRAME_BYTES];
    for n in frames {
        let kind = if n % 60 == 0 { FrameKind::Key } else { FrameKind::Delta };
        ring.push_video(Timestamp::from_hns(n * 166_667), kind, &data);
    }
}

/// Waits on the spill thread until its second write began, so its first came back to the ring,
/// and pushes frame `next`, which takes it back.
fn until_spilled(ring: &mut ReplayRing, thread: &SpillThread, next: i64) {
    thread.file.await_writes(2);
    push_frames(ring, next..next + 1);
    assert!(ring.stats().blocks_spilled > 0, "{:?}", ring.stats());
}

/// Every packet of the ring's whole span reads back as pushed, from RAM or from the file.
fn assert_reads_back(ring: &mut ReplayRing) {
    let end = Timestamp::from_hns(i64::MAX / 2);
    let snapshot = ring.snapshot(Timestamp::default(), end, end).unwrap();
    let mut reader = snapshot.reader();
    for packet in &snapshot {
        let data = reader.data(&packet).unwrap();
        assert!(data.len() == FRAME_BYTES && data.iter().all(|&b| b == MARK), "{packet:?}");
    }
}

#[test]
fn a_ring_file_keeps_each_slot_opens_for_nobody_else_and_goes_when_closed() {
    for unbuffered in [true, false] {
        let io = FileIo { unbuffered, background: false };
        let root = Root::new(if unbuffered { "unbuffered" } else { "buffered" });
        let paths = root.paths();
        let path = paths.replay_buffer_file(0).unwrap();
        let file = RingFile::create(&path, 3, SLOT, io).unwrap();
        assert_eq!(file.file.metadata().unwrap().len(), 3 * SLOT, "sized in slots");
        // Unbuffered I/O takes buffers at a sector boundary.
        let len = usize::try_from(SLOT).unwrap();
        let mut whole = vec![0; len + SPILL_ALIGN];
        let at = whole.as_ptr().align_offset(SPILL_ALIGN);
        let buf = &mut whole[at..at + len];
        for slot in [2_u8, 0] {
            buf.fill(slot + 1);
            file.write(u32::from(slot), buf).unwrap();
        }
        for slot in [0_u8, 2] {
            buf.fill(0);
            file.read(u32::from(slot), buf).unwrap();
            assert!(buf.iter().all(|&b| b == slot + 1), "slot {slot}, {io:?}");
        }
        assert!(File::open(&path).is_err(), "nobody else opens it, {io:?}");
        drop(file);
        assert!(ring_files(&paths).is_empty(), "deleted on close, {io:?}");
    }
}

#[test]
fn a_leftover_ring_file_is_removed_and_an_open_one_stays() {
    let root = Root::new("leftovers");
    let paths = root.paths();
    let open = paths.replay_buffer_file(1).unwrap();
    let io = FileIo { unbuffered: false, background: false };
    let file = RingFile::create(&open, 1, SLOT, io).unwrap();
    leave_behind(&paths);
    remove_leftovers(&paths);
    let name = open.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(ring_files(&paths), [name]);
    drop(file);
}

#[test]
fn memory_settings_keep_the_ring_in_ram_and_make_no_file() {
    let root = Root::new("memory");
    let paths = root.paths();
    leave_behind(&paths);
    let (mut ring, thread) =
        session_ring(&recording(BufferStorage::Memory), BUDGET, &paths, &clock(), SSD_BLOCK);
    assert!(thread.is_none());
    assert!(ring_files(&paths).is_empty(), "the leftover went, no file came");
    push_frames(&mut ring, 0..300);
    assert_eq!(ring.stats().blocks_spilled, 0);
    assert_reads_back(&mut ring);
}

#[test]
fn ssd_settings_spill_into_the_sessions_file_on_an_ssd_and_stay_in_ram_elsewhere() {
    let root = Root::new("ssd");
    let paths = root.paths();
    leave_behind(&paths);
    // The temp folder's drive decides the mode, as the user's local folder's does.
    let on_ssd = paths.check_replay_buffer_drive().is_ok();
    let (mut ring, thread) =
        session_ring(&recording(BufferStorage::Ssd), BUDGET, &paths, &clock(), SSD_BLOCK);
    assert_eq!(thread.is_some(), on_ssd, "SSD mode exactly on an SSD");
    assert_eq!(ring_files(&paths).len(), usize::from(on_ssd), "the session's file, no leftover");
    push_frames(&mut ring, 0..300);
    if let Some(thread) = &thread {
        until_spilled(&mut ring, thread, 300);
        assert_eq!(ring.stats().spill_failures, 0);
    }
    assert_reads_back(&mut ring);
    drop(ring);
    if let Some(thread) = thread {
        thread.leave().join().unwrap();
    }
    assert!(ring_files(&paths).is_empty(), "the file went with the session");
}

/// The next game's buffer waits for no drive.
#[test]
fn a_session_ends_while_a_write_hangs() {
    let root = Root::new("hang");
    let paths = root.paths();
    let (mut ring, thread) = file_ring(plans().0, &paths, &clock(), (SSD_BLOCK, FILE_IO)).unwrap();
    let file = Arc::clone(&thread.file);
    // Every write begins by taking this lock.
    let hanging = file.begun.0.lock().unwrap();
    push_frames(&mut ring, 0..300);
    drop(ring);
    let end = thread.leave();
    drop(hanging);
    end.join().unwrap();
}

/// A plan that holds a match beside the user's: six times the span and the budget.
fn plans() -> (RingPlan, RingPlan) {
    let span = recording(BufferStorage::Ssd).replay_buffer;
    let owner = RingPlan { span, budget: BUDGET };
    let held = RingPlan {
        span: bsp_model::time::TimeSpan::from_hns(span.as_hns() * 6),
        budget: ByteSize::from_mib(96),
    };
    (owner, held)
}

/// A ring in memory never holds a match, whatever its game's report asks for.
#[test]
fn memory_settings_never_take_the_plan_that_holds_a_match() {
    let root = Root::new("held-memory");
    let paths = root.paths();
    let (owner, held) = plans();
    let memory = recording(BufferStorage::Memory);
    let (ring, thread, plan) =
        session_ring_holding(&memory, (owner, Some(held)), &paths, &clock(), SSD_BLOCK);
    assert_eq!(plan, owner);
    assert!(thread.is_none());
    assert_eq!(ring.budget(), owner.budget);
    assert_eq!(ring_files(&paths), Vec::<String>::new());
}

/// SSD mode takes the plan that holds a match where its file can be made; on a drive
/// that is no SSD the session runs on the user's plan, in memory as before.
#[test]
fn ssd_settings_take_the_plan_that_holds_a_match_on_an_ssd_and_the_owners_elsewhere() {
    let root = Root::new("held-ssd");
    let paths = root.paths();
    let (owner, held) = plans();
    let on_ssd = paths.check_replay_buffer_drive().is_ok();
    let ssd = recording(BufferStorage::Ssd);
    let (ring, thread, plan) =
        session_ring_holding(&ssd, (owner, Some(held)), &paths, &clock(), SSD_BLOCK);
    assert_eq!(plan, if on_ssd { held } else { owner });
    assert_eq!(thread.is_some(), on_ssd);
    assert_eq!(ring.budget(), plan.budget);
    // Without a report there is nothing to hold.
    let (other, other_thread, plan) =
        session_ring_holding(&ssd, (owner, None), &paths, &clock(), SSD_BLOCK);
    assert_eq!((plan, other.budget()), (owner, owner.budget));
    drop((ring, other));
    for thread in [thread, other_thread].into_iter().flatten() {
        thread.leave().join().unwrap();
    }
    assert!(ring_files(&paths).is_empty(), "the files went with their sessions");
}

/// A file that cannot be made for the match (a folder that is no folder here; a volume
/// without room for it in the field) falls back to the user's plan.
#[test]
fn a_held_file_that_cannot_be_made_falls_back_to_the_owners_plan() {
    let root = Root::new("held-fallback");
    let paths = root.paths();
    let (owner, held) = plans();
    let (ring, thread) = file_ring(held, &paths, &clock(), (SSD_BLOCK, FILE_IO)).unwrap();
    assert_eq!(ring.budget(), held.budget, "the file can be made");
    drop(ring);
    thread.leave().join().unwrap();
    assert!(ring_files(&paths).is_empty(), "and went with its ring");
    // The ring files' folder is a file: no ring file can be made in it.
    fs::remove_dir_all(paths.replay_buffer_dir()).unwrap();
    fs::write(paths.replay_buffer_dir(), [0; 4]).unwrap();
    assert!(file_ring(held, &paths, &clock(), (SSD_BLOCK, FILE_IO)).is_err());
    let ssd = recording(BufferStorage::Ssd);
    let (ring, thread, plan) =
        session_ring_holding(&ssd, (owner, Some(held)), &paths, &clock(), SSD_BLOCK);
    assert_eq!(plan, owner, "the user's plan, whatever the mode");
    assert!(thread.is_none(), "no file for the user's plan either: memory");
    assert_eq!(ring.budget(), owner.budget);
}
