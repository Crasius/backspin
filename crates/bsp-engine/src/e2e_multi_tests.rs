//! The end-to-end check of two games: two
//! pattern windows from two binaries are two running games, each with its own replay buffer, and
//! a scripted focus hands the capture between them 20 times. Window A is this test binary
//! ([`e2e_tests::e2e_pattern_window_process`](crate::e2e_tests)); window B is the same child test
//! run from a copy of the binary under [`B_EXE`] in the run's temp folder, so the watcher sees
//! two executables and game B lists the copy's name. The engine is scoped to the two children
//! (`Engine::start_scoped`, `Scope::only`) with two game ids no built-in game has, and its focus
//! is the test's script (`Scope::with_focus`), so it never sees a game of the user's.
//!
//! The run asserts, in this order: the engine reports two runs; the first packet of every
//! resumed stretch is a keyframe whose AV1 sequence header is byte-equal to the ring's kept
//! header (no generation began); after the 20 switches a clip of A's first stretch still cuts,
//! A's video spec is the one of its first open and the video threads opened again (the kept
//! level, after a live bitrate change of A from 20 to 5 Mbit/s whose fresh open would pick
//! another level, which game B shows: it opens fresh at 5 Mbit/s); the 20 switches started no
//! capture session beyond one per game (`control::live::capture`: a parked run keeps its WGC
//! session); a recording runs after them;
//! B's parked buffer, shortened to 5 s, is released, in SSD mode with its ring file; the encoder
//! queue stays at most 2 deep outside the gaps; every manual clip cut at the end of a hold and the
//! recording decode with every pattern counter rising inside their stretch, start at a keyframe, have one audio track (the one kind enabled) and their game
//! audio within one AAC frame of the video (`e2e_tests`' A/V check); last, dedicated GPU memory
//! stays level across the switches (GPU memory, below). It prints the PL-07 numbers of
//! several games at once: the switch gap split into focus to decision and decision to the new
//! holder's first keyframe, the control thread's longest block for a hand-over, the frames
//! dropped and duplicated outside the gaps, which depend on how busy the machine is, private bytes with one buffer
//! and with two, and dedicated GPU memory across the switches (`Get-Counter`).
//!
//! The script moves on packets and statuses, not on seconds (`e2e_tests`, Frames, not seconds): a
//! hold ends a number of packets after the new holder's buffer runs, and a moment is the last
//! packet's own time. So a gap's first part begins at the last frame before the focus moved.
//!
//! **GPU memory.** The run reads the process's dedicated GPU memory at the end of the holds
//! [`GPU_HOLDS`] names and bounds its growth from hold 10 to hold 20 by [`GPU_BOUND`], our own.
//! Both ends matter \[measured on an RTX 5090: three runs read at every hold's end and every 2 ms
//! inside it, and one of 60 switches\]:
//! - **At the end of a hold.** A park frees the conversion's and the encoder's memory, about
//!   47 MB, and the resume takes it again about a second later. A reading started with the
//!   switch fell into that gap or beside it by chance: hold 2 read 149 MB where its end had 212.
//! - **From hold 10.** The first holds fill what the driver keeps for reuse, 5 to 27 MB from
//!   hold 2 to hold 10. After that the level stands, apart from single steps of 1 to 4 MB: 0 to
//!   6 MB from hold 10 to hold 20, and over 60 switches at most 4.3 MB in any ten, with 22
//!   switches in a row unchanged. An encoder opened and closed 60 times on one device levels off
//!   the same way, so nothing is lost per switch.
//!
//! With the bound, the check passes three times out of three (0, 2 and 6 MB) and fails on the
//! leaks it is for: a capture session started and stopped at every switch grew by 42 MB from
//! hold 10 to hold 20, the conversion's output pool kept at every park by 56 MB \[measured\].
//! Textures of 1 MB that nothing ever draws to did not show in the counter.
//!
//! The capture's surfaces come on top. Windows lays one of a pool's when it first needs it, so a
//! busy PC, where more frames are out at once, takes up to five more a game, once: 3.93 MB each
//! here \[measured on an RTX 5090\]. The bound grows by those the switches after hold 10 may have
//! laid ([`probe::most_out`]).
//!
//! It needs a display, a GPU and NVENC, so the default test run skips it; run it when no game
//! runs, once per storage mode: `BSP_E2E_RING=memory cargo test -p bsp-engine e2e_multi --
//! --ignored --nocapture --test-threads=1`, then with `BSP_E2E_RING=ssd`. It counts the
//! process-wide probe and seam numbers from its own start, so it may run after the other engine
//! e2e tests. It reads 4:2:0 AV1 files only.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use bsp_media::Av1Config;
use bsp_media::codec::VideoConfig;
use bsp_model::clip::{ClipKind, Sidecar, VideoCodec};
use bsp_model::control::{Pipeline, PipelineCommand, PipelineEvent, PipelineStatus};
use bsp_model::game::{GameId, GameProfile, GameSource};
use bsp_model::settings::{GameField, RateControl, Settings};
use bsp_model::stats::{PipelineStats, RecorderState};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::Bitrate;
use bsp_ring::{FrameKind, PacketKind};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::{AppPaths, library};
use bsp_testkit::gpu::dedicated_counter;

