//! The HUD detector of a session (rule `detect`; crate doc, Detector): the game profile's region
//! pass on the GPU at most 10 times a second, and the detector's tick on the masks it reads back,
//! both on the video thread; the events go to the control thread like push events.
//!
//! - **When.** A session whose game has the source `GameSource::ScreenRules` and a shipped
//!   profile ([`Hud`]: the profile of the game's integration crate in the user's HUD language,
//!   `IntegrationSettings::language`, the first the game ships by default; in a test the game its
//!   scope names, `crate::control::Scope::integration`) gets a detector. It runs
//!   while the game is not in `auto_clips.disabled_games` and its match report does not run
//!   ([`runs_for`]; DT-01): a game with the source `GameSource::MatchReport`
//!   and its switch on takes its auto clips from the report after the match, and a live clip
//!   beside them would cut the same round twice. A report that fails leaves that match without
//!   auto clips; the detector does not step in. Of a game that posts its state the picture says
//!   only what the payloads lack, so its detector runs while that integration is installed. The
//!   control thread
//!   switches it with the settings through a flag, without a restart, and a switched-off detector
//!   runs no pass, no poll and no tick. Auto clips have no switch for every game; the
//!   game's own switch is the one that stops the detector.
//! - **Setup**, on the control thread ([`setup`]) when the video stages begin and when the game's
//!   package brings other rules while they run ([`renew`]), for a detector game whether
//!   it runs or not, so the settings can switch it on: the profile, the region pass
//!   (`RegionStats::new` with the profile's regions and colour classes),
//!   the masks (`RegionStats::masks`, allocated here once) and the `Detector`. A profile that does
//!   not load or a pass that does not open is logged and leaves the session without a detector;
//!   the recording never depends on it. A game change is a new session with its own detector or
//!   none. The HUD language is read here, so a change of it applies from the game's next
//!   session.
//! - **Numbers** (`bsp_detect::counts`): what the detector reads as numbers goes to the control
//!   thread like an event (`ControlMessage::Counted`), and from there to the game's code, which
//!   says what they mean. A profile that reads only numbers runs only while that code wants them
//!   ([`Switch::look`], `bsp_integration::GsiTracker::wants_counts`): no pass, no poll and no
//!   tick else, and a new look forgets the numbers of the one before, without an allocation.
//! - **Rate** ([`RateGate`]): one pass per 100 ms slot of frame time, for the first frame in a
//!   slot after the last pass's slot. Never two passes for one frame, at most 10 a second, and a
//!   gap in the frames (WGC delivers nothing while the picture stands still) skips its slots
//!   instead of catching up.
//! - **Per frame** ([`LiveDetector::on_frame`]), on the capture lease before it moves into the
//!   pacer: `submit` when the gate admits the frame, then `poll`, which never waits. A finished
//!   pass's masks go to `Detector::tick` with that pass's frame time, so an event carries the time
//!   of the frame its banner was first seen on (fusion stamps the run's first hit). Nothing here
//!   allocates after setup (the counting-allocator test).
//! - **Events** go into the control channel with `try_send` (`ControlMessage::Detected`), each
//!   with the game of the session's run ([`Wiring::game`]): the control thread may take an event
//!   only after the capture went to another game's run, and routes it by that game, never by the
//!   holder, like push events (trigger policy, recent events, a recording's markers)
//!   while that game's run exists and runs the detector. A full channel drops the event. The
//!   game's id is shared, so the hand-off allocates nothing.
//! - **Lost results**, counted in `detector_results_lost` (PL-02): an event dropped on a full
//!   channel, and a pass the GPU finished but nobody read before a fourth submission overwrote its
//!   read-back slot (`RegionStats::dropped`, three slots).
//! - **Switched on again**, the detector starts fresh (a new `Detector`: an allocation at a
//!   settings change, not per frame) and skips the results of passes from before, so a banner seen
//!   before the switch cannot fire late.
//! - **HDR**: the region pass tone-maps an FP16 capture to SDR before it reduces it, with
//!   the conversion's tone map, so an HDR game keeps its detector and the profile's colours hold.
//! - **Failures.** A GPU error on submit or poll stops the detector for the session, logged once;
//!   the conversion goes on. No health issue names it: PL-09 asks for none and `HealthIssue` has
//!   no variant for it.
//! - **Report** ([`DetectorReport`], for the integration status, `control::sources::integrations`):
//!   the video thread counts the passes the detector ticked on (one relaxed atomic add) and keeps
//!   why it stopped (set once, at the stop); the control thread reads both once a second through
//!   a [`DetectorWatch`], which also holds why a session's detector did not set up. A detector with
//!   new rules counts from its first tick on; until then the report is the one's before it.
//! - **Cost**, published once a second with the conversion's counters: the passes' mean GPU time
//!   (`detect_gpu_us`; our budget 100 us per pass, DT-04) and the slowest tick's wall time
//!   (`detect_tick_us`; our budget 200 us for every tick, DT-04).

