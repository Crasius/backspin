//! The codec test: which codecs of the graphics card really record and play back, because a driver
//! can offer one and still fail it, which the user would learn from a lost clip.
//!
//! - **By itself, once.** The card the settings record on is tested when no result for it and its
//!   driver is known ([`load`]): at the recorder's start, after a game, after
//!   another card was chosen and when an app asks for the GPUs, which is when a new driver shows.
//! - **Never beside a game.** It starts only while none runs, a switched-off one included, and a
//!   game that starts ends it at once; it runs again after the game.
//! - **By hand** (`Command::TestCodecs`): the user's test runs whatever is known, also beside a
//!   game, and ends the recorder's own. A second ask for the same card changes nothing.
//! - **Off the control thread.** A test waits for one process per codec ([`TestCodecs`]) on a
//!   thread of its own (`bsp-codecs`), which sends each step as [`ControlMsg::CodecTest`]. A
//!   codec that fails is tried a second time before it counts as broken.
//! - **What follows.** Each verdict goes to the pipeline, whose next session records no broken
//!   codec (`bsp_model::control::EncodeSupport::resolve`), and to the apps with the GPU list, once
//!   one asked for it: to list the GPUs opens a device on each, which nobody needs before. A
//!   verdict stands until the next one for the same codec replaces it. Finished tests are saved.
//!
//! The list holds one entry per card name: a new driver's replaces the old one's.
//!
//! [`ControlMsg::CodecTest`]: crate::queue::ControlMsg::CodecTest

pub mod check;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::thread::{self, JoinHandle};

use bsp_i18n::t;
use bsp_ipc::{ClientId, Command, Notice};
use bsp_model::clip::VideoCodec;
use bsp_model::control::EncodeSupport;
use bsp_model::control::codec_test::{CodecVerdict, TestedGpu};
use bsp_model::settings::GpuChoice;
use bsp_store::AppPaths;
use bsp_store::json_file::{self, LoadNote};
use tracing::{info, warn};

use self::check::{CodecCheck, Stop, TestCodecs};
use super::ControlLoop;
use crate::queue::{ControlMsg, ControlQueue};

/// What the tests before this start found, from `codecs.json` in the local data folder: it speaks
/// of this PC's hardware and can be made again, so it lies apart from the settings. A missing or
/// damaged file is an empty list, and the recorder tests again.
pub fn load(paths: &AppPaths) -> (Vec<TestedGpu>, Option<LoadNote>) {
    let loaded = json_file::load_json(&paths.tested_codecs_file());
    (loaded.value, loaded.note)
}

/// What the `bsp-codecs` thread tells the control thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodecStep {
    /// `codec` is under test on the card (its name and driver version).
    Begun {
        card: (String, u64),
        codec: VideoCodec,
    },
    Tried {
        card: (String, u64),
        codec: VideoCodec,
        verdict: CodecVerdict,
    },
    Ended(TestEnd),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestEnd {
    Finished,
    /// This card and driver were tested before.
    Known,
    Stopped,
    /// There is no card or a check did not start: nothing is known, and only another occasion
    /// tries again.
    NotRun,
}

/// One test to run.
struct Ask {
    gpu: Option<GpuChoice>,
    /// The app whose user asked; `None` for the recorder's own.
    client: Option<ClientId>,
}

/// The test that runs.
struct Run {
    ask: Ask,
    stop: Arc<Stop>,
    thread: JoinHandle<()>,
}

/// The codec test's state (module doc).
pub(super) struct Codecs {
    probe: Arc<dyn TestCodecs>,
    tested: Vec<TestedGpu>,
    run: Option<Run>,
    /// The user's ask that waits until the stopped test before it ended.
    next: Option<Ask>,
    /// The pipeline ran and no game did at the last look.
    is_quiet: bool,
    /// An app asked for the GPUs.
    is_listed: bool,
}

impl Codecs {
    pub(super) fn new(probe: Arc<dyn TestCodecs>, tested: Vec<TestedGpu>) -> Self {
        Self { probe, tested, run: None, next: None, is_quiet: false, is_listed: false }
    }

    pub(super) fn tested(&self) -> &[TestedGpu] {
        &self.tested
    }

    /// Ends a test and joins its thread.
    pub(super) fn shut_down(&mut self) {
        if let Some(run) = self.run.take() {
            run.stop.stop();
            join(run.thread);
        }
    }

    /// The entry of `card`, the only one of its name.
    fn entry(&mut self, (gpu, driver): (String, u64)) -> &mut TestedGpu {
        self.tested.retain(|known| known.gpu != gpu || known.driver == driver);
        let known = self.tested.iter().position(|known| known.gpu == gpu);
        let at = known.unwrap_or_else(|| {
            self.tested.push(TestedGpu { gpu, driver, ..TestedGpu::default() });
            self.tested.len() - 1
        });
        &mut self.tested[at]
    }

    /// Starts `ask`; no test runs.
    fn start(&mut self, ask: Ask, queue: &ControlQueue) -> std::io::Result<()> {
        let stop = Arc::new(Stop::default());
        let work = Work {
            gpu: ask.gpu.clone(),
            known: if ask.client.is_some() { Vec::new() } else { self.tested.clone() },
            probe: Arc::clone(&self.probe),
            stop: Arc::clone(&stop),
            queue: queue.clone(),
        };
        let thread =
            thread::Builder::new().name("bsp-codecs".to_owned()).spawn(move || work.run())?;
        self.run = Some(Run { ask, stop, thread });
        Ok(())
    }
}

fn join(thread: JoinHandle<()>) {
    if thread.join().is_err() {
        warn!("the codec test panicked");
    }
}

