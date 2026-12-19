//! The frames bsp-decode's pattern backend gives for bsp-media's fixture
//! (`bsp_media::test_support`) and a rig that drives a [`Player`] in a kittest harness on a fake
//! clock, without sound and with a surface that records what it is given. The player decodes on the
//! pattern backend, the ignored `gpu` tests on the real adapter ([`Rig::open_on_hardware`]).

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use bsp_decode::Gpu;
use bsp_media::test_support::{FRAMES, frames};
use bsp_model::time::{Clock, ManualClock, QpcClock, TimeSpan, Timestamp, WallTime};
use egui::{Painter, Rect};
use egui_kittest::Harness;
use ui_player::test_support::{Hardware, hardware, pattern_samples};
use ui_player::{ClipSource, Env, Picture, Player, PlayerState, Rate, Samples, Sound, Surface};
use ui_theme::test_support::wait::{Wake, Wakes, Watchdog};

/// The hang guard of one settle: far above what a decode or a take of the sound takes here.
const SETTLE_GUARD: Duration = Duration::from_secs(60);
/// The fixture's picture: 320x180, 8-bit 4:2:0 (`bsp_media::test_support`).
const FIXTURE: (usize, usize) = (320, 180);

/// A hash of the samples of the pattern backend's frame for each fixture sample: what the
/// player shows of sample `index` (`ui_player::test_support::pattern_samples`).
pub fn reference_hashes() -> &'static [u64] {
    static HASHES: OnceLock<Vec<u64>> = OnceLock::new();
    HASHES.get_or_init(|| {
        let (width, height) = FIXTURE;
        (0..FRAMES).map(|index| pattern_samples(width, height, 8, false, index).hash()).collect()
    })
}

/// The frame on screen at `position`: the last one presented at or before it.
pub fn due_at(position: TimeSpan) -> usize {
    (0..FRAMES).rev().find(|&n| frames(i64::try_from(n).unwrap()) <= position).unwrap_or(0)
}

/// What the recording surface was given.
#[derive(Default)]
pub struct Painted {
    /// The sample index and samples hash of every uploaded picture, in order.
    pub uploads: Vec<(usize, u64)>,
    /// The samples of every uploaded picture, in order (not while measuring).
    pub samples: Vec<Samples>,
    /// Whether the last upload lay in video memory (NVDEC's).
    pub in_video_memory: bool,
    /// The rect of the last frame drawn.
    pub rect: Option<Rect>,
    /// The rect the player was given last.
    pub given: Option<Rect>,
    pub releases: usize,
    /// Releases asked for again after a discarded pass.
    pub repeats: usize,
}

/// A [`Surface`] that records instead of drawing (no GL).
pub struct RecordingSurface {
    painted: Arc<Mutex<Painted>>,
    /// Hashes each upload's samples; off for the measurements, where a 1440p hash per frame
    /// would slow the UI thread down.
    hash: bool,
}

impl Surface for RecordingSurface {
    fn show(&mut self, _painter: &Painter, rect: Rect, upload: Option<Picture>) {
        let mut painted = self.painted.lock().unwrap();
        if let Some(picture) = upload {
            let hash = if self.hash {
                let samples = picture.samples();
                let hash = samples.hash();
                painted.samples.push(samples);
                hash
            } else {
                0
            };
            painted.uploads.push((picture.index(), hash));
            painted.in_video_memory = picture.in_video_memory();
        }
        painted.rect = Some(rect);
    }

    fn release(&mut self, _painter: &Painter) {
        self.painted.lock().unwrap().releases += 1;
    }

    fn release_again(&mut self, _painter: &Painter) {
        self.painted.lock().unwrap().repeats += 1;
    }

    fn has_picture(&self) -> bool {
        !self.painted.lock().unwrap().uploads.is_empty()
    }
}

