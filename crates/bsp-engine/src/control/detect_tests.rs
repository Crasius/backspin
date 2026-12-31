//! The detector's events on the control thread (rule `testing`, engine level): detector events
//! save an auto clip by the trigger policy's rules (pre-roll, post-roll, the fight span and the
//! watch, the minimum of kills, the replay buffer's limit), with its markers, through the real
//! control and disk paths on a session without threads (a ring the test fills, a manual clock).
//! The events come as the video thread sends them, `ControlMessage::Detected` with their
//! game and stamped with their frame's time.

use std::path::PathBuf;
use std::sync::{Weak, mpsc};

use bsp_capture::{GameSighting, WatchEvent};
use bsp_i18n::Text;
use bsp_integration::Game;
use bsp_media::codec::FrameSample;
use bsp_model::clip::Sidecar;
use bsp_model::event::{ClipDefault, Confidence, EventDef, EventSource, Mark, Role, Words};
use bsp_model::game::GameIntegration;
use bsp_model::settings::RuleTable;
use bsp_model::time::{ManualClock, WallTime};
use bsp_store::library;

use super::live::Live;
use super::run::Run;
use super::*;
use crate::clips::budget::local_day;
use crate::clips::timeline::SessionSpecs;
use crate::clips::timeline::tests::video_spec;
use crate::engine::Kept;
use crate::ring::SharedRing;
use crate::test_kinds::{Speaking, declared, no_host};

/// The ring holds 150 s of 60 fps video from time 0, a keyframe every second.
const RING_FRAMES: i64 = 150 * 60;
const FRAME: TimeSpan = TimeSpan::from_hns(166_667);
/// The ids of the kinds the tests' markers name.
pub(super) const KILL: &str = "kill";
const ASSIST: &str = "assist";

/// The one kind of [`OWN_GAME`], which no shipped game declares: on, 6 s before and 2 s after.
pub(super) static OBJECTIVE: EventDef = EventDef {
    id: "objective",
    words: Words {
        one: Text::plain("Objective"),
        many: Text::plain("Objectives"),
        title: Text::plain("objective"),
        hint: None,
    },
    value: None,
    mark: Mark::Trophy,
    clip: ClipDefault::new(true, 6, 2),
    role: Role::Moment,
    counts_as: None,
    weight: 5,
};
/// A game no crate ships, with a kind of its own (`Scope::with_integration`).
pub(super) static OWN_GAME: Game = Game {
    events: &[&OBJECTIVE],
    ..Game::listed("bsp-test-game", "Test game", &["bsp-test-game.exe"], None)
};

/// The kind of a newer version of [`OWN_GAME`], in the place of the one before.
pub(super) static CAPTURE: EventDef = EventDef {
    id: "capture",
    words: Words {
        one: Text::plain("Capture"),
        many: Text::plain("Captures"),
        title: Text::plain("capture"),
        hint: None,
    },
    ..OBJECTIVE
};
pub(super) static NEWER_GAME: Game = Game {
    events: &[&CAPTURE],
    ..Game::listed("bsp-test-game", "Test game", &["bsp-test-game.exe"], None)
};

pub(super) fn at(secs: i64) -> Timestamp {
    Timestamp::default() + TimeSpan::from_secs(secs)
}

/// The pts of frame `n` at 60 fps from time 0.
fn frame_pts(n: i64) -> Timestamp {
    Timestamp::from_hns(n * 10_000_000 / 60)
}

fn filled_ring() -> Arc<SharedRing> {
    let ring = SharedRing::new(ByteSize::from_mib(64), TimeSpan::from_secs(300));
    for n in 0..RING_FRAMES {
        ring.push_video(frame_pts(n), n % 60 == 0, FrameSample::Whole(&[7; 64]));
    }
    Arc::new(ring)
}

/// A session's live state on `ring`, its video 60 fps.
pub(super) fn live_on(ring: Arc<SharedRing>) -> Live {
    let specs = SessionSpecs::default();
    specs.set_video(video_spec(60));
    Live::without_threads(ring, Arc::new(specs))
}