pub(crate) mod renew;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};

use bsp_detect::Detector;
use bsp_detect::counts::CountsRule;
use bsp_detect::profile::{Profile, ProfileError};
use bsp_gpu::{CaptureTexture, GpuDevice, GpuError, RegionStats, ToneState};
use bsp_i18n::t;
use bsp_integration::Game;
use bsp_model::detect::ClassMasks;
use bsp_model::game::{GameId, GameProfile, GameSource};
use bsp_model::settings::{IntegrationSettings, Settings};
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use crate::clock::SharedClock;
use crate::control::ControlMessage;
use crate::stats::StageCounters;

/// The detector rate's slot (DT-04: at most 10 Hz).
pub(crate) const SLOT: TimeSpan = TimeSpan::from_millis(100);

/// The HUD profile a session's screen rules read (module doc, When).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hud<'a> {
    /// The game whose HUD it is: the session's own, or the one a test's scope names.
    pub(crate) game: &'static Game,
    /// The user's HUD language for it; `None` is the first the game ships.
    pub(crate) language: Option<&'a str>,
}

impl<'a> Hud<'a> {
    /// `game`'s HUD in the language the user chose in `integrations`.
    pub(crate) fn chosen(game: &'static Game, integrations: &'a IntegrationSettings) -> Self {
        Self { game, language: integrations.language(&game.game_id()) }
    }

    /// The profile it names, checked to be the game's and the language's.
    pub(crate) fn load(self) -> Result<Profile, ProfileError> {
        Profile::for_game(self.game, self.language)
    }
}

/// Why the screen of `game` cannot be read by its package's rules in one of their languages; a game
/// without such rules has no reason. It loads their profiles, so it is asked once per version.
pub fn reads_its_screen(game: &'static Game) -> Result<(), String> {
    let languages = game.hud.as_ref().map_or(&[][..], |hud| hud.languages);
    languages.iter().try_for_each(|language| {
        let hud = Hud { game, language: Some(language.code) };
        hud.load().map(drop).map_err(|error| t!("detector.profile", error = error.to_string()))
    })
}

/// Whether the detector of `game`, whose integration is `integration`, runs (module doc, When):
/// not while its match report runs (`crate::control::sources::report`'s `runs_for`, whose other
/// terms this one holds already), nor beside a push integration that is not installed.
pub(crate) fn runs_for(
    game: &GameProfile,
    integration: Option<&Game>,
    settings: &Settings,
) -> bool {
    let installed = &settings.integrations.installed;
    game.has_source(GameSource::ScreenRules)
        && (!game.has_source(GameSource::LocalApiPush) || installed.contains(&game.id))
        && !settings.auto_clips.disabled_games.contains(&game.id)
        && !report_switched_on(game, integration, settings)
}

/// Whether the user's switch of `game`'s match report is on: the user's choice, else the
/// report's own default (`bsp_integration::ReportDef::on_by_default`); false for a game without
/// one.
pub(crate) fn report_switched_on(
    game: &GameProfile,
    integration: Option<&Game>,
    settings: &Settings,
) -> bool {
    let def = integration.and_then(|integration| integration.report.as_ref());
    let def = def.filter(|_| game.has_source(GameSource::MatchReport));
    def.is_some_and(|def| settings.integrations.report_on(&game.id, def.on_by_default))
}

/// The GPU side of a detector: a profile's regions reduced to class masks. [`GpuRegions`] in the
/// engine; the tests run the frame step on masks in memory.
pub(crate) trait RegionPass {
    type Frame;

    /// One mask per region, shaped for [`Self::poll`]; called once at setup.
    fn masks(&self) -> Vec<ClassMasks>;

    /// Sets the HDR tone map's state for the next passes (`crate::frame::tone`).
    fn set_tone(&mut self, state: ToneState);

    /// Queues the pass over `frame`, tagged with the frame's time.
    fn submit(&mut self, frame: &Self::Frame, tag: Timestamp) -> Result<(), GpuError>;