/// A player in a harness of `size`, on a fake clock, without sound.
pub struct Rig {
    pub harness: Harness<'static, Player>,
    pub clock: Arc<ManualClock>,
    pub painted: Arc<Mutex<Painted>>,
    /// The player's wakes (its decode thread, the null output) and the context's repaint
    /// requests: what asks for the next frame.
    wakes: Wakes,
    sound: Sound,
    /// The real adapter in place of the pattern backend ([`Rig::open_on_hardware`]).
    _hardware: Option<Hardware>,
}

impl Rig {
    pub fn new(size: egui::Vec2) -> Self {
        Self::build(size, true, None, Sound::Off, None)
    }

    /// [`Rig::new`] with the player decoding on `gpu` (a refusing one, `bsp_decode::test_support`).
    pub fn with_gpu(size: egui::Vec2, gpu: Gpu) -> Self {
        Self::build(size, true, Some(gpu), Sound::Off, None)
    }

    /// [`Rig::new`] with the sound `sound`: `Sound::Null` decodes it and lets it lead the clock.
    pub fn with_sound(size: egui::Vec2, sound: Sound) -> Self {
        Self::build(size, true, None, sound, None)
    }

    fn build(
        size: egui::Vec2,
        hash: bool,
        gpu: Option<Gpu>,
        sound: Sound,
        hardware: Option<Hardware>,
    ) -> Self {
        let clock =
            Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
        let wakes = Wakes::new();
        let env = Env {
            clock: Arc::clone(&clock) as Arc<dyn bsp_model::time::Clock>,
            sound,
            wake: wakes.wake(),
        };
        let repaint = wakes.wake();
        let painted = Arc::new(Mutex::new(Painted::default()));
        let surface = RecordingSurface { painted: Arc::clone(&painted), hash };
        let surface = Box::new(surface);
        let player = match gpu {
            Some(gpu) => Player::with_gpu(env, surface, gpu),
            None => Player::with_surface(env, surface),
        };
        let given = Arc::clone(&painted);
        let harness = Harness::builder()
            .with_size(size)
            .with_context_setup(move |ctx| {
                ui_theme::test_support::install(ctx);
                ui_theme::test_support::wait::tap(ctx, Arc::clone(&repaint), None);
            })
            .build_ui_state(
                move |ui, player: &mut Player| {
                    let rect = ui.max_rect();
                    given.lock().unwrap().given = Some(rect);
                    player.show(ui, rect);
                },
                player,
            );
        Self { harness, clock, painted, wakes, sound, _hardware: hardware }
    }

    /// A rig with `path` open on the pattern backend and its first frame on screen.
    pub fn open(path: &Path) -> Self {
        Self::open_with(path, true, None)
    }

    /// [`Rig::open`] on the real adapter's decoder (the ignored `gpu` tests): the rig holds
    /// `bsp_decode::test_support::hardware` for as long as it lives.
    pub fn open_on_hardware(path: &Path) -> Self {
        Self::open_with(path, true, Some(hardware()))
    }

    /// [`Rig::open_on_hardware`] for the measurements: the surface records no hashes.
    pub fn open_for_measuring(path: &Path) -> Self {
        Self::open_with(path, false, Some(hardware()))
    }

    fn open_with(path: &Path, hash: bool, hardware: Option<Hardware>) -> Self {
        let mut rig = Self::build(egui::vec2(640.0, 360.0), hash, None, Sound::Off, hardware);
        rig.player().open(path);
        rig.settle("the first frame", |player| player.shown().is_some());
        rig
    }

    /// A rig with `clip` open on the pattern backend and its first frame on screen.
    pub fn open_source(clip: ClipSource) -> Self {
        let mut rig = Self::new(egui::vec2(640.0, 360.0));
        rig.player().open_source(clip);
        rig.settle("the first frame", |player| player.shown().is_some());
        rig
    }

    pub fn player(&mut self) -> &mut Player {
        self.harness.state_mut()
    }

    /// Plays and waits for the clock: a play holds it until its first picture is queued
    /// (`Player::waits_for_picture`), and the tests' clock moves only when they move it.
    pub fn play(&mut self) {
        self.player().play();
        self.started();
    }