/// A control thread's state driven by the test: a run of `game` that holds the capture and
/// buffers on a ring the test fills ([`Harness::new`]), or the runs the test's sightings begin
/// ([`Harness::with_runs`]), each pipeline that starts a test stage (`Scope::with_test_stages`),
/// so no test opens a device or a capture; their clips written by a real disk thread into a folder
/// of the test's own. The push, poll, stats and runs tests use it too; it follows no watcher scan
/// and no settings change, so it starts no listener.
pub(super) struct Harness {
    pub(super) control: Control,
    clock: ManualClock,
    reports: Receiver<ControlMessage>,
    published: mpsc::Receiver<PipelineEvent>,
    seen: Vec<PipelineEvent>,
    /// How many reports of the disk thread the control thread took.
    disk_reports: usize,
    root: PathBuf,
    /// The ring the clock fills ([`Harness::stream`]) and its next frame.
    stream: Option<(Arc<SharedRing>, i64)>,
    /// The runs' test stages ([`Harness::with_runs`]) and the next frame of each ring they
    /// started.
    stages: Option<(TestStages, Filled)>,
    /// The game the scope puts in front ([`Harness::with_runs`]).
    focus: ScriptedFocus,
    /// The games a test lets speak.
    pub(super) games: Speaking,
}

/// The rings the test stages started, when their stages last began and the next frame of each.
type Filled = Vec<(Weak<SharedRing>, Timestamp, i64)>;

impl Harness {
    pub(super) fn new(name: &str, game: &str, settings: Settings) -> Self {
        let mut harness = Self::session(name, game, settings);
        harness.control.holder_run_mut().live = Some(live_on(filled_ring()));
        clips::follow_detector(&harness.control);
        harness
    }

    /// Begin the session before attaching its ring. Tests that stream frames with the
    /// clock start here so they never fill and discard a second ring of 9,000 frames.
    pub(super) fn session(name: &str, game: &str, settings: Settings) -> Self {
        Self::next_session(name, game, settings, Kept::default())
    }

    /// The engine after the one of [`Harness::stop`], on the same folders with the same `name` and
    /// what the program `kept`.
    pub(super) fn next_session(name: &str, game: &str, settings: Settings, kept: Kept) -> Self {
        let game = GameId::new(game);
        let sighting = sighting_of(&game, 1);
        let own = settings.clone();
        let mut harness = Self::with_runs_after(kept, name, Scope::default(), settings);
        let control = &mut harness.control;
        let told = addons::began(control, &sighting, at(0));
        let run = Run::new(sighting, &own, (told, at(0)));
        control.runs.push(run);
        control.front.hand_to(Some(game.clone()));
        clips::name_game(control, 0);
        let seen = Input::GameSeen { game, restart: false };
        control.holder_run_mut().session.apply(seen, true, at(0)).unwrap();
        harness
    }

    /// No run yet: the test's sightings begin the runs ([`Harness::see`]) on test stages
    /// (`Scope::with_test_stages`), whose rings the clock fills, and the test puts a game in
    /// front ([`Harness::focus`]). `scope` may list games of the test's own.
    pub(super) fn with_runs(name: &str, scope: Scope, settings: Settings) -> Self {
        Self::with_runs_after(Kept::default(), name, scope, settings)
    }

    fn with_runs_after(kept: Kept, name: &str, scope: Scope, settings: Settings) -> Self {
        let stages = TestStages::default();
        let focus = ScriptedFocus::default();
        let scope = scope.with_test_stages(stages.clone()).with_focus(focus.clone());
        let mut harness = Self::empty(kept, name, scope, settings);
        harness.stages = Some((stages, Vec::new()));
        harness.focus = focus;
        harness
    }