use crate::Engine;
use crate::clips::platform::probes::process_memory;
use crate::clips::timeline::SessionSpecs;
use crate::clock::SharedClock;
use crate::control::{Scope, ScriptedFocus, probe};
use crate::e2e_tests::{
    ChildProcess, ReadBack, RunRoot, SSD_BLOCK, WINDOW_CHILD, await_status, codec,
    duplicates_and_gaps, frames, full_chroma, read_back, settings,
};
use crate::frame::encode::seam;
use crate::ring::SharedRing;

const WINDOW_TEST: &str = "e2e_tests::e2e_pattern_window_process";
/// The game whose HUD profile both test games read (`Scope::with_game`); their detectors are
/// off (`disabled_games`), the pattern shows no HUD.
const HUD_GAME: &str = "the-finals";
const GAME_A: &str = "bsp-e2e-multi-a";
const GAME_B: &str = "bsp-e2e-multi-b";
/// The file name of the binary's copy that runs window B (module doc).
const B_EXE: &str = "bsp-e2e-multi-b.exe";
const SWITCHES: usize = 20;
/// The holds at whose end the run reads its dedicated GPU memory: the second, for the warm-up it
/// prints, the middle, where the bound begins, and the last (module doc, GPU memory).
const GPU_HOLDS: [usize; 3] = [2, SWITCHES / 2, SWITCHES];
/// Our own bound on the growth from the middle to the last hold (module doc, GPU memory).
const GPU_BOUND: u64 = 8_000_000;
/// What one of the capture's surfaces takes: 1280x720 in rows of 64 lines, 4 bytes a pixel.
const SURFACE: u64 = 1280 * 768 * 4;
/// The seconds of packets of a hold's stretch before the counters outside the gap begin, above
/// the second a stage takes to publish its counters, and those until the hold ends.
const SETTLED: u32 = 2;
const COUNTED: u32 = 1;
/// The manual clip at each hold's end: longer than the hold's stretch, which cuts it.
const HOLD_CLIP: TimeSpan = TimeSpan::from_secs(4);
const AAC_FRAME: TimeSpan = TimeSpan::from_hns(213_333);
fn game(id: &str, exe: &Path) -> GameProfile {
    GameProfile {
        id: GameId::new(id),
        name: format!("Pattern window {id}"),
        executables: vec![exe.file_name().unwrap().to_string_lossy().into_owned()],
        sources: vec![GameSource::ScreenRules],
    }
}

/// The e2e settings with a replay buffer that still holds A's first stretch after the switches,
/// no detector, and game B's own 5 Mbit/s (module doc).
fn two_game_settings(a: &GameId, b: &GameId) -> Settings {
    let mut settings = settings();
    settings.recording.replay_buffer = TimeSpan::from_secs(120);
    settings.auto_clips.disabled_games = vec![a.clone(), b.clone()];
    with_rate(settings, b, Bitrate::from_mbps(5))
}

/// `settings` with `game`'s own bitrate, as the settings page stores it.
fn with_rate(mut settings: Settings, game: &GameId, rate: Bitrate) -> Settings {
    let mut own = settings.clone();
    own.recording.rate_control = RateControl::Bitrate(rate);
    settings.per_game.set(game, GameField::RateControl, &own);
    settings
}

/// This process's dedicated GPU memory on every adapter (`bsp_testkit::gpu::dedicated_counter`,
/// the `Get-Counter` reading that showed the capture leak); `None`, with the cause printed, when
/// the counter gave no number. It starts a `pwsh`, so a hold calls it after its counters are read.
fn dedicated_gpu() -> Option<u64> {
    let read = dedicated_counter(std::process::id());
    read.inspect_err(|error| println!("dedicated GPU memory: {error}")).ok()
}

