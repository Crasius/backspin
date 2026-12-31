//! Clips at the engine level (rule `testing`), through the real control and disk paths on the
//! detector tests' harness (`detect_tests`):
//! - The clips folder: a clips folder that cannot be made sends the clip to the fallback folder
//!   and raises the health issue with both folders; the next clip after the folder is back lands
//!   there and clears it, and nothing moves back.
//! - Pending auto clips (module doc, Pending auto clips): a step that ends the run's ring,
//!   buffer or game saves the pending clip of a buffering session and skips that of any other,
//!   and engine stop announces a clip whose report came just before.
//! - A drive that hangs (`clips::disk`, A drive that hangs): engine stop leaves the clip and the
//!   recording it holds, and the next engine tells once what came of each.
//! - A program that dies while it writes a clip (`recording::state`): the clip is one at the next start.
//! - The disk queue (`clips::disk`, The queue): a cut of every pending auto clip fits beside a
//!   manual clip while the disk thread writes another one.
//! - Auto clips per day (`clips::budget`): a game at its limit drops its due clip, and saves the
//!   next one after the user deleted today's clips; manual clips count for nothing, and one that
//!   still waits for the disk counts.
//! - The policy's game (module doc): the policy judges by the kinds the scope's lookup gives for
//!   the run's game.
//! - A long recording marks instead of clipping (module doc): its events are markers of
//!   the recording and no auto clip, a manual clip still saves, and a fight pending at its start
//!   is saved with the events before the start alone.
//! - Bookmarks only mark (module doc): a bookmark makes no clip and its policy never
//!   sees it; it marks the running recording and the auto and manual clips saved after it.

use std::fs;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};