    fn empty(kept: Kept, name: &str, scope: Scope, settings: Settings) -> Self {
        // The clips land in a folder the harness removes: no flush to the disk.
        bsp_model::scratch::declare();
        let root =
            std::env::temp_dir().join(format!("bsp-engine-detect-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        let clock =
            ManualClock::new(Timestamp::default(), WallTime::from_unix_millis(1_762_500_000_000));
        let (sender, reports) = mpsc::sync_channel(CONTROL_MESSAGES);
        let left = kept.writes.listen(sender.clone()).unwrap();
        let (publish, published) = mpsc::channel();
        let sink = Box::new(move |event| {
            let _gone = publish.send(event);
        });
        let shared = Arc::new(Shared::new(Devices::default()));
        let clock_handle = SharedClock::new(Arc::new(clock.clone()));
        let host = HostSide { kept, ..no_host() };
        let mut control = Control::new(paths, clock_handle, sink, shared, sender, host);
        control.catalog = scope.listed();
        (control.scope, control.finishing) = (scope, left);
        // A stop waits for all that is being written, however long the disk thread takes.
        control.patience = TimeSpan::from_secs(24 * 60 * 60);
        // The start-up scan found an empty library.
        let local_now = control.local_now();
        control.budget.set(local_day(local_now), Vec::new(), local_now);
        super::settings::set_sent(&mut control, settings);
        Self {
            control,
            clock,
            reports,
            published,
            seen: Vec::new(),
            disk_reports: 0,
            root,
            stream: None,
            stages: None,
            focus: ScriptedFocus::default(),
            games: Speaking::default(),
        }
    }

    /// The watcher sees `game` in its process `pid` now: its run begins, or is retargeted.
    pub(super) fn see(&mut self, game: &GameId, pid: u32) {
        let now = self.clock.now();
        let seen = WatchEvent::GameSeen(sighting_of(game, pid));
        ticks::follow_watcher(&mut self.control, seen, now);
        self.encode();
    }

    /// The watcher sees `game` no more: its run ends.
    pub(super) fn gone(&mut self, game: &GameId) {
        let now = self.clock.now();
        let gone = WatchEvent::GameGone { game: game.clone(), pid: 0 };
        ticks::follow_watcher(&mut self.control, gone, now);
    }

    /// Puts `game` in front; `None` is a program that is no running game.
    pub(super) fn focus(&self, game: Option<&GameId>) {
        self.focus.set(game);
    }

    /// The run of `game`.
    pub(super) fn run(&self, game: &GameId) -> &Run {
        let at = self.control.run_of(game).expect("a run of the game");
        &self.control.runs[at]
    }

    /// The game whose run holds the capture.
    pub(super) fn holder(&self) -> Option<&GameId> {
        self.control.front.holder()
    }

    /// The test stages' starts so far (`Scope::with_test_stages`).
    pub(super) fn stages(&self) -> &TestStages {
        &self.stages.as_ref().expect("a harness with runs").0
    }

    /// Attaches a ring of the replay buffer's length that the encoder fills as
    /// the clock runs (60 fps, a keyframe every second): it keeps the last replay buffer and
    /// drops what is older, as the session's ring does.
    pub(super) fn stream(&mut self) {
        self.stream_from(0);
    }

    /// [`Harness::stream`] with the encoder's first frame at `secs`: a ring that started then,
    /// as after a recorder start in the middle of a run.
    pub(super) fn stream_from(&mut self, secs: i64) {
        let span = self.control.holder_run().settings.recording.replay_buffer;
        let ring = Arc::new(SharedRing::new(ByteSize::from_mib(64), span));
        self.control.holder_run_mut().live = Some(live_on(Arc::clone(&ring)));
        clips::follow_detector(&self.control);
        self.stream = Some((ring, secs * 60));
        self.encode();
    }

    /// The frames up to the clock's time into the streamed ring and into the ring of every
    /// pipeline the test stages run, each from its start or its last resume (none while parked).
    fn encode(&mut self) {
        let now = self.clock.now();
        if let Some((ring, next)) = self.stream.as_mut() {
            fill(ring, next, now);
        }
        let Some((stages, filled)) = self.stages.as_mut() else { return };
        // The first frame at or after `start`: 60 frames in 10^7 hns.
        let first = |start: Timestamp| (start.as_hns() * 60 + 9_999_999) / 10_000_000;
        for (_, start, ring) in stages.running() {
            let known = filled.iter().position(|(weak, ..)| weak.ptr_eq(&Arc::downgrade(&ring)));
            let at = known.unwrap_or_else(|| {
                filled.push((Arc::downgrade(&ring), start, first(start)));
                filled.len() - 1
            });
            let (_, began, next) = &mut filled[at];
            if *began != start {
                // Resumed: the hole stays empty.
                (*began, *next) = (start, first(start));
            }
            fill(&ring, next, now);
        }
    }

    /// The control thread's wakes every 250 ms until `until`. Each wake takes the reports of
    /// every job its tick gave the disk thread before the clock moves on ([`Harness::settle`]).
    pub(super) fn run_to(&mut self, until: Timestamp) {
        while self.clock.now() < until {
            self.clock.advance(TimeSpan::from_millis(250));
            self.encode();
            late::release(&mut self.control);
            ticks::tick(&mut self.control);
            self.settle();
        }
    }

    /// Waits until the disk thread ran every job queued so far and hands its reports, and every
    /// message that came, to the control thread's state; a report that queues a job of its own is
    /// waited for too. So a disk report reaches the state at the tick its job was queued at,
    /// whatever the disk's speed.
    pub(super) fn settle(&mut self) {
        loop {
            self.control.writes.await_idle();
            let came: Vec<ControlMessage> = self.reports.try_iter().collect();
            if !self.take_written() && came.is_empty() {
                break;
            }
            for message in came {
                self.take(message);
            }
        }
    }

    /// Hands `message` to the control thread's state, and everything written by then.
    fn take(&mut self, message: ControlMessage) {
        self.control.arrive(message);
        self.take_written();
    }

    /// As [`Control::take_written`], counted; whether there was something.
    fn take_written(&mut self) -> bool {
        let mut is_some = false;
        while let Some(written) = self.control.writes.take() {
            is_some = true;
            self.disk_reports += usize::from(matches!(written, Written::Disk(_)));
            self.control.written(written);
        }
        is_some
    }

    /// Puts `writes` in place of the harness's own, which are idle.
    pub(super) fn write_with(&mut self, writes: Writes) {
        self.control.finishing = writes.listen(self.control.sender.clone()).unwrap();
        self.control.writes = writes;
    }

    /// What the program keeps for its next engine.
    pub(super) fn kept(&self) -> Kept {
        Kept { writes: self.control.writes.clone(), ..Kept::default() }
    }

    /// Waits for the next message (a disk report or a fetch's result) and hands it on. It blocks
    /// on the channel.
    pub(super) fn take_next(&mut self) {
        let message = self.reports.recv().expect("the harness holds a sender");
        self.take(message);
    }

    /// The next message as the control thread's loop receives it.
    pub(super) fn receive(&self) -> Option<ControlMessage> {
        self.control.receive(&self.reports).ok()
    }

    /// How many wakes of the add-ons' door wait for the control thread; takes what waits.
    pub(super) fn wakes(&self) -> usize {
        let is_wake = |message: &ControlMessage| matches!(message, ControlMessage::Addons);
        let wakes = self.reports.try_iter().filter(is_wake).count();
        if wakes > 0 {
            addons::woken(&self.control);
        }
        wakes
    }

    /// How many reports of the disk thread the control thread took so far.
    pub(super) fn disk_reports(&self) -> usize {
        self.disk_reports
    }

    /// Waits until the control thread took `n` reports of the disk thread in all.
    pub(super) fn await_disk_reports(&mut self, n: usize) {
        while self.disk_reports < n {
            self.take_next();
        }
    }

    /// The detector of the holder's run saw `kind` at `secs`: its event arrives on the control
    /// thread's next wakes, after the three ticks that confirm it.
    pub(super) fn detect(&mut self, kind: &'static EventDef, secs: i64) {
        self.run_to(at(secs) + TimeSpan::from_millis(300));
        let game = self.holder().expect("a run holds the capture").clone();
        self.control.handle(detected(&game, kind, secs));
    }

    pub(super) fn saved(&mut self) -> Vec<PathBuf> {
        self.saved_of(ClipKind::Auto)
    }

    /// The files of `kind` announced so far.
    fn saved_of(&mut self, kind: ClipKind) -> Vec<PathBuf> {
        self.seen.extend(self.published.try_iter());
        let of_kind = |event: &PipelineEvent| match event {
            PipelineEvent::ClipSaved { video_path, kind: saved, .. } if *saved == kind => {
                Some(video_path.clone())
            }
            _ => None,
        };
        self.seen.iter().filter_map(of_kind).collect()
    }

    /// The integration lists sent so far, oldest first (`integrations`, Sending).
    pub(super) fn integration_lists(&mut self) -> Vec<Vec<GameIntegration>> {
        self.seen.extend(self.published.try_iter());
        let list = |event: &PipelineEvent| match event {
            PipelineEvent::IntegrationsChanged(list) => Some(list.clone()),
            _ => None,
        };
        self.seen.iter().filter_map(list).collect()
    }

    /// How many `StatusChanged` were published so far, from the harness's start on.
    pub(super) fn status_changes(&mut self) -> usize {
        self.seen.extend(self.published.try_iter());
        self.seen.iter().filter(|event| matches!(event, PipelineEvent::StatusChanged)).count()
    }

    /// What failed so far, as `CommandFailed` told the user.
    pub(super) fn failures(&mut self) -> Vec<(String, String)> {
        self.seen.extend(self.published.try_iter());
        let failed = |event: &PipelineEvent| match event {
            PipelineEvent::CommandFailed { what, reason } => Some((what.clone(), reason.clone())),
            _ => None,
        };
        self.seen.iter().filter_map(failed).collect()
    }

    /// The sidecars of the first `n` auto clips, oldest first, once the disk thread wrote them.
    pub(super) fn auto_clips(&mut self, n: usize) -> Vec<Sidecar> {
        self.clips(ClipKind::Auto, n)
    }

    /// The sidecars of the first `n` clips of `kind`, oldest first, once the disk thread wrote
    /// them.
    pub(super) fn clips(&mut self, kind: ClipKind, n: usize) -> Vec<Sidecar> {
        while self.saved_of(kind).len() < n {
            self.take_next();
        }
        let failed: Vec<_> =
            self.seen.iter().filter(|e| matches!(e, PipelineEvent::CommandFailed { .. })).collect();
        assert!(failed.is_empty(), "{failed:?}");
        let videos = self.saved_of(kind);
        let scan = library::scan(&Catalogue::of(&self.control.paths));
        let mut sidecars: Vec<Sidecar> = scan
            .entries
            .into_iter()
            .filter(|entry| videos.contains(&entry.video_path))
            .map(|entry| entry.sidecar)
            .collect();
        sidecars.sort_by_key(|sidecar| sidecar.created);
        sidecars
    }

    /// The sidecars of the first `n` manual clips, in the order they were saved, once the disk
    /// thread wrote them.
    pub(super) fn manual_clips(&mut self, n: usize) -> Vec<Sidecar> {
        let manual = |seen: &[PipelineEvent]| -> Vec<PathBuf> {
            let video = |event: &PipelineEvent| match event {
                PipelineEvent::ClipSaved { video_path, kind: ClipKind::Manual, .. } => {
                    Some(video_path.clone())
                }
                _ => None,
            };
            seen.iter().filter_map(video).collect()
        };
        loop {
            self.seen.extend(self.published.try_iter());
            if manual(&self.seen).len() >= n {
                break;
            }
            self.take_next();
        }
        let entries = library::scan(&Catalogue::of(&self.control.paths)).entries;
        let sidecar = |video: &PathBuf| {
            let entry = entries.iter().find(|entry| &entry.video_path == video);
            entry.expect("the clip's sidecar").sidecar.clone()
        };
        manual(&self.seen).iter().map(sidecar).collect()
    }

    /// The video files of every clip announced so far, oldest first.
    pub(super) fn saved_files(&mut self) -> Vec<PathBuf> {
        self.seen.extend(self.published.try_iter());
        let file = |event: &PipelineEvent| match event {
            PipelineEvent::ClipSaved { video_path, .. } => Some(video_path.clone()),
            _ => None,
        };
        self.seen.iter().filter_map(file).collect()
    }

    pub(super) fn end(self) {
        let Self { control, root, .. } = self;
        // The folder goes, so nothing may still write into it.
        control.writes.await_idle();
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Stops the engine the way the control thread does (`Control::shutdown`), which takes the result
    /// of every queued clip, and returns everything published, from the harness's start on.
    pub(super) fn shutdown(self) -> Vec<PipelineEvent> {
        let (seen, root) = self.stop();
        std::fs::remove_dir_all(root).unwrap();
        seen
    }

    /// [`Harness::shutdown`] with its folder left, for what is still being written.
    pub(super) fn stop(self) -> (Vec<PipelineEvent>, PathBuf) {
        let Self { control, reports, published, mut seen, root, .. } = self;
        control.shutdown(&reports);
        seen.extend(published.try_iter());
        (seen, root)
    }
}

/// The pts of every frame of 60 fps video from frame `next` up to `now` into `ring`, a keyframe
/// every second.
fn fill(ring: &SharedRing, next: &mut i64, now: Timestamp) {
    while frame_pts(*next) <= now {
        ring.push_video(frame_pts(*next), *next % 60 == 0, FrameSample::Whole(&[7; 64]));
        *next += 1;
    }
}

/// The watcher's sighting of `game` in its process `pid`, its window and monitor named by it.
pub(super) fn sighting_of(game: &GameId, pid: u32) -> GameSighting {
    let hwnd = isize::try_from(pid).unwrap_or_default();
    GameSighting { game: game.clone(), pid, hwnd, monitor: 1, elevated: false, detected: None }
}

/// The message of the detector of a run of `game` that saw `kind` at `secs`, 90 % sure.
pub(super) fn detected(game: &GameId, kind: &'static EventDef, secs: i64) -> ControlMessage {
    let event = Event::new(kind, at(secs), EventSource::Detector);
    let event = Event { confidence: Confidence::from_percent(90), ..event };
    ControlMessage::Detected(game.clone(), event)
}

/// Changes the auto clip rules of the registered game `game` in `settings`, as its page does.
pub(super) fn edit_rules(settings: &mut Settings, game: &str, change: impl FnOnce(&mut RuleTable)) {
    let game = bsp_games::by_id(&GameId::new(game)).expect("a registered game");
    settings.auto_clips.edit(&game.game_id(), game.events, change);
}

/// The tests' settings: a two-minute replay buffer, and every registered game pauses 15 s
/// between its clips.
pub(super) fn settings() -> Settings {
    let mut settings = Settings::default();
    settings.recording.replay_buffer = TimeSpan::from_secs(120);
    for game in bsp_games::games() {
        edit_rules(&mut settings, game.id, |rules| rules.cooldown = TimeSpan::from_secs(15));
    }
    settings
}

/// The markers of a clip: the id of its kind, offset from its first frame, source.
pub(super) fn markers(sidecar: &Sidecar) -> Vec<(&str, TimeSpan, EventSource)> {
    sidecar.markers.iter().map(|m| (m.kind.as_str(), m.at, m.source)).collect()
}

/// The ids of a clip's markers of a moment's kind, in order: the markers no surface reads as a
/// streak's count (one game moment is one marker).
pub(super) fn moments(sidecar: &Sidecar) -> Vec<&str> {
    let moment = |id: &str| sidecar.kinds.iter().any(|kind| kind.id == id && !kind.is_streak());
    sidecar.markers.iter().map(|m| m.kind.as_str()).filter(|id| moment(id)).collect()
}

/// The sidecar of the harness's first manual clip, of the 30 s up to `secs`: what a clip of a
/// moment holds whatever the auto clip rules say.
pub(super) fn shown(harness: &mut Harness, secs: i64) -> Sidecar {
    harness.run_to(at(secs));
    clips::save_manual(&mut harness.control, Some(TimeSpan::from_secs(30)), at(secs)).unwrap();
    harness.clips(ClipKind::Manual, 1).remove(0)
}

pub(super) fn near(actual: TimeSpan, expected: TimeSpan) -> bool {
    (actual - expected).as_hns().abs() <= FRAME.mul(2).as_hns()
}

#[test]
fn detector_events_save_an_auto_clip_by_the_trigger_policy() {
    let mut harness = Harness::new("policy", "the-finals", settings());
    assert!(
        harness.control.holder_run().live.as_ref().unwrap().detector_on(),
        "the settings switch it on"
    );
    // The kills make a multi-kill and bring its 12 s before and 4 s after; assists are markers
    // only; the fight span is 90 s.
    let (kill, assist) = (declared("the-finals", KILL), declared("the-finals", ASSIST));
    harness.detect(kill, 20);
    harness.detect(assist, 21);
    harness.detect(kill, 25);
    // The fight ended at 110 s; a lone kill after it stays a marker.
    harness.detect(kill, 118);
    harness.run_to(at(220));
    let clips = harness.auto_clips(1);
    assert_eq!(clips.len(), 1);
    let (detector, secs) = (EventSource::Detector, TimeSpan::from_secs);
    // 8 s to 29 s: both kills and the assist.
    assert!(near(clips[0].duration, secs(21)), "{}", clips[0].duration);
    let expected = [(KILL, secs(12), detector), (ASSIST, secs(13), detector)];
    assert_eq!(markers(&clips[0]), [expected[0], expected[1], (KILL, secs(17), detector)]);
    assert_eq!((clips[0].kind, clips[0].game.as_str()), (ClipKind::Auto, "the-finals"));
    let stats = harness.control.holder_run().policy.stats();
    assert_eq!((stats.requests, stats.merged, stats.no_target), (1, 1, 1));
    assert_eq!(
        harness.control.holder_run().events.within(at(0), at(220)).count(),
        4,
        "all mark recordings"
    );
    harness.end();
}

/// The ring rule at the engine level: three kills 40 s apart with a two-minute replay
/// buffer make one clip that starts at the first kill less its pre-roll. Waiting for the watch
/// after the last kill, the group would be cut at 210 s, when the ring holds nothing before
/// 90 s; with a 15 s pre-roll the window starts at 85 s, so that clip lost its first 5 s.
#[test]
fn three_kills_40_s_apart_in_a_two_minute_buffer_keep_the_first_kills_pre_roll() {
    let mut settings = settings();
    edit_rules(&mut settings, "the-finals", |rules| {
        // The kills make a multi-kill and bring its row's seconds.
        rules.target_mut("multi_kill").expect("THE FINALS declares multi-kills").pre_roll =
            TimeSpan::from_secs(15);
    });
    let mut harness = Harness::session("ring-limit", "the-finals", settings);
    harness.stream();
    for secs in [100, 140, 180] {
        harness.detect(declared("the-finals", KILL), secs);
    }
    harness.run_to(at(230));
    let clips = harness.auto_clips(1);
    assert_eq!(clips.len(), 1);
    let (detector, secs) = (EventSource::Detector, TimeSpan::from_secs);
    // 85 s to 184 s, the kills 15, 55 and 95 s in.
    assert!(near(clips[0].duration, secs(99)), "{}", clips[0].duration);
    let expected = [secs(15), secs(55), secs(95)].map(|offset| (KILL, offset, detector));
    assert_eq!(markers(&clips[0]), expected);
    harness.end();
}

#[test]
fn detector_events_route_only_while_the_runs_game_runs_its_detector() {
    let mut off = settings();
    off.auto_clips.disabled_games = vec![GameId::new("the-finals")];
    for (name, game, settings) in [("cs2", "cs2", settings()), ("off", "the-finals", off)] {
        let mut harness = Harness::new(name, game, settings);
        let live = harness.control.holder_run().live.as_ref().unwrap();
        assert!(!live.detector_on(), "{name}: no pass runs");
        harness.detect(declared("the-finals", KILL), 100);
        harness.run_to(at(120));
        let recent = harness.control.holder_run().events.within(at(0), at(150)).count();
        let stats = harness.control.holder_run().policy.stats();
        assert_eq!((recent, stats.requests, stats.game_skipped), (0, 0, 0), "{name}");
        assert!(harness.saved().is_empty(), "{name}");
        harness.end();
    }
}