/// The engine of the run and what it told.
struct Multi {
    engine: Engine,
    events: Receiver<PipelineEvent>,
    seen: Vec<PipelineEvent>,
    focus: ScriptedFocus,
    games: [GameId; 2],
}

impl Multi {
    fn stats(&self) -> PipelineStats {
        self.engine.status().stats
    }

    /// Waits until the engine runs both games and buffers the holder, A; the run's first
    /// assertion (module doc). The game seen first holds the capture until the focus on A
    /// counts, so B may hold it for a moment. Woken by each status the engine publishes.
    fn two_runs(&mut self) {
        let games = self.games.clone();
        let both = |status: &PipelineStatus| {
            if let Some(game) = status.state.game() {
                assert!(games.contains(game), "a game the test did not start: {status:?}");
            }
            let running = status.running.iter().map(|run| &run.game);
            running.eq(games.iter()) && matches!(status.state, RecorderState::Buffering { .. })
        };
        await_status(&self.engine, &self.events, &mut self.seen, both);
        assert_eq!(self.engine.running(), self.games, "two runs, A holds");
    }

    /// Waits until `game` holds the capture and buffers.
    fn holds(&mut self, game: usize) {
        let game = self.games[game].clone();
        await_status(&self.engine, &self.events, &mut self.seen, |status| {
            status.running.first().is_some_and(|run| run.game == game && run.buffering)
        });
    }

    fn saves(&self) -> Vec<(PathBuf, ClipKind)> {
        let saved = |event: &PipelineEvent| match event {
            PipelineEvent::ClipSaved { video_path, kind, .. } => Some((video_path.clone(), *kind)),
            _ => None,
        };
        self.seen.iter().filter_map(saved).collect()
    }
}

/// One hold of the script: whom the focus went to, the last packet before that and the hold's
/// last, and the counters between the end of the gap and the hold's end (module doc).
struct Hold {
    game: usize,
    set: Timestamp,
    at: Timestamp,
    settled: PipelineStats,
    end: PipelineStats,
    private: u64,
}

/// `game`'s buffer as the probe holds it.
fn buffer_of(game: &GameId) -> (Arc<SharedRing>, Arc<SessionSpecs>) {
    let (_, begun) = probe::told();
    let first = begun.iter().find(|b| b.game == *game).expect("its buffer began");
    let both = first.ring.upgrade().zip(first.specs.upgrade());
    both.expect("its buffer lives")
}

/// The two buffers, A's and B's.
struct Buffers([(Arc<SharedRing>, Arc<SessionSpecs>); 2]);

impl Buffers {
    fn told(games: &[GameId; 2]) -> Self {
        Self([buffer_of(&games[0]), buffer_of(&games[1])])
    }
}

/// The first video packet of the stretch of a buffer that serves `anchor` (`bsp_ring`,
/// Stretches) in the window `from..=to`.
struct Head {
    at: Timestamp,
    key: bool,
    /// Whether it carries the ring's kept AV1 sequence header byte for byte; `None` for HEVC and
    /// H.264, which the run never uses (it asserts AV1).
    header: Option<bool>,
    /// The kept header's level and tier.
    level: Option<(u8, u8)>,
}

fn head(buffer: &(Arc<SharedRing>, Arc<SessionSpecs>), window: (Timestamp, Timestamp)) -> Head {
    let (from, to) = window;
    let clip = buffer.0.clip(&buffer.1, from, to, from);
    let (tracks, snapshot) = clip.unwrap_or_else(|gap| panic!("a stretch after {from:?}: {gap:?}"));
    let first = snapshot.iter().find(|p| matches!(p.kind, PacketKind::Video(_))).unwrap();
    let mut reader = snapshot.reader();
    let data = reader.data(&first).unwrap();
    let kept = match &tracks.video.as_video().unwrap().config {
        VideoConfig::Av1(kept) => Some(kept.clone()),
        VideoConfig::Nal(_) => None,
    };
    let header =
        kept.as_ref().map(|kept| Av1Config::from_sequence_header(data).ok() == Some(kept.clone()));
    let level = kept.map(|kept| (kept.info().level, kept.info().tier));
    Head { at: first.pts, key: first.kind == PacketKind::Video(FrameKind::Key), header, level }
}