    /// Writes the oldest finished pass into `out` and returns its tag; `None` while none has
    /// finished. Never waits.
    fn poll(&mut self, out: &mut [ClassMasks]) -> Result<Option<Timestamp>, GpuError>;

    /// Passes overwritten before they were read, since the pass was made.
    fn dropped(&self) -> u64;

    /// The mean GPU time of the passes since the last call, in microseconds.
    fn take_mean_gpu_us(&mut self) -> Option<u32>;
}

/// The region pass on the session's GPU, over the capture textures.
pub(crate) struct GpuRegions {
    device: Arc<GpuDevice>,
    stats: RegionStats,
}

impl GpuRegions {
    /// The pass over `profile`'s regions and colour classes.
    pub(crate) fn open(device: &Arc<GpuDevice>, profile: &Profile) -> Result<Self, GpuError> {
        let stats = RegionStats::new(device, profile.regions(), profile.classes())?;
        Ok(Self { device: Arc::clone(device), stats })
    }
}

impl RegionPass for GpuRegions {
    type Frame = CaptureTexture;

    fn masks(&self) -> Vec<ClassMasks> {
        self.stats.masks()
    }

    fn set_tone(&mut self, state: ToneState) {
        self.stats.set_tone(state);
    }

    fn submit(&mut self, frame: &CaptureTexture, tag: Timestamp) -> Result<(), GpuError> {
        self.stats.submit(&self.device, frame, tag)
    }

    fn poll(&mut self, out: &mut [ClassMasks]) -> Result<Option<Timestamp>, GpuError> {
        self.stats.poll(&self.device, out)
    }

    fn dropped(&self) -> u64 {
        self.stats.dropped()
    }

    fn take_mean_gpu_us(&mut self) -> Option<u32> {
        self.stats.take_mean_gpu_us()
    }
}

/// The detector rate (module doc, Rate).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RateGate {
    /// The slot of the last pass.
    last: Option<i64>,
}

impl RateGate {
    /// Whether the frame at `time` gets a pass.
    pub(crate) fn admit(&mut self, time: Timestamp) -> bool {
        let slot = time.as_hns().div_euclid(SLOT.as_hns());
        if self.last.is_some_and(|last| slot <= last) {
            return false;
        }
        self.last = Some(slot);
        true
    }
}

/// What switches a session's detector; the control thread writes it.
#[derive(Debug, Default)]
pub(crate) struct Switch {
    /// On while the detector runs ([`runs_for`]).
    pub(crate) on: AtomicBool,
    /// On while the game's code wants the numbers its picture shows (module doc, Numbers).
    pub(crate) look: AtomicBool,
}

/// What a session's detector is switched by and reports to.
#[derive(Clone)]
pub(crate) struct Wiring {
    /// The game of the session's run, which every event names (module doc, Events).
    pub(crate) game: GameId,
    pub(crate) switch: Arc<Switch>,
    pub(crate) events: SyncSender<ControlMessage>,
    pub(crate) clock: SharedClock,
    pub(crate) counters: Arc<StageCounters>,
}

/// What a session's detector tells the control thread (module doc, Report).
#[derive(Debug, Default)]
pub(crate) struct DetectorReport {
    /// The passes the detector ticked on since setup.
    ticks: AtomicU64,
    /// Why it stopped for the session.
    stopped: OnceLock<String>,
}

impl DetectorReport {
    /// The detector ticked on one more pass.
    pub(crate) fn ticked(&self) {
        self.ticks.fetch_add(1, Ordering::Relaxed);
    }

    /// The detector stopped for `reason`; a later stop keeps the first reason.
    pub(crate) fn stop(&self, reason: String) {
        // Set once: the detector runs nothing after its stop.
        let _first_kept = self.stopped.set(reason);
    }

    fn ticks(&self) -> u64 {
        self.ticks.load(Ordering::Relaxed)
    }
}

/// A session's detector as the control thread watches it (module doc, Report).
#[derive(Debug)]
pub(crate) struct DetectorWatch {
    /// The report of the detector at work, then those of the ones with newer rules that wait for its
    /// place, two at the most; or why none was set up.
    reports: Result<Vec<Arc<DetectorReport>>, String>,
    /// The tick count the last look saw, and when it saw it rise.
    seen: u64,
    rose: Option<Timestamp>,
}

impl DetectorWatch {
    pub(crate) fn running(report: Arc<DetectorReport>) -> Self {
        Self { reports: Ok(vec![report]), seen: 0, rose: None }
    }

    pub(crate) fn failed(reason: String) -> Self {
        Self { reports: Err(reason), seen: 0, rose: None }
    }