use bsp_model::clip::{ClipKind, Facet, FacetKind, Sidecar};
use bsp_model::control::PipelineEvent;
use bsp_model::event::RoundState::{Over, Playing};
use bsp_model::event::{Event, EventSource};
use bsp_model::game::GameSource;
use bsp_model::settings::Settings;
use bsp_model::stats::HealthIssue;
use bsp_model::time::{Clock as _, ManualClock, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;
use bsp_ring::{FrameKind, RamLimit, ReplayRing, SlotStore};
use bsp_store::AppPaths;
use bsp_store::library;
use bsp_store::library::catalogue::Catalogue;

use super::super::detect_tests::{
    CAPTURE, Harness, NEWER_GAME, OBJECTIVE, OWN_GAME, at, edit_rules, live_on, moments, near,
    settings, shown,
};
use super::super::session::Input;
use super::super::{Control, Scope, effects, games};
use crate::clips::disk::writes::Writes;
use crate::recording::state;
use crate::recording::writer::{RecordingOutcome, WriterParts};
use crate::recording::{Feeds, RecordingRun};
use crate::ring::SharedRing;
use crate::test_kinds::declared;

/// The detector saw a kill at `secs` (`detect_tests`: its event arrives after its ticks).
fn kill(harness: &mut Harness, secs: i64) {
    harness.detect(declared("the-finals", "kill"), secs);
}

/// The tests' settings with every pair of THE FINALS' kills a fight of its own: no fight span,
/// no watch, no pause between clips.
fn every_pair_a_fight() -> Settings {
    let mut settings = settings();
    edit_rules(&mut settings, "the-finals", |rules| {
        rules.fight_span = TimeSpan::ZERO;
        rules.watch = TimeSpan::ZERO;
        rules.cooldown = TimeSpan::ZERO;
    });
    settings
}

#[test]
fn an_auto_clip_file_is_named_after_its_events_and_the_sidecar_holds_the_same_markers() {
    let mut harness = Harness::session("clip-name", "the-finals", settings());
    harness.stream();
    kill(&mut harness, 20);
    kill(&mut harness, 25);
    harness.run_to(at(120));
    let clips = harness.auto_clips(1);
    let saved = harness.saved();
    let name = saved[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.ends_with(" 2 kills.mp4"), "{name}");
    assert_eq!(clips[0].markers.len(), 2, "the name's two kills are the sidecar's");
    harness.end();
}

/// Regression: a program told the library of its clips only while it had the catalogue open itself, and
/// the recorder never had, so its clip waited for somebody's next look at all folders.
#[test]
fn a_saved_clip_is_told_to_another_program_without_a_look() {
    let mut harness = Harness::session("clip-told", "the-finals", settings());
    // A clips folder that comes into being is no news of one clip.
    fs::create_dir_all(harness.control.paths.clips_dir()).unwrap();
    let other = Catalogue::of(&harness.control.paths);
    other.look();
    let before = other.read(None);
    assert!(before.is_whole && before.clips.is_empty() && before.mark.is_some());

    harness.stream();
    kill(&mut harness, 20);
    kill(&mut harness, 25);
    harness.run_to(at(120));
    while harness.saved().is_empty() {
        harness.take_next();
    }

    let news = other.read(before.mark);
    let told: Vec<_> = news.clips.iter().map(|own| own.entry.video_path.clone()).collect();
    assert_eq!((news.is_whole, told), (false, harness.saved()));
    drop(other);
    harness.end();
}

#[test]
fn a_clip_whose_clips_folder_cannot_be_made_lands_in_the_fallback_folder_and_says_so() {
    let mut harness = Harness::session("fallback", "the-finals", settings());
    harness.stream();
    // A file where the clips folder's drive would be: no folder can be made under it.
    let base = harness.control.paths.clone();
    let unplugged = base.clips_dir().parent().unwrap().join("unplugged");
    fs::write(&unplugged, b"not a folder").unwrap();
    let folder = unplugged.join("Clips");
    let (config, local) = (base.config_dir().to_owned(), base.local_dir().to_owned());
    harness.control.paths = AppPaths::new(config, local, folder.clone());
    harness.control.library = Catalogue::of(&harness.control.paths);
    let fallback = harness.control.paths.fallback_clips_dir();

    // Two kills make one auto clip (the minimum of kills is 2).
    kill(&mut harness, 20);
    kill(&mut harness, 25);
    harness.run_to(at(120));
    let first = harness.auto_clips(1);
    assert_eq!(first.len(), 1, "the library lists the fallback folder's clip");
    let saved = harness.saved();
    assert!(saved[0].starts_with(&fallback) && saved[0].is_file(), "{}", saved[0].display());
    harness.run_to(at(122));
    let issue = HealthIssue::ClipsFolderUnavailable { folder: folder.clone(), fallback };
    assert_eq!(harness.control.health.issues(), std::slice::from_ref(&issue));

    // The drive is back: the next clip goes to the clips folder, the issue goes, and the first
    // clip stays where it is.
    fs::remove_file(&unplugged).unwrap();
    kill(&mut harness, 130);
    kill(&mut harness, 135);
    harness.run_to(at(240));
    assert_eq!(harness.auto_clips(2).len(), 2, "both folders' clips are listed");
    let saved = harness.saved();
    assert!(saved[1].starts_with(&folder), "{}", saved[1].display());
    assert!(saved[0].is_file(), "nothing moves back on its own");
    harness.run_to(at(242));
    assert_eq!(harness.control.health.issues(), []);
    harness.end();
}

/// A clip knows when its first picture was taken, whenever it is asked for and written: the event
/// a marker stands for is as long after that as the marker says.
#[test]
fn an_auto_and_a_manual_clip_say_when_their_first_picture_was_taken() {
    let mut harness = Harness::session("clip-began", "the-finals", settings());
    let start = harness.control.clock.wall_now();
    harness.stream();
    kill(&mut harness, 20);
    kill(&mut harness, 25);
    let manual = shown(&mut harness, 30);
    harness.run_to(at(120));
    let auto = harness.auto_clips(1).remove(0);
    for clip in [&manual, &auto] {
        let began = clip.began.expect("the recorder knows it");
        let marked: Vec<_> = clip.markers.iter().map(|marker| began + marker.at).collect();
        let kills = [20, 25].map(|secs| start + TimeSpan::from_secs(secs));
        assert_eq!(marked, kills, "{:?}", clip.kind);
        assert!(began < clip.created, "and not when it was saved");
    }
    harness.end();
}

/// The session's phase while the fight is pending.
#[derive(Clone, Copy, Debug)]
enum Phase {
    Buffering,
    /// A recording with the buffer on.
    Recording,
    /// The buffer toggled off: idle, the pipeline stopped.
    Idle,
    /// A recording with the buffer toggled off: the pipeline and the ring run.
    RecordingBufferOff,
}

/// Puts the harness's buffering session into `phase`. A recording is the session's phase alone:
/// its writer would start a thread.
fn enter(harness: &mut Harness, phase: Phase) {
    let record = Input::ToggleRecording { at: at(1) };
    match phase {
        Phase::Buffering => {}
        Phase::Recording => {
            harness.control.holder_run_mut().session.apply(record, true, at(1)).unwrap();
        }
        Phase::Idle => {
            effects::apply_input(&mut harness.control, 0, Input::ToggleBuffer, "test").unwrap();
        }
        Phase::RecordingBufferOff => {
            let session = &mut harness.control.holder_run_mut().session;
            session.apply(record, true, at(1)).unwrap();
            session.apply(Input::ToggleBuffer, true, at(1)).unwrap();
        }
    }
}

/// How many clips of `kind` were announced.
fn clips_of(events: &[PipelineEvent], kind: ClipKind) -> usize {
    let of_kind =
        |e: &&PipelineEvent| matches!(e, PipelineEvent::ClipSaved { kind: k, .. } if *k == kind);
    events.iter().filter(of_kind).count()
}

fn failures(events: &[PipelineEvent]) -> Vec<&PipelineEvent> {
    events.iter().filter(|e| matches!(e, PipelineEvent::CommandFailed { .. })).collect()
}

/// Regression: the game went away while a fight was
/// pending, and its clip was skipped as if the buffer were off. Every step that ends the ring,
/// the buffer or the game saves the pending clip of a buffering session, exactly one, and skips
/// it otherwise. Engine stop is the step `None`.
#[test]
fn a_step_that_ends_the_session_saves_the_pending_auto_clip_only_when_it_was_buffering() {
    let cases = [
        ("gone", Phase::Buffering, Some(Input::GameGone), 1),
        ("toggle", Phase::Buffering, Some(Input::ToggleBuffer), 1),
        ("stop", Phase::Buffering, None, 1),
        ("recording-toggle", Phase::Recording, Some(Input::ToggleBuffer), 1),
        ("idle-gone", Phase::Idle, Some(Input::GameGone), 0),
        ("recording-off-gone", Phase::RecordingBufferOff, Some(Input::GameGone), 0),
    ];
    for (name, phase, step, expected) in cases {
        let mut harness = Harness::session(&format!("pending-{name}"), "the-finals", settings());
        harness.stream();
        enter(&mut harness, phase);
        // Two kills, the minimum: the fight's watch runs to 55 s, so at 30 s nothing is due.
        kill(&mut harness, 20);
        kill(&mut harness, 25);
        harness.run_to(at(30));
        assert_eq!(
            harness.control.holder_run().policy.stats().requests,
            0,
            "{name}: nothing due yet"
        );
        if let Some(step) = step {
            effects::apply_input(&mut harness.control, 0, step, "test").unwrap();
            let requests = harness.control.holder_run().policy.stats().requests;
            assert_eq!(requests, 1, "{name}: the fight was cut before the step");
        }
        let events = harness.shutdown();
        assert_eq!(clips_of(&events, ClipKind::Auto), expected, "{name}");
        assert!(failures(&events).is_empty(), "{name}: {:?}", failures(&events));
    }
}

/// Regression: engine stop saw the disk thread finished and left its last clip's report untaken, so
/// the clip was written but never announced.
#[test]
fn engine_stop_announces_a_clip_that_was_written_just_before() {
    let mut harness = Harness::session("late-report", "the-finals", settings());
    harness.stream();
    kill(&mut harness, 20);
    kill(&mut harness, 25);
    harness.run_to(at(30));
    super::flush_policy(&mut harness.control, 0);
    harness.control.writes.await_idle();
    let events = harness.shutdown();
    assert_eq!(clips_of(&events, ClipKind::Auto), 1);
    assert!(failures(&events).is_empty(), "{:?}", failures(&events));
}

/// A ring file in RAM whose reads hang until the test lets them go.
#[derive(Default)]
struct HangingDrive {
    slots: Mutex<Vec<Vec<u8>>>,
    /// Whether a read began, and whether it may end.
    read: Mutex<(bool, bool)>,
    changed: Condvar,
    is_full: AtomicBool,
}

impl HangingDrive {
    /// A ring of 64 KiB blocks on this drive with 30 s of video.
    fn ring(self: &Arc<Self>) -> SharedRing {
        let (budget, block) = (ByteSize::from_mib(16), ByteSize::from_bytes(64 << 10));
        let layout = (block, RamLimit::new(budget));
        let (mut ring, worker) =
            ReplayRing::with_spill(budget, TimeSpan::from_secs(60), self.clone(), layout);
        for n in 0..=30 * 60_i64 {
            let kind = if n % 60 == 0 { FrameKind::Key } else { FrameKind::Delta };
            ring.push_video(Timestamp::from_hns(n * 10_000_000 / 60), kind, &[7; 1_000]);
            while worker.try_step(&ManualClock::default(), |_, _| {}) {}
        }
        assert!(ring.stats().blocks_spilled > 20, "{:?}", ring.stats());
        SharedRing::of(ring)
    }

    fn await_read(&self) {
        let read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let began = self.changed.wait_while(read, |(began, _)| !*began);
        drop(began.unwrap_or_else(PoisonError::into_inner));
    }

    /// The reads that hang come to an end; they fail when the drive `is_full`.
    fn let_go(&self, is_full: bool) {
        self.is_full.store(is_full, Ordering::Relaxed);
        self.read.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
        self.changed.notify_all();
    }
}

impl SlotStore for HangingDrive {
    fn write(&self, slot: u32, bytes: &[u8]) -> io::Result<()> {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = usize::try_from(slot).map_err(io::Error::other)?;
        let len = slots.len().max(slot + 1);
        slots.resize(len, Vec::new());
        slots[slot] = bytes.to_vec();
        Ok(())
    }

    fn read(&self, slot: u32, buf: &mut [u8]) -> io::Result<()> {
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        read.0 = true;
        self.changed.notify_all();
        let done = self.changed.wait_while(read, |(_, may_end)| !*may_end);
        drop(done.unwrap_or_else(PoisonError::into_inner));
        if self.is_full.load(Ordering::Relaxed) {
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        let slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = usize::try_from(slot).map_err(io::Error::other)?;
        buf.copy_from_slice(&slots[slot][..buf.len()]);
        Ok(())
    }
}

/// A recording that was stopped and whose writer has not come to its end, as on a drive that hangs,
/// until its feeds go: no frame came, so it fails then.
fn hanging_recording(harness: &mut Harness) -> Feeds {
    let control = &mut harness.control;
    let (writes, number) = (control.writes.clone(), control.writes.next_recording());
    let (recording, feeds) = writer(control, move |outcome| writes.recorded(number, outcome));
    control.finishing.push((number, recording));
    feeds
}

/// Regression: the computer went to sleep while a drive held a clip and a recording. The stop waited
/// for the recording for as long as the drive did, so nothing recorded after the computer woke up,
/// and what came of the clip was told to nobody.
#[test]
fn what_a_drive_holds_past_a_stop_is_told_once_by_the_next_engine() {
    for is_full in [false, true] {
        let name = format!("held-{is_full}");
        let mut harness = Harness::session(&name, "the-finals", settings());
        let drive = Arc::new(HangingDrive::default());
        harness.control.holder_run_mut().live = Some(live_on(Arc::new(drive.ring())));
        harness.run_to(at(30));
        let feeds = hanging_recording(&mut harness);
        harness.control.patience = TimeSpan::ZERO;
        super::save_manual(&mut harness.control, None, at(30)).unwrap();
        drive.await_read();
        let kept = harness.kept();
        let (events, _root) = harness.stop();
        assert_eq!(clips_of(&events, ClipKind::Manual), 0, "the stop waited for neither");
        assert!(failures(&events).is_empty(), "{:?}", failures(&events));

        let next = Harness::next_session(&name, "the-finals", settings(), kept);
        assert_eq!(next.control.finishing.len(), 1, "the recording is the next one's");
        drive.let_go(is_full);
        drop(feeds);
        let events = next.shutdown();
        assert_eq!(clips_of(&events, ClipKind::Manual), usize::from(!is_full));
        let failed = failures(&events);
        assert_eq!(failed.len(), 1 + usize::from(is_full), "each once: {failed:?}");
    }
}

/// Regression (30 December): a program that died after a clip's last byte and before its sidecar left a
/// video that the library does not know.
#[test]
fn a_clip_whose_program_dies_before_its_sidecar_is_one_at_the_next_start() {
    let mut harness = Harness::session("died-saving", "the-finals", settings());
    let drive = Arc::new(HangingDrive::default());
    harness.control.holder_run_mut().live = Some(live_on(Arc::new(drive.ring())));
    kill(&mut harness, 20);
    harness.run_to(at(30));
    super::save_manual(&mut harness.control, None, at(30)).unwrap();
    drive.await_read();
    let paths = harness.control.paths.clone();
    let mut on_record = state::on_record(paths.local_dir()).unwrap();
    let on_record = on_record.pop().expect("a clip that is being written is on record");
    let left = fs::read(&on_record).unwrap();
    drive.let_go(false);
    let saved = harness.clips(ClipKind::Manual, 1).remove(0);
    let video = harness.saved_files().remove(0);
    assert!(!on_record.exists(), "it has its sidecar");
    assert_eq!(saved.markers.len(), 1);

    let name = video.file_name().unwrap().to_str().unwrap().to_owned();
    let hidden = format!(".{name}.4711-0.part");
    for left_as in [name, hidden] {
        fs::remove_file(video.with_extension("json")).unwrap();
        fs::rename(&video, video.with_file_name(&left_as)).unwrap();
        fs::write(&on_record, &left).unwrap();
        let clip = state::recover(&Catalogue::of(&paths)).remove(0).unwrap();
        assert_eq!(clip.video_path, video, "{left_as}");
        let own = clip.sidecar;
        assert_eq!((own.id, own.kind, &own.markers), (saved.id, saved.kind, &saved.markers));
        assert!(near(own.duration, saved.duration), "{left_as}: {}", own.duration);
        assert!(!on_record.exists());
    }
    harness.end();
}

/// Regression: while the disk was busy the clips that waited for it were not counted, and a game got
/// more than its auto clips per day.
#[test]
fn a_clip_still_being_written_counts_for_the_day() {
    let mut settings = every_pair_a_fight();
    // One clip of any size uses up the day.
    edit_rules(&mut settings, "the-finals", |rules| rules.daily_budget = ByteSize::from_bytes(1));
    let mut harness = Harness::session("still-written", "the-finals", settings);
    harness.stream();
    harness.run_to(at(60));
    let (entered, writing) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    harness.write_with(gated(entered, gate));
    super::save_manual(&mut harness.control, None, at(60)).unwrap();
    writing.recv().expect("the first clip is written");
    // Two fights while the disk is busy, as below; the first one's clip uses up the day.
    for secs in [20, 26] {
        kill(&mut harness, secs);
        kill(&mut harness, secs + 1);
    }
    super::flush_policy(&mut harness.control, 0);
    assert_eq!(harness.control.holder_run().policy.stats().requests, 2);
    drop(release);
    let events = harness.shutdown();
    assert_eq!(clips_of(&events, ClipKind::Auto), 1, "the second found the first in the library");
}

/// Regression: the disk queue had room for 4 jobs, the
/// trigger policy holds 5 groups, so a cut of every pending auto clip that came while a clip was
/// written and a manual clip waited failed with "Earlier clips are still being written". The cut
/// makes all 5 groups clips (`bsp_policy`, poll order), and with the manual clip the 6 jobs
/// fill the queue exactly.
#[test]
fn a_cut_of_every_pending_auto_clip_fits_the_disk_queue_beside_a_manual_clip() {
    let mut harness = Harness::session("flush-burst", "the-finals", every_pair_a_fight());
    harness.stream();
    harness.run_to(at(60));

    // A disk thread that holds each report until the test lets it go, so its first clip stays
    // the one being written while the others queue.
    let (entered, writing) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    harness.write_with(gated(entered, gate));
    super::save_manual(&mut harness.control, None, at(60)).unwrap();
    writing.recv().expect("the first clip is written");
    super::save_manual(&mut harness.control, None, at(60)).unwrap();

    // Five fights of two kills each, all past, with no poll between them: four final groups wait
    // and the fifth is open. A fight's window ends 5 s after its first kill (the multi-kill's 4 s
    // after its second), so the next fight comes 6 s later. The clock stays at 60 s, so `kill`
    // only delivers the event.
    for secs in [20, 26, 32, 38, 44] {
        kill(&mut harness, secs);
        kill(&mut harness, secs + 1);
    }
    super::flush_policy(&mut harness.control, 0);
    let stats = harness.control.holder_run().policy.stats();
    drop(release);

    let events = harness.shutdown();
    assert!(failures(&events).is_empty(), "{:?}", failures(&events));
    assert_eq!(clips_of(&events, ClipKind::Manual), 2);
    assert_eq!((stats.requests, stats.groups_dropped), (5, 0), "{stats:?}");
    assert_eq!(clips_of(&events, ClipKind::Auto), 5);
}

/// Writes whose disk thread tells `entered` of each report and holds it until `gate` lets it go.
fn gated(entered: mpsc::Sender<()>, gate: mpsc::Receiver<()>) -> Writes {
    let gate = Mutex::new(gate);
    Writes::tapped(move |_report| {
        let _test_gone = entered.send(());
        let _released = gate.lock().unwrap_or_else(PoisonError::into_inner).recv();
    })
}

/// Two kills from `secs` on and the 10 s in which their clip comes due.
fn fight(harness: &mut Harness, secs: i64) {
    kill(harness, secs);
    kill(harness, secs + 1);
    harness.run_to(at(secs + 10));
}

/// Regression: 17 auto clips used up the game's auto clips
/// per day, the user deleted all of them, and every auto clip after that was still dropped, an
/// Ace among them: the limit counted what the recorder had written. It counts what the library
/// holds (`clips::budget`), so the clip after the deletion is saved, and a manual clip saved in
/// between takes nothing from the limit.
#[test]
fn deleted_clips_free_a_games_auto_clips_per_day() {
    let mut settings = every_pair_a_fight();
    // One clip of any size uses up the day.
    edit_rules(&mut settings, "the-finals", |rules| rules.daily_budget = ByteSize::from_bytes(1));
    let mut harness = Harness::session("per-day", "the-finals", settings);
    harness.stream();
    let game = harness.control.holder_run().session.game().cloned().unwrap();

    fight(&mut harness, 20);
    assert_eq!(harness.auto_clips(1).len(), 1, "under the limit");
    let first = harness.saved()[0].clone();
    let size = ByteSize::from_bytes(fs::metadata(&first).unwrap().len());
    assert_eq!(harness.control.budget.saved(&game), size);

    // The limit is reached: the disk thread reads the library (one report) and drops the clip
    // (another).
    let reports = harness.disk_reports();
    fight(&mut harness, 40);
    harness.await_disk_reports(reports + 2);
    assert_eq!(harness.saved().len(), 1, "the library holds the limit: dropped");
    assert_eq!(harness.control.holder_run().policy.stats().requests, 2);

    // A manual clip is saved at the limit and counts for nothing.
    super::save_manual(&mut harness.control, None, at(50)).unwrap();
    assert_eq!(harness.manual_clips(1).len(), 1);
    assert_eq!(harness.control.budget.saved(&game), size);

    // The user deletes the auto clip's files by hand; the manual clip stays in the library.
    for extension in ["mp4", "json", "jpg"] {
        let _no_picture = fs::remove_file(first.with_extension(extension));
    }
    assert!(!first.exists());
    assert_eq!(
        library::scan(&Catalogue::of(&harness.control.paths)).entries.len(),
        1,
        "the manual clip"
    );
    fight(&mut harness, 60);
    let clips = harness.auto_clips(2);
    assert_eq!(clips.len(), 1, "the deleted clip is gone, the next one is saved");
    let second = harness.saved()[1].clone();
    let size = ByteSize::from_bytes(fs::metadata(&second).unwrap().len());
    assert_eq!(harness.control.budget.saved(&game), size, "the count is the library's");
    let events = harness.shutdown();
    assert!(failures(&events).is_empty(), "{:?}", failures(&events));
}

/// A game's own kind is handled like every other: the test game's `objective`, which
/// no shipped game declares, makes an auto clip named by its own words once the scope knows the
/// game, and none once the user switched its choice off.
#[test]
fn a_games_own_kind_makes_a_clip_named_by_its_words_and_none_when_switched_off() {
    let mut off = settings();
    off.auto_clips.edit(&OWN_GAME.game_id(), OWN_GAME.events, |rules| {
        rules.target_mut(OBJECTIVE.id).expect("the game's own kind").enabled = false;
    });
    for (name, settings, made) in [("objective-on", settings(), 1), ("objective-off", off, 0)] {
        let mut harness = Harness::new(name, OWN_GAME.id, settings);
        harness.control.scope = Scope::default().with_integration(&OWN_GAME);
        super::name_game(&mut harness.control, 0);
        harness.run_to(at(50));
        let event = Event::new(&OBJECTIVE, at(50), EventSource::GameApi);
        super::on_source_event(&mut harness.control, 0, GameSource::LocalApiPush, event);
        harness.run_to(at(200));
        assert_eq!(harness.control.holder_run().policy.stats().requests, made, "{name}");
        if made == 1 {
            let clips = harness.auto_clips(1);
            assert_eq!(clips[0].event_title().as_deref(), Some("Objective"), "{name}");
            assert_eq!(moments(&clips[0]), [OBJECTIVE.id], "{name}");
        } else {
            assert!(harness.saved().is_empty(), "{name}");
        }
        harness.end();
    }
}

/// A new version of the game's package while the game runs: the run goes on with its replay buffer,
/// the new kind makes a clip, and so does the one the new version lacks, which the detector of
/// before may still tell.
#[test]
fn the_kinds_of_a_games_new_version_count_beside_those_of_the_one_before() {
    let mut settings = settings();
    settings.auto_clips.edit(&OWN_GAME.game_id(), OWN_GAME.events, |rules| {
        rules.fight_span = TimeSpan::ZERO;
        rules.watch = TimeSpan::ZERO;
        rules.cooldown = TimeSpan::ZERO;
    });
    let mut harness = Harness::new("new-rules", OWN_GAME.id, settings);
    harness.control.scope = Scope::default().with_integration(&OWN_GAME);
    super::name_game(&mut harness.control, 0);
    let ring_of = |harness: &Harness| {
        let live = harness.control.holder_run().live.as_ref();
        Arc::clone(live.expect("the run buffers").ring())
    };
    let ring = ring_of(&harness);
    harness.run_to(at(20));
    harness.control.scope = Scope::default().with_integration(&NEWER_GAME);
    games::take_changed(&mut harness.control);
    for (kind, secs) in [(&OBJECTIVE, 21), (&CAPTURE, 80)] {
        harness.run_to(at(secs));
        let event = Event::new(kind, at(secs), EventSource::Detector);
        super::on_source_event(&mut harness.control, 0, GameSource::ScreenRules, event);
    }
    harness.run_to(at(140));
    let stats = harness.control.holder_run().policy.stats();
    assert_eq!(stats.requests, 2, "{stats:?}");
    let clips = harness.auto_clips(2);
    let titles: Vec<_> = clips.iter().filter_map(Sidecar::event_title).collect();
    assert_eq!(titles, ["Objective", "Capture"]);
    assert!(Arc::ptr_eq(&ring, &ring_of(&harness)), "the same replay buffer");
    games::take_changed(&mut harness.control);
    assert_eq!(harness.control.holder_run().kinds.len(), 2, "each kind once");
    harness.end();
}

/// Starts the holder's long recording at `secs`: its session records, and a writer runs on feeds
/// the test holds (the harness has no video thread to take them, and a writer whose feeds end
/// before a frame ends the recording). The test reads the marker log instead of a file
/// (`recording::writer`'s tests write the sidecar from the log); dropping the feeds ends it.
fn record(harness: &mut Harness, secs: i64) -> Feeds {
    harness.run_to(at(secs));
    let toggle = Input::ToggleRecording { at: at(secs) };
    harness.control.holder_run_mut().session.apply(toggle, true, at(secs)).unwrap();
    let (recording, feeds) = writer(&harness.control, drop);
    harness.control.recording = Some((1, recording));
    feeds
}

/// A recording's writer on the holder's tracks, and the feeds it waits for.
fn writer(
    control: &Control,
    report: impl FnOnce(RecordingOutcome) + Send + 'static,
) -> (RecordingRun, Feeds) {
    let run = control.holder_run();
    let draft = control.draft(run.game(), &run.settings, ClipKind::Recording);
    let tracks = Arc::clone(run.live.as_ref().expect("the holder's pipeline").specs());
    let library = Arc::clone(&control.library);
    let build = |video, audio, markers| WriterParts {
        video,
        audio,
        specs: tracks,
        draft,
        library,
        utc_offset_minutes: 0,
        markers,
        rate_changed: Arc::default(),
        facets: Arc::default(),
        known: Arc::default(),
        input: None,
        pictures_ended: Box::new(|_| {}),
    };
    RecordingRun::start(1 << 16, 1 << 16, build, report).unwrap()
}

/// The kind and time of each marker of the running recording.
fn recorded(harness: &Harness) -> Vec<(&'static str, Timestamp)> {
    let (_, recording) = harness.control.recording.as_ref().expect("a running recording");
    recording.markers().iter().map(|event| (event.kind.id(), event.time)).collect()
}

/// While the holder's long recording runs, a fight becomes markers of
/// the recording at its kills' times and of their kind, and no auto clip; the policy sees none
/// of it. The same fight before the recording makes its clip, and a manual clip during the
/// recording still saves, with the fight as its markers.
#[test]
fn an_event_during_a_long_recording_marks_it_and_saves_no_auto_clip() {
    let mut harness = Harness::session("recording-marks", "the-finals", every_pair_a_fight());
    harness.stream();
    fight(&mut harness, 20);
    assert_eq!(harness.auto_clips(1).len(), 1, "without a recording the fight is a clip");

    let feeds = record(&mut harness, 40);
    let before = harness.control.holder_run().policy.stats();
    fight(&mut harness, 50);
    harness.run_to(at(90));
    assert_eq!(harness.control.holder_run().policy.stats(), before, "the policy saw nothing");
    assert_eq!(recorded(&harness), [("kill", at(50)), ("kill", at(51))]);

    let manual = shown(&mut harness, 60);
    assert_eq!(moments(&manual), ["kill", "kill"], "a manual clip still saves, marked");
    // The disk thread writes in order: an auto clip of the fight would have come before.
    assert_eq!(harness.saved().len(), 1, "no auto clip during the recording");
    drop(feeds);
    harness.end();
}

/// A fight pending when the recording starts: its clip is saved as planned, with the
/// two kills before the start alone; the kill during the recording joins it not and extends its
/// window not, and is the recording's marker.
#[test]
fn a_fight_pending_when_the_recording_starts_is_saved_with_its_events_before_the_start() {
    let mut harness = Harness::session("recording-pending", "the-finals", settings());
    harness.stream();
    kill(&mut harness, 20);
    kill(&mut harness, 25);
    let feeds = record(&mut harness, 30);
    kill(&mut harness, 40);
    harness.run_to(at(120));
    let clips = harness.auto_clips(1);
    assert_eq!(moments(&clips[0]), ["kill", "kill"], "the kills before the start");
    // 8 s to 29 s: the first kill's 12 s before and the second's 4 s after.
    assert!(near(clips[0].duration, TimeSpan::from_secs(21)), "{}", clips[0].duration);
    assert_eq!(harness.control.holder_run().policy.stats().merged, 1, "only the second kill");
    assert_eq!(recorded(&harness), [("kill", at(40))]);
    drop(feeds);
    harness.end();
}

/// A running recording of the holder logs its course, each change of the
/// round state once at its time and each new match with its facets, so a split of it later cuts
/// by round and files each clip under its match.
#[test]
fn a_long_recording_logs_its_round_changes_and_new_matches() {
    let mut harness = Harness::session("recording-course", "the-finals", settings());
    harness.stream();
    let feeds = record(&mut harness, 30);
    let run = harness.control.holder().expect("a holder");
    let game = harness.holder().cloned().expect("a holder");
    for (state, secs) in [(Playing, 40), (Playing, 45), (Over, 60), (Playing, 70)] {
        super::facts::round_stated(&mut harness.control, run, (state, at(secs)), at(secs));
    }
    let map = |name| vec![Facet::new(FacetKind::Map, name).unwrap()];
    super::match_stated(&mut harness.control, &game, at(50), &map("de_mirage"));
    super::match_stated(&mut harness.control, &game, at(55), &map("de_mirage"));
    super::match_stated(&mut harness.control, &game, at(80), &map("de_nuke"));

    let (_, recording) = harness.control.recording.as_ref().expect("a running recording");
    assert_eq!(recording.rounds(), [(at(40), Playing), (at(60), Over), (at(70), Playing)]);
    assert_eq!(recording.matches(), [(at(50), map("de_mirage")), (at(80), map("de_nuke"))]);
    drop(feeds);
    harness.end();
}

/// The bookmark hotkey only marks. Alone it makes no clip,
/// and the policy never sees it, so it starts, joins and extends no fight; an auto clip saved
/// after it whose window holds it shows it, and so do a running recording and a manual clip.
#[test]
fn a_bookmark_makes_no_clip_and_marks_a_recording_and_the_clips_saved_after_it() {
    let mut harness = Harness::session("bookmark-marks", "the-finals", every_pair_a_fight());
    harness.stream();
    harness.run_to(at(20));
    let before = harness.control.holder_run().policy.stats();
    super::bookmark(&mut harness.control, at(20), None).unwrap();
    harness.run_to(at(120));
    assert_eq!(harness.control.holder_run().policy.stats(), before, "the policy saw nothing");
    assert!(harness.saved().is_empty(), "a bookmark alone makes no clip");

    // A fight whose window, 118 s to 135 s, holds a bookmark: the clip shows it, and its window
    // is the fight's alone.
    harness.run_to(at(125));
    super::bookmark(&mut harness.control, at(125), None).unwrap();
    fight(&mut harness, 130);
    let clips = harness.auto_clips(1);
    assert_eq!(moments(&clips[0]), ["bookmark", "kill", "kill"]);
    assert!(near(clips[0].duration, TimeSpan::from_secs(17)), "{}", clips[0].duration);
    assert_eq!(harness.control.holder_run().policy.stats().requests, 1);

    let feeds = record(&mut harness, 150);
    harness.run_to(at(155));
    super::bookmark(&mut harness.control, at(155), None).unwrap();
    assert_eq!(recorded(&harness), [("bookmark", at(155))], "the recording's marker");
    let manual = shown(&mut harness, 160);
    let bookmarks = moments(&manual).into_iter().filter(|id| *id == "bookmark").count();
    assert_eq!(bookmarks, 1, "the manual clip shows the bookmark inside it");
    assert_eq!(harness.saved().len(), 1, "still the fight's clip alone");
    drop(feeds);
    harness.end();
}