/// A file of one stretch: from a keyframe, every frame with its counter, its one audio track
/// within one AAC frame of the video; its frames, duplicated counters and skipped counters, which
/// the run prints (`e2e_tests`, Frames, not seconds).
fn check(name: &str, back: &ReadBack) -> [usize; 3] {
    let (duplicates, gaps) = duplicates_and_gaps(&back.counters);
    let frames = back.counters.len();
    println!(
        "{name}: {frames} frames, counters {:?}..{:?}, {duplicates} duplicated, {gaps} skipped, \
         video {}, audio offset {:?}",
        back.counters.first(),
        back.counters.last(),
        back.video,
        back.audio_offset
    );
    assert!(back.keyframe_first, "{name} starts at a keyframe");
    assert_eq!(back.unreadable, 0, "{name}: every frame carries its counter");
    assert_eq!(back.audio_tracks, 1, "{name}: one track per enabled kind");
    let offset = back.audio_offset.expect("the game audio track");
    assert!(offset <= AAC_FRAME, "{name}: audio within one AAC frame of the video: {offset}");
    [frames, duplicates, gaps]
}

/// p50 and max in milliseconds.
fn spread(mut values: Vec<TimeSpan>) -> (i64, i64) {
    values.sort_unstable();
    let max = values.last().copied().unwrap_or(TimeSpan::ZERO);
    (ms(values.get(values.len() / 2).copied().unwrap_or(TimeSpan::ZERO)), ms(max))
}

fn ms(span: TimeSpan) -> i64 {
    span.as_hns() / 10_000
}

fn mb(bytes: u64) -> u64 {
    bytes / 1_000_000
}

/// The two windows from two binaries and the engine scoped to them, A in front.
fn start(paths: &AppPaths) -> (Multi, [ChildProcess; 2]) {
    let exe_a = std::env::current_exe().unwrap();
    std::fs::create_dir_all(paths.local_dir()).unwrap();
    let exe_b = paths.local_dir().join(B_EXE);
    std::fs::copy(&exe_a, &exe_b).unwrap();
    let window = |exe: &Path| ChildProcess::start_at(exe, WINDOW_TEST, WINDOW_CHILD, "1");
    let windows = [window(&exe_a), window(&exe_b)];
    let (game_a, game_b) = (game(GAME_A, &exe_a), game(GAME_B, &exe_b));
    let games = [game_a.id.clone(), game_b.id.clone()];
    let focus = ScriptedFocus::default();
    focus.set(Some(&games[0]));
    let scope = Scope::only(windows.iter().map(ChildProcess::id).collect())
        .with_game(game_a, HUD_GAME)
        .with_game(game_b, HUD_GAME)
        .with_focus(focus.clone())
        .with_ssd_block(SSD_BLOCK);
    let (sender, events) = mpsc::channel();
    let sink = Box::new(move |event| {
        // The receiver outlives the engine; a send after it is gone has nobody to tell.
        let _gone = sender.send(event);
    });
    probe::listen();
    let clock = Arc::new(SharedClock::default());
    let mut engine = Engine::start_scoped(paths.clone(), clock, sink, scope).unwrap();
    engine.apply_settings(&two_game_settings(&games[0], &games[1]));
    (Multi { engine, events, seen: Vec::new(), focus, games }, windows)
}

/// What A's first hold leaves for the checks after the switches.
struct FirstHold {
    from: Timestamp,
    end: Timestamp,
    private: u64,
    gpu: Option<u64>,
}

/// A's first hold, one buffer: its bitrate goes from 20 to 5 Mbit/s two seconds in (module doc).
fn first_hold(multi: &mut Multi) -> FirstHold {
    let from = seam::await_packets(1);
    seam::await_packets(frames(2));
    let settings = two_game_settings(&multi.games[0], &multi.games[1]);
    let changed = with_rate(settings, &multi.games[0], Bitrate::from_mbps(5));
    multi.engine.apply_settings(&changed);
    let end = seam::await_packets(frames(2));
    let private = process_memory().0;
    FirstHold { from, end, private, gpu: dedicated_gpu() }
}