    /// The detector of `report` is on its way to the place of the one at work ([`renew`]).
    pub(crate) fn renewed(&mut self, report: Arc<DetectorReport>) {
        self.settle();
        match &mut self.reports {
            Ok(reports) => {
                // Only the newest of those that wait will read, and the one before it may have
                // begun since the last look.
                if reports.len() > 2 {
                    reports.remove(1);
                }
                reports.push(report);
            }
            Err(_) => *self = Self::running(report),
        }
    }

    /// One that ticked took the place of those before it.
    fn settle(&mut self) {
        let Ok(reports) = &mut self.reports else { return };
        if let Some(at) = reports.iter().rposition(|own| own.ticks() > 0).filter(|at| *at > 0) {
            reports.drain(..at);
            self.seen = 0;
        }
    }

    /// A look at `now`: when the tick count last rose, or why the detector does not run.
    pub(crate) fn look(&mut self, now: Timestamp) -> Result<Option<Timestamp>, &str> {
        self.settle();
        let reports = self.reports.as_ref().map_err(String::as_str)?;
        let Some(report) = reports.first() else { return Ok(None) };
        if let Some(reason) = report.stopped.get() {
            return Err(reason);
        }
        let ticks = report.ticks();
        if ticks != self.seen {
            self.seen = ticks;
            self.rose = Some(now);
        }
        Ok(self.rose)
    }
}

/// A session's detector on the video thread (module doc).
pub(crate) struct LiveDetector<P: RegionPass> {
    pass: P,
    /// The masks every poll writes into, from [`RegionPass::masks`].
    masks: Vec<ClassMasks>,
    profile: Profile,
    detector: Detector,
    gate: RateGate,
    wiring: Wiring,
    /// Whether the detector was on for the last frame, and whether it looked.
    was_on: bool,
    looked: bool,
    /// Passes of frames before this time predate the last switch-on or look; their results are
    /// skipped.
    since: Timestamp,
    /// A GPU error stopped the detector for the session.
    stopped: bool,
    /// The slowest tick since the last publish.
    slowest: Option<TimeSpan>,
    /// [`RegionPass::dropped`] at the last publish.
    dropped: u64,
    report: Arc<DetectorReport>,
}

/// The detector of a session of `game` (module doc, Setup) with the profile of `hud`: `None` when
/// the game has no detector, no HUD profile or one that does not load, or its pass does not open.
/// `open` makes the region pass from the profile.
pub(crate) fn setup<P: RegionPass>(
    game: &GameProfile,
    hud: Option<Hud<'_>>,
    open: impl FnOnce(&Profile) -> Result<P, GpuError>,
    wiring: Wiring,
) -> Option<LiveDetector<P>> {
    if !game.has_source(GameSource::ScreenRules) {
        return None;
    }
    let profile = hud
        .ok_or_else(|| ProfileError::NoHud(game.name.clone()))
        .and_then(Hud::load)
        .inspect_err(|error| tracing::warn!("{} runs without its detector: {error}", game.name))
        .ok()?;
    let pass = open(&profile)
        .inspect_err(|error| {
            tracing::warn!("{} runs without its detector: the region pass: {error}", game.name);
        })
        .ok()?;
    tracing::info!(
        "the detector of {} is ready (profile version {})",
        game.name,
        profile.version()
    );
    Some(LiveDetector {
        masks: pass.masks(),
        detector: Detector::new(&profile),
        pass,
        profile,
        gate: RateGate::default(),
        wiring,
        was_on: true,
        looked: true,
        since: Timestamp::from_hns(i64::MIN),
        stopped: false,
        slowest: None,
        dropped: 0,
        report: Arc::default(),
    })
}

impl<P: RegionPass> LiveDetector<P> {
    /// What the detector tells the control thread (module doc, Report).
    pub(crate) fn report(&self) -> &Arc<DetectorReport> {
        &self.report
    }

    /// Sets the HDR tone map's state of the region pass (`crate::frame::tone`).
    pub(crate) fn set_tone(&mut self, state: ToneState) {
        self.pass.set_tone(state);
    }

    /// The frame at `time` (module doc, Per frame); `true` when a pass over it was queued.
    pub(crate) fn on_frame(&mut self, frame: &P::Frame, time: Timestamp) -> bool {
        if !self.runs(time) {
            return false;
        }
        let is_read = self.submit_due(frame, time);
        self.poll();
        is_read
    }