/// A test on its thread.
struct Work {
    gpu: Option<GpuChoice>,
    /// The results that make the test needless.
    known: Vec<TestedGpu>,
    probe: Arc<dyn TestCodecs>,
    stop: Arc<Stop>,
    queue: ControlQueue,
}

impl Work {
    fn run(self) {
        let end = self.steps();
        self.tell(CodecStep::Ended(end));
    }

    fn steps(&self) -> TestEnd {
        let Some(card) = self.probe.card(self.gpu.as_ref()) else { return TestEnd::NotRun };
        if TestedGpu::tests_of(&self.known, &card.0, card.1).is_complete() {
            return TestEnd::Known;
        }
        for codec in EncodeSupport::PREFERENCE {
            self.tell(CodecStep::Begun { card: card.clone(), codec });
            let check = CodecCheck { codec, gpu: self.gpu.clone() };
            let test = || self.probe.test(&check, &self.stop);
            // A failure counts once it repeats: the card may have been busy.
            let verdict = match test() {
                Some(verdict) if verdict.is_broken() => test(),
                verdict => verdict,
            };
            if self.stop.is_stopped() {
                return TestEnd::Stopped;
            }
            let Some(verdict) = verdict else { return TestEnd::NotRun };
            self.tell(CodecStep::Tried { card: card.clone(), codec, verdict });
        }
        TestEnd::Finished
    }

    fn tell(&self, step: CodecStep) {
        if let Err(dropped) = self.queue.push(ControlMsg::CodecTest(step)) {
            warn!(?dropped, "the control queue is full; a step of the codec test was dropped");
        }
    }
}

/// After each status: the end of the last game is an occasion to test, the start of one ends the
/// recorder's own test (module doc).
pub(super) fn follow(control: &mut ControlLoop) {
    let is_quiet = control.pipeline.is_some() && control.report.is_quiet();
    let was_quiet = std::mem::replace(&mut control.codecs.is_quiet, is_quiet);
    if is_quiet && !was_quiet {
        look(control);
    }
    if !is_quiet
        && let Some(run) = &control.codecs.run
        && run.ask.client.is_none()
    {
        run.stop.stop();
    }
}

/// An occasion to test the settings' card, if it is not known yet (module doc, By itself).
pub(super) fn look(control: &mut ControlLoop) {
    if !control.codecs.is_quiet || control.codecs.run.is_some() {
        return;
    }
    start(control, Ask { gpu: control.settings.general.gpu.clone(), client: None });
}

/// An app got the GPU list: it hears of every step from now on, and a driver that is new since the
/// last test is tested.
pub(super) fn on_listed(control: &mut ControlLoop) {
    control.codecs.is_listed = true;
    look(control);
}

/// The user of `client` asks for a test of the card `gpu` (module doc, By hand).
pub(super) fn ask(control: &mut ControlLoop, client: ClientId, gpu: Option<GpuChoice>) {
    let ask = Ask { gpu, client: Some(client) };
    let Some(run) = &control.codecs.run else {
        start(control, ask);
        return;
    };
    let is_same = run.ask.client.is_some() && run.ask.gpu == ask.gpu;
    if !is_same || control.codecs.next.is_some() {
        run.stop.stop();
        control.codecs.next = Some(ask);
    }
}

fn start(control: &mut ControlLoop, ask: Ask) {
    let client = ask.client;
    if let Err(error) = control.codecs.start(ask, &control.queue) {
        warn!("the bsp-codecs thread did not start: {error}");
        not_run(control, client);
    }
}

/// Tells the app whose user asked that nothing was tested.
fn not_run(control: &ControlLoop, client: Option<ClientId>) {
    if let Some(client) = client {
        let what = Command::TestCodecs { gpu: None }.label();
        control.fail(Some(client), what, t!("codecs.not_run"));
    }
}

/// Takes a step of the test that runs.
pub(super) fn on_step(control: &mut ControlLoop, step: CodecStep) {
    match step {
        CodecStep::Begun { card, codec } => {
            control.codecs.entry(card).tests.running = Some(codec);
        }
        CodecStep::Tried { card, codec, verdict } => {
            info!("codec test: {} {verdict:?} on {}", codec.label(), card.0);
            control.codecs.entry(card).tests.set(codec, verdict);
        }
        CodecStep::Ended(end) => {
            on_ended(control, end);
            return;
        }
    }
    publish(control);
}

fn on_ended(control: &mut ControlLoop, end: TestEnd) {
    let Some(run) = control.codecs.run.take() else { return };
    join(run.thread);
    if end != TestEnd::Known {
        for known in &mut control.codecs.tested {
            known.tests.running = None;
        }
        publish(control);
    }
    if end == TestEnd::Finished {
        let known = control.codecs.tested.iter().filter(|known| known.tests.is_complete());
        let known: Vec<TestedGpu> = known.cloned().collect();
        if let Err(error) = json_file::save_json(&control.paths.tested_codecs_file(), &known) {
            warn!("codecs.json was not saved, so the next start tests again: {error}");
        }
    }
    if let Some(ask) = control.codecs.next.take() {
        start(control, ask);
        return;
    }
    if end == TestEnd::NotRun {
        not_run(control, run.ask.client);
    }
    // What stopped it, or another card, may be an occasion that found this test still running.
    if end == TestEnd::Stopped || run.ask.gpu != control.settings.general.gpu {
        look(control);
    }
}

/// Hands the verdicts to the pipeline and to the apps (module doc, What follows).
fn publish(control: &mut ControlLoop) {
    let Some(pipeline) = &mut control.pipeline else { return };
    pipeline.set_tested_gpus(&control.codecs.tested);
    if control.codecs.is_listed {
        let gpus = Notice::Gpus(pipeline.gpus());
        control.broadcast(&gpus);
    }
}