/// The 20 scripted switches, each hold ending with a manual clip (module doc); the dedicated GPU
/// memory read at the end of the holds [`GPU_HOLDS`] names, and the frames out by the middle one.
fn switch(multi: &mut Multi) -> (Vec<Hold>, [Option<u64>; 3], usize) {
    let mut holds = Vec::with_capacity(SWITCHES);
    let (mut gpu, mut out) = ([None; 3], 0);
    for index in 0..SWITCHES {
        let game = (index + 1) % 2;
        let set = seam::last_pts();
        multi.focus.set(Some(&multi.games[game]));
        multi.holds(game);
        seam::await_packets(frames(SETTLED));
        let settled = multi.stats();
        let at = seam::await_packets(frames(COUNTED));
        let end = multi.stats();
        multi.engine.command(PipelineCommand::SaveClip { length: Some(HOLD_CLIP), at });
        let private = process_memory().0;
        if let Some(slot) = GPU_HOLDS.iter().position(|&hold| hold == index + 1) {
            // Before the reading, so a surface laid during it counts as laid after it.
            out = if slot < 2 { probe::most_out() } else { out };
            gpu[slot] = dedicated_gpu();
        }
        holds.push(Hold { game, set, at, settled, end, private });
    }
    (holds, gpu, out)
}

/// The switch gap of each hold (focus to decision, decision to the first keyframe of the new
/// holder's stretch) and the head of that stretch checked (module doc).
fn gaps(holds: &[Hold], buffers: &Buffers) -> (Vec<TimeSpan>, Vec<TimeSpan>, Vec<TimeSpan>) {
    let (switches, _) = probe::told();
    let (mut to_decision, mut to_key, mut blocked) = (Vec::new(), Vec::new(), Vec::new());
    for (index, hold) in holds.iter().enumerate() {
        let decision = switches.iter().find(|s| s.decided >= hold.set).expect("a decision");
        let buffer = &buffers.0[hold.game];
        let head = head(buffer, (decision.decided, hold.at));
        assert!(head.key, "switch {index}: the resumed stretch starts at a keyframe");
        assert_eq!(head.header, Some(true), "switch {index}: the kept sequence header");
        to_decision.push(decision.decided.since(hold.set));
        to_key.push(head.at.since(decision.decided));
        blocked.push(decision.blocked);
    }
    (to_decision, to_key, blocked)
}

/// Frames dropped and duplicated between the end of each gap and the hold's end, printed, and the
/// encoder queue, at most 2 deep (module doc).
fn outside_gaps(holds: &[Hold]) {
    let (mut dropped, mut duplicated, mut queue) = (0, 0, 0);
    for hold in holds {
        dropped += hold.end.frames_dropped - hold.settled.frames_dropped;
        duplicated += hold.end.frames_duplicated - hold.settled.frames_duplicated;
        queue = queue.max(hold.end.encoder_queue_max);
    }
    println!(
        "outside the gaps: {dropped} dropped, {duplicated} duplicated, encoder queue max {queue}"
    );
    assert!(queue <= 2, "the encoder queue at most 2 deep: {queue}");
}

/// After the switches: A's first stretch still cuts from the ring and as a clip, A's video spec
/// is its first open's, the video threads opened again, and a recording runs 3 s.
fn after_switches(multi: &mut Multi, first: &FirstHold, buffers: &Buffers, opens: u32) {
    let a = &buffers.0[0];
    let head = head(a, (first.from, first.end - TimeSpan::from_secs(1)));
    assert!(head.key && head.header == Some(true), "A's first stretch, its header kept");
    let b = kept_level(&buffers.0[1]);
    println!(
        "kept AV1 level and tier: A {:?} (opened at 20 Mbit/s), B {b:?} (5 Mbit/s)",
        head.level
    );
    // A fresh open at A's new 5 Mbit/s picks B's level and tier: A's resumes kept another.
    assert_ne!(head.level, b, "A's bitrate change crossed a level or tier boundary");
    assert!(seam::encoder_opens() > opens, "the resumes opened the encoder again");
    let at = first.end - TimeSpan::from_millis(500);
    let length = Some(TimeSpan::from_secs(2));
    multi.engine.command(PipelineCommand::SaveClip { length, at });
    multi.engine.command(PipelineCommand::ToggleRecording { at: seam::last_pts() });
    let at = seam::await_recorded(frames(3));
    multi.engine.command(PipelineCommand::ToggleRecording { at });
}

/// The AV1 level and tier of a buffer's kept sequence header.
fn kept_level(buffer: &(Arc<SharedRing>, Arc<SessionSpecs>)) -> Option<(u8, u8)> {
    let tracks = buffer.1.tracks()?;
    match tracks.video.as_video()?.config {
        VideoConfig::Av1(ref kept) => Some((kept.info().level, kept.info().tier)),
        VideoConfig::Nal(_) => None,
    }
}