    /// Waits until the clock of a play, a rate or a seek while playing runs.
    pub fn started(&mut self) {
        self.settle("the clock", |player| !player.waits_for_picture());
    }

    /// A wake into the rig's wait, for a stand-in that changes what a test waits for on a thread
    /// of the player's (a source's reads).
    pub fn wake(&self) -> Wake {
        self.wakes.wake()
    }

    /// Runs frames until `done` holds; between two frames it blocks until something asks for
    /// the next (the decode thread's result, the null output's take, a repaint the frame asked
    /// for). The guard only fails a hang.
    pub fn settle(&mut self, what: &str, done: impl Fn(&Player) -> bool) {
        let mut watchdog = Watchdog::new(SETTLE_GUARD);
        loop {
            self.wakes.drain();
            self.harness.step();
            if done(self.harness.state()) {
                return;
            }
            let woken = self.wakes.wait(&mut watchdog);
            let player = self.harness.state();
            assert!(
                woken,
                "waited too long for {what}; state {:?}, at {:?}, showing {:?}, the sound taken                  at {:?}, the clock at {:?}",
                player.state(),
                player.position(),
                player.shown(),
                player.sound_taken_at(),
                self.clock.now()
            );
        }
    }

    /// Waits until `until` on the real clock, the way a display waits for its next refresh. It
    /// spins: a timed wait ends on the system timer's tick, far coarser than a 165 Hz refresh.
    pub fn idle_until(&self, until: Timestamp) {
        while until.since(QpcClock.now()) > TimeSpan::ZERO {
            self.wakes.drain();
            std::thread::yield_now();
        }
    }

    /// Runs frames until frame `index` is on screen.
    pub fn settle_on(&mut self, index: usize) {
        self.settle(&format!("frame {index}"), |player| {
            player.shown().is_some_and(|shown| shown.index == index)
        });
    }

    /// The last uploaded picture: its sample index and samples hash.
    pub fn last_upload(&self) -> (usize, u64) {
        *self.painted.lock().unwrap().uploads.last().unwrap()
    }

    /// Asserts that frame `index` is on screen with exactly the pattern backend's samples of it.
    pub fn assert_shows(&self, index: usize) {
        assert_eq!(self.last_upload(), (index, reference_hashes()[index]), "frame {index}");
    }

    /// Plays at `rate` on the real clock, the UI drawing once per refresh of a display at `hz` (or
    /// later, when a frame takes longer), until the clip ends or `limit` of real time passed.
    pub fn play_on_a_display(&mut self, rate: Rate, hz: u16, limit: TimeSpan) -> Run {
        ui_player::set_display_hz(&self.harness.ctx, f32::from(hz));
        let before = self.painted.lock().unwrap().uploads.len();
        let refresh = TimeSpan::from_hns(10_000_000 / i64::from(hz));
        let start = self.player().position();
        self.player().set_rate(rate);
        let started = QpcClock.now();
        let (mut last, mut next, mut drawn) = (started, started, 0);
        let (mut max_lag, mut still, mut changed) = (TimeSpan::ZERO, TimeSpan::ZERO, started);
        let mut on_screen = self.player().shown().map(|shown| shown.index);
        while self.player().state() == PlayerState::Playing && last.since(started) < limit {
            next = next + refresh;
            self.idle_until(next);
            let now = QpcClock.now();
            self.clock.advance(now.since(last));
            last = now;
            self.harness.step();
            drawn += 1;
            let (position, shown) = (self.player().position(), self.player().shown());
            if let Some(shown) = shown {
                max_lag = max_lag.max(position - shown.at);
            }
            if shown.map(|shown| shown.index) != on_screen {
                on_screen = shown.map(|shown| shown.index);
                changed = now;
            }
            still = still.max(now.since(changed));
        }
        let took = QpcClock.now().since(started);
        let end = self.player().position();
        let frame = self.player().clip().unwrap().frame_rate.frame_duration();
        // The frames presented after the start frame up to the end position; at the clip's end
        // the position stands one frame after the last one's start.
        let span = u64::try_from((end - start).as_hns()).unwrap_or(0);
        let frames = span / u64::try_from(frame.as_hns()).unwrap();
        let ended = u64::from(self.player().state() == PlayerState::Ended);
        let due = usize::try_from(frames.saturating_sub(ended)).unwrap();
        let painted = self.painted.lock().unwrap();
        let mut shown: Vec<usize> =
            painted.uploads[before..].iter().map(|upload| upload.0).collect();
        assert!(shown.is_sorted(), "forward only: {shown:?}");
        shown.dedup();
        Run { shown: shown.len(), due, drawn, took, max_lag, still }
    }