    /// Submits the pass over `frame` when the gate admits it; `true` when it did.
    pub(crate) fn submit_due(&mut self, frame: &P::Frame, time: Timestamp) -> bool {
        if !self.gate.admit(time) {
            return false;
        }
        match self.pass.submit(frame, time) {
            Ok(()) => true,
            Err(error) => {
                self.stop(&error);
                false
            }
        }
    }

    /// Reads the oldest finished pass and ticks the detector with it; `true` when one was read.
    pub(crate) fn poll(&mut self) -> bool {
        if self.stopped {
            return false;
        }
        let tag = match self.pass.poll(&mut self.masks) {
            Ok(Some(tag)) => tag,
            Ok(None) => return false,
            Err(error) => {
                self.stop(&error);
                return false;
            }
        };
        if tag >= self.since {
            self.tick(tag);
        }
        true
    }

    /// Publishes the cost and the lost passes since the last call (module doc, Cost).
    pub(crate) fn publish(&mut self) {
        let counters = &self.wiring.counters;
        if let Some(us) = self.pass.take_mean_gpu_us() {
            StageCounters::set(&counters.detect_gpu_us, us);
        }
        if let Some(slowest) = self.slowest.take() {
            StageCounters::set(&counters.detect_tick_us, micros(slowest));
        }
        let dropped = self.pass.dropped();
        StageCounters::add(&counters.detector_results_lost, dropped.saturating_sub(self.dropped));
        self.dropped = dropped;
    }

    /// Whether one with newer rules may take its place at `now` ([`renew`]): it reads nothing, or it
    /// told every moment it saw.
    fn is_at_rest(&self, now: Timestamp) -> bool {
        let is_off = self.stopped || !self.wiring.switch.on.load(Ordering::Relaxed);
        is_off || self.detector.is_at_rest(now)
    }

    /// `next` takes its place: what it still holds goes out, and no slot gets a second pass.
    fn hand_over(&mut self, next: &mut Self) {
        if self.was_on && !self.stopped {
            while let Some(fired) = self.detector.finish() {
                self.hand_off(ControlMessage::Detected(self.wiring.game.clone(), fired.event));
            }
        }
        next.gate = self.gate;
    }

    /// Whether the detector runs for the frame at `time`; switched on again, it starts fresh,
    /// and with a new look it forgets the numbers of the last (module doc).
    fn runs(&mut self, time: Timestamp) -> bool {
        let on = !self.stopped && self.wiring.switch.on.load(Ordering::Relaxed);
        if on && !self.was_on {
            self.detector = Detector::new(&self.profile);
            self.since = time;
        }
        self.was_on = on;
        let looks =
            self.profile.fuse().is_some() || self.wiring.switch.look.load(Ordering::Relaxed);
        if looks && !self.looked {
            self.detector.rest();
            self.since = time;
        }
        self.looked = looks;
        on && looks
    }

    fn tick(&mut self, time: Timestamp) {
        let start = self.wiring.clock.now();
        let event = self.detector.tick(time, &self.masks);
        let took = self.wiring.clock.now().since(start);
        self.slowest = Some(self.slowest.map_or(took, |slowest| slowest.max(took)));
        self.report.ticked();
        if let Some(event) = event {
            self.hand_off(ControlMessage::Detected(self.wiring.game.clone(), event));
        }
        if let Some(counts) = self.detector.take_counts()
            && let Some(form) = self.detector.counts().and_then(CountsRule::form)
        {
            let (game, form) = (self.wiring.game.clone(), Arc::clone(form));
            self.hand_off(ControlMessage::Counted(game, counts, form));
        }
    }

    fn hand_off(&self, message: ControlMessage) {
        let counters = &self.wiring.counters;
        match self.wiring.events.try_send(message) {
            Ok(()) => StageCounters::bump(&counters.detector_events),
            Err(TrySendError::Full(_)) => StageCounters::bump(&counters.detector_results_lost),
            // The engine is ending; nobody takes events any more.
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    fn stop(&mut self, error: &GpuError) {
        self.stopped = true;
        let game = self.profile.game().as_str();
        tracing::warn!("the detector of {game} stopped for this session: {error}");
        self.report.stop(t!("detector.stopped", error = error.to_string()));
    }
}

/// A span in whole microseconds, rounded up, so a budget check never reads low.
fn micros(span: TimeSpan) -> u32 {
    let hns = u64::try_from(span.as_hns()).unwrap_or(0);
    u32::try_from(hns.div_ceil(10)).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[path = "detect_tests.rs"]
mod tests;