/// After the switches: B's replay buffer goes down to 5 s while it is parked, so it has been
/// parked for its length and is released: its ring is gone, and in SSD mode its file with it,
/// leaving A's alone in the replay buffer folder. `settings` are the ones in force.
fn release_b(multi: &mut Multi, paths: &AppPaths, settings: Settings, begun: &[probe::Begun]) {
    let b = begun.iter().find(|b| b.game == multi.games[1]).expect("B's buffer began");
    assert!(b.ring.upgrade().is_some(), "B's buffer lives before");
    let mut short = settings.clone();
    short.recording.replay_buffer = TimeSpan::from_secs(5);
    let mut settings = settings;
    settings.per_game.set(&multi.games[1], GameField::ReplayBuffer, &short);
    multi.engine.apply_settings(&settings);
    // The release stops B's pipeline, which the next status shows as B no longer buffering.
    let game_b = multi.games[1].clone();
    let released = |status: &PipelineStatus| {
        status.running.iter().any(|run| run.game == game_b && !run.buffering)
    };
    await_status(&multi.engine, &multi.events, &mut multi.seen, released);
    assert!(b.ring.upgrade().is_none(), "B's parked buffer is gone with its pipeline");
    // A's file, where the rings are on the SSD.
    crate::ring::spill::seam::await_open(1);
    let files = std::fs::read_dir(paths.replay_buffer_dir()).map_or(0, Iterator::count);
    println!("released B's parked buffer; ring files left: {files}");
    if std::env::var("BSP_E2E_RING").as_deref() == Ok("ssd") {
        assert_eq!(files, 1, "B's ring file is gone, A's stays");
    }
}

/// Waits for `expected` saves: the status counts them after their events (`await_status`).
fn saved(multi: &mut Multi, expected: usize) -> Vec<(PathBuf, ClipKind)> {
    let expected = u64::try_from(expected).unwrap();
    let all = |status: &PipelineStatus| status.stats.clips_saved >= expected;
    await_status(&multi.engine, &multi.events, &mut multi.seen, all);
    multi.saves()
}

fn sidecars(paths: &AppPaths) -> Vec<(PathBuf, Sidecar)> {
    let scan = library::scan(&Catalogue::of(paths));
    scan.entries.into_iter().map(|e| (e.video_path, e.sidecar)).collect()
}

/// Every file decodes as one stretch (module doc); both games have a clip of every hold, and A's
/// clip with the lowest counters, the one of its first stretch cut after the switches, ends
/// before any other clip of A begins.
fn check_files(saves: &[(PathBuf, ClipKind)], paths: &AppPaths, games: &[GameId; 2]) {
    let sidecars = sidecars(paths);
    let game_of = |path: &Path| sidecars.iter().find(|(p, _)| p == path).map(|(_, s)| &s.game);
    let mut manual: [Vec<(u32, u32)>; 2] = [Vec::new(), Vec::new()];
    let mut counted = [0; 3];
    for (index, (path, kind)) in saves.iter().enumerate() {
        let back = read_back(path);
        let game = game_of(path).expect("a sidecar");
        let [frames, duplicates, gaps] =
            check(&format!("{kind:?} {index} of {}", game.as_str()), &back);
        counted = [counted[0] + frames, counted[1] + duplicates, counted[2] + gaps];
        let span = (back.counters[0], back.counters[back.counters.len() - 1]);
        if *kind == ClipKind::Manual {
            manual[usize::from(*game == games[1])].push(span);
        }
    }
    assert_eq!(manual[0].len(), SWITCHES / 2 + 1, "A: a clip of every hold and its first stretch");
    assert_eq!(manual[1].len(), SWITCHES / 2, "B: a clip of every hold");
    manual[0].sort_unstable();
    assert!(manual[0][0].1 < manual[0][1].0, "A's first stretch clip: {:?}", manual[0]);
    let recordings = saves.iter().filter(|(_, kind)| *kind == ClipKind::Recording).count();
    assert_eq!(recordings, 1, "the recording after the switches");
    let [frames, duplicates, gaps] = counted;
    println!("all files: {frames} frames, {duplicates} duplicated, {gaps} skipped");
}