    /// Plays the fixture forward at `rate` on the test's clock until it ends, fails or `limit` of
    /// clock time passed. Each UI frame moves the clock half a frame of the clip and waits until
    /// the player caught up with that moment: the null output took the mix of it (with
    /// `Sound::Null`) and the frame due at the position is on screen, so what the run shows is
    /// what the player does, not what the scheduler gave its threads ([`Rig::play_on_a_display`]
    /// measures that). A take that comes one UI frame late moves the position by one frame at
    /// most, so it never skips one. The lag counts while a later frame of the clip is to come.
    pub fn play_on_the_test_clock(&mut self, rate: Rate, limit: TimeSpan) -> Run {
        let before = self.painted.lock().unwrap().uploads.len();
        let start = self.player().position();
        self.player().set_rate(rate);
        self.started();
        let frame = self.player().clip().unwrap().frame_rate.frame_duration();
        let step = TimeSpan::from_hns(frame.as_hns() / (2 * rate.times().max(1)));
        let with_sound = self.sound == Sound::Null;
        let (mut took, mut drawn, mut changed) = (TimeSpan::ZERO, 0, TimeSpan::ZERO);
        let (mut max_lag, mut still) = (TimeSpan::ZERO, TimeSpan::ZERO);
        let mut on_screen = self.player().shown().map(|shown| shown.index);
        while self.player().state() == PlayerState::Playing && took < limit {
            self.clock.advance(step);
            took = took + step;
            let now = self.clock.now();
            self.settle("the player at the clock", |player| {
                let heard = !with_sound || !player.sounds() || player.sound_taken_at() == Some(now);
                let due = due_at(player.position());
                let follows = player.shown().is_some_and(|shown| shown.index == due);
                player.state() != PlayerState::Playing || (heard && follows)
            });
            drawn += 1;
            let (position, shown) = (self.player().position(), self.player().shown());
            // The last frame stands until the clip's end, which the sound may set later.
            if let Some(shown) = shown.filter(|shown| shown.index + 1 < FRAMES) {
                max_lag = max_lag.max(position - shown.at);
            }
            if shown.map(|shown| shown.index) != on_screen {
                on_screen = shown.map(|shown| shown.index);
                changed = took;
            }
            still = still.max(took - changed);
        }
        let end = self.player().position();
        let due = due_at(end) - due_at(start);
        let painted = self.painted.lock().unwrap();
        let mut shown: Vec<usize> =
            painted.uploads[before..].iter().map(|upload| upload.0).collect();
        assert!(shown.is_sorted(), "forward only: {shown:?}");
        shown.dedup();
        Run { shown: shown.len(), due, drawn, took, max_lag, still }
    }
}

/// One play: on the real clock ([`Rig::play_on_a_display`]) or on the test's
/// ([`Rig::play_on_the_test_clock`]).
#[derive(Debug)]
pub struct Run {
    /// Distinct frames uploaded after the one on screen at the start.
    pub shown: usize,
    /// Frames presented between the start and the end position.
    pub due: usize,
    /// UI frames drawn.
    pub drawn: usize,
    /// How long it played, on the clock that drove it.
    pub took: TimeSpan,
    /// The furthest the frame on screen trailed the position at a drawn UI frame.
    pub max_lag: TimeSpan,
    /// The longest the picture stood still, on the clock that drove it.
    pub still: TimeSpan,
}