/// Two games, 20 switches, each buffer kept (module doc).
#[test]
#[ignore = "e2e: GPU, display"]
fn e2e_multi_two_games_switch_twenty_times_and_keep_each_replay_buffer() {
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    assert!(!full_chroma(), "the multi-game e2e reads 4:2:0 files only");
    assert_eq!(codec(), VideoCodec::Av1, "the multi-game e2e reads AV1's sequence header");
    // Declared first, so it drops last: after the engine has closed every file in it.
    let root = RunRoot::new("e2e-multi");
    let paths = root.paths();
    // The count is process-wide and other engine e2e tests of this binary start sessions too.
    let starts = probe::capture_starts();
    let (mut multi, [window_a, window_b]) = start(&paths);
    multi.two_runs();
    let first = first_hold(&mut multi);
    let opens = seam::encoder_opens();
    // B has a buffer by now only if the watcher saw it first.
    let a_spec = buffer_of(&multi.games[0]).1.tracks().expect("A's tracks").video;
    let (holds, gpu, out) = switch(&mut multi);
    // A's session began before the switches and B's at its first hold at the latest; a parked
    // run keeps its session (module doc).
    let started = probe::capture_starts() - starts;
    assert_eq!(started, 2, "one capture session per game over the switches");
    let buffers = Buffers::told(&multi.games);
    let (to_decision, to_key, blocked) = gaps(&holds, &buffers);
    assert_eq!(buffers.0[0].1.tracks().expect("A's tracks").video, a_spec, "no generation of A");
    after_switches(&mut multi, &first, &buffers, opens);
    let saves = saved(&mut multi, SWITCHES + 2);
    let (_, begun) = probe::told();
    drop(buffers);
    let in_force = with_rate(
        two_game_settings(&multi.games[0], &multi.games[1]),
        &multi.games[0],
        Bitrate::from_mbps(5),
    );
    release_b(&mut multi, &paths, in_force, &begun);
    let Multi { engine, seen, games, .. } = multi;
    Box::new(engine).shutdown();
    let (exit_a, exit_b) = (window_a.close(), window_b.close());
    assert!(exit_a.success() && exit_b.success(), "the windows: {exit_a}, {exit_b}");
    let failures: Vec<_> =
        seen.iter().filter(|e| matches!(e, PipelineEvent::CommandFailed { .. })).collect();
    assert!(failures.is_empty(), "{failures:?}");
    let whole = to_decision.iter().zip(&to_key).map(|(a, b)| *a + *b).collect();
    let ((decision_p50, decision_max), (key_p50, key_max)) = (spread(to_decision), spread(to_key));
    let ((whole_p50, whole_max), (_, blocked_max)) = (spread(whole), spread(blocked));
    let (took_p50, took_max) = spread(begun.iter().map(|b| b.took).collect());
    let private: Vec<u64> = holds.iter().map(|h| mb(h.private)).collect();
    println!(
        "PL-07 multi ({} ring): switch gap p50 {whole_p50} ms max {whole_max} ms: focus to \
         decision p50 {decision_p50} ms max {decision_max} ms, decision to first keyframe p50 \
         {key_p50} ms max {key_max} ms; control thread blocked max {blocked_max} ms; begin p50 \
         {took_p50} ms max {took_max} ms; private bytes one buffer {} MB, two buffers by hold \
         {private:?} MB; dedicated GPU one buffer {:?} MB, two buffers by hold \
         {GPU_HOLDS:?} {:?} MB",
        std::env::var("BSP_E2E_RING").unwrap_or_else(|_| "default".to_owned()),
        mb(first.private),
        first.gpu.map(mb),
        gpu.map(|reading| reading.map(mb)),
    );
    outside_gaps(&holds);
    assert_eq!(saves.len(), SWITCHES + 2, "every clip and the recording: {saves:?}");
    check_files(&saves, &paths, &games);
    // Last, so every other check ran: dedicated GPU memory stays level across the switches after
    // the warm-up (module doc, GPU memory).
    let [_, Some(warm), Some(last)] = gpu else {
        panic!("no dedicated GPU memory reading: {gpu:?}")
    };
    let grew = last.saturating_sub(warm);
    // Both sessions have stopped, so this counts all they ever had out.
    let laid = u64::try_from(probe::most_out().saturating_sub(out)).unwrap() * SURFACE;
    let grown = format!("{} MB over 10 switches, {} MB of surfaces laid", mb(grew), mb(laid));
    assert!(grew <= GPU_BOUND + laid, "dedicated GPU memory grew {grown}");
}
