//! The export queue as a state machine: [`Queue::step`] takes one [`Event`] and says what the app
//! must do for it ([`Effect`]). It starts no process, reads no clock and opens no window, so every
//! rule here is tested with generated events (`queue_tests`).
//!
//! - **A batch** is every export asked for since the queue last stood empty or ended, in the
//!   order asked. An [`Event::Add`] while exports run or wait joins their batch; one after the
//!   batch ended starts a new one, and the ended batch's card goes.
//! - **One at a time.** At most one job is [`State::Running`]. The next one starts only after
//!   the worker of the one before is gone ([`Told::Gone`]), so two worker processes never run
//!   side by side.
//! - **A game in front** ([`Event::Front`]) starts nothing. The running worker hears
//!   [`Word::Pause`] and, when the game leaves, [`Word::Resume`]; a job that has not started
//!   waits. The app says which game is in front; the queue only keeps its name for the card.
//! - **Cancel** ends the running export; its job leaves the batch when its worker is gone. A
//!   job that already told its result keeps it: its file is written. Cancel all also drops
//!   every job that waits. Nothing runs and one waits for the game: Cancel drops that one.
//! - **A failed job** keeps its [`Fault`] and does not stop the queue. A worker that ends
//!   without a result has crashed ([`Fault::Crashed`]).
//! - **The batch's end** (nothing runs, nothing waits): one [`Effect::Reveal`] with every file
//!   the batch made, at once when no game is in front, else when the game leaves. Never after
//!   Cancel all, and never twice for one batch. The setting "Open the folder" is the app's to
//!   check when it carries the effect out.
//! - **The time left** is measured over the encode pass that runs: the frames since the pass
//!   began (or since the export went on after a game) against the time they took, once
//!   [`MEASURED`] has passed. A pause, a new pass and a new step start the measure again.
//!
//! [`MEASURED`] and the bar's shares are our own numbers.

use std::path::{Path, PathBuf};

use bsp_ipc::{ExportFailure, ExportNotice, ExportStep, SoundAsk, VideoAsk};
use bsp_model::clip::{InputOverlay, Trim};
use bsp_model::settings::{Plan, PresetId};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::ByteSize;

/// How long a pass must have run before the queue tells the time left (module doc).
pub const MEASURED: TimeSpan = TimeSpan::from_secs(2);

/// The bar's share for reading and mixing the sound, where a job mixes (module doc).
const READING_SHARE: f32 = 0.05;
/// Where the bar stands while the file is written: never full before the end.
const WRITING_AT: f32 = 0.99;

/// One job of the queue, for its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobId(u64);

/// One export as it was asked for: the preset's values of that moment, not its id, so an edit
/// in the settings never changes an export that waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// The clip's title, for the card.
    pub clip: String,
    pub source: PathBuf,
    /// What the export's file name starts with.
    pub stem: String,
    /// The Exports folder of the moment it was asked for.
    pub folder: PathBuf,
    pub range: Option<Trim>,
    /// The length the export takes, where the library knows the clip: for the sentence of a
    /// part too long for its size.
    pub length: Option<TimeSpan>,
    pub preset: PresetId,
    pub preset_name: String,
    /// What to make; `None` when the preset was gone as the export was asked for.
    pub make: Option<Make>,
}

/// What an export makes: the worker's asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Make {
    pub video: VideoAsk,
    pub sound: SoundAsk,
    pub overlay: Option<InputOverlay>,
    /// Whether what add-ons draw over the clip is burnt in too.
    pub has_layers: bool,
}

/// Why a job did not finish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The worker's own reason.
    Worker(ExportFailure),
    /// The recorder's program, which does the export, did not start.
    NoWorker,
    /// The worker ended without a result.
    Crashed,
    /// The preset was gone as the export was asked for.
    NoPreset,
    /// Every name for the export is taken in the Exports folder.
    NoName,
}

impl Fault {
    /// Whether the same export may work when it is asked for again ("Try again").
    pub const fn can_retry(self) -> bool {
        match self {
            Self::NoWorker | Self::Crashed => true,
            Self::Worker(reason) => matches!(
                reason,
                ExportFailure::NoEncoder
                    | ExportFailure::DiskFull
                    | ExportFailure::NoInput
                    | ExportFailure::NothingToDraw
                    | ExportFailure::Job
                    | ExportFailure::Other
                    | ExportFailure::Cancelled
                    | ExportFailure::Undecodable(bsp_ipc::Undecodable::Failed)
            ),
            Self::NoPreset | Self::NoName => false,
        }
    }
}

/// Where the measure of the time left began.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pace {
    since: Timestamp,
    from: u64,
}

impl Pace {
    /// The time `total - done` frames take at the pace since the measure began; `None` before
    /// [`MEASURED`] has passed or a frame was made.
    fn left(self, at: Timestamp, done: u64, total: u64) -> Option<TimeSpan> {
        let spent = at.since(self.since);
        let made = done.checked_sub(self.from).filter(|made| *made > 0)?;
        if spent < MEASURED {
            return None;
        }
        let rest = i128::from(total.saturating_sub(done));
        let hns = i128::from(spent.as_hns()) * rest / i128::from(made);
        Some(TimeSpan::from_hns(i64::try_from(hns).unwrap_or(i64::MAX)))
    }
}

/// What the worker's last notice with a result said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Finished {
    bytes: ByteSize,
    elapsed: TimeSpan,
}

/// The running export.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    /// The new file's path, once the worker's side picked a free name.
    pub file: Option<PathBuf>,
    /// What the worker resolved the job to.
    pub plan: Option<Plan>,
    pub step: Option<ExportStep>,
    pub pass: u8,
    pub done: u64,
    pub total: u64,
    /// The time left of the encode pass, once it can be told.
    pub left: Option<TimeSpan>,
    /// It waits while a game is in front.
    pub is_paused: bool,
    pub is_cancelled: bool,
    pace: Option<Pace>,
    result: Option<Result<Finished, Fault>>,
}

impl Run {
    /// How far the export is, 0 to 1, for the bar (module doc): the sound's share first where
    /// the job `mixes`, then the frames, and just under full while the file is written.
    pub fn fraction(&self, mixes: bool) -> f32 {
        let lead = if mixes { READING_SHARE } else { 0.0 };
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "a share of a frame count, shown as a bar and a whole percent"
        )]
        let share = (self.done.min(self.total) as f64 / self.total.max(1) as f64) as f32;
        match self.step {
            None => 0.0,
            Some(ExportStep::Reading) => lead * share,
            Some(ExportStep::Encoding) => lead + (WRITING_AT - lead) * share,
            Some(ExportStep::Writing) => WRITING_AT,
        }
    }

    fn take(&mut self, at: Timestamp, notice: &ExportNotice) {
        match *notice {
            ExportNotice::Started { plan, frames } => {
                self.plan = Some(plan);
                self.total = frames;
            }
            ExportNotice::Progress { step, pass, frames_done, frames } => {
                if self.step != Some(step) || self.pass != pass {
                    self.rest();
                }
                (self.step, self.pass) = (Some(step), pass);
                (self.done, self.total) = (frames_done, frames);
                if step == ExportStep::Encoding && !self.is_paused {
                    let pace = *self.pace.get_or_insert(Pace { since: at, from: frames_done });
                    self.left = pace.left(at, frames_done, frames);
                }
            }
            ExportNotice::Done { bytes, elapsed, .. } => {
                self.result = Some(Ok(Finished { bytes, elapsed }));
            }
            ExportNotice::Failed { reason, .. } => {
                self.result = Some(Err(Fault::Worker(reason)));
            }
        }
    }

    /// The measure of the time left starts again.
    const fn rest(&mut self) {
        self.pace = None;
        self.left = None;
    }

    /// Whether a word still reaches an export: it neither told its result nor was cancelled.
    const fn hears(&self) -> bool {
        self.result.is_none() && !self.is_cancelled
    }
}

/// A written export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub file: PathBuf,
    pub plan: Option<Plan>,
    pub bytes: ByteSize,
    /// How long the worker took.
    pub elapsed: TimeSpan,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Waiting,
    Running(Run),
    Done(Made),
    Failed(Fault),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: JobId,
    pub order: Order,
    pub state: State,
}

/// What the supervisor of a worker tells about it, in this order: the file's name, the
/// worker's notices, and its end last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The free name the new file gets.
    Named(PathBuf),
    Notice(ExportNotice),
    /// The recorder's program did not start.
    NoWorker,
    /// Every name is taken.
    NoName,
    /// The worker's process is gone, or never started.
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Exports the user asked for together.
    Add(Vec<Order>),
    /// The game in front by its name, `None` when none is.
    Front(Option<String>),
    Told(JobId, Told),
    /// The X of the running or waiting export.
    Cancel,
    CancelAll,
    /// The X of an ended batch's card.
    Close,
    /// The chevron.
    Toggle,
    /// "Try again": the ended batch's failed exports that may work now, as a new batch.
    Retry,
}

/// A word on the worker's standard input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    Pause,
    Resume,
    Cancel,
}

/// What the app does for a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Start the worker of this job.
    Start(JobId, Box<Order>),
    /// Say this to the running worker.
    Say(Word),
    /// Show these files in one Explorer window, where the user's setting asks for it.
    Reveal(Vec<PathBuf>),
}

/// Whether the batch's Explorer window is still to open (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Reveal {
    #[default]
    Due,
    Done,
    Never,
}

/// The queue (module doc).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Queue {
    jobs: Vec<Job>,
    /// The last job id given.
    last: u64,
    front: Option<String>,
    is_open: bool,
    reveal: Reveal,
}

impl Queue {
    /// One step: `event` at `at` on the app's clock; what the app must do for it.
    pub fn step(&mut self, at: Timestamp, event: Event) -> Vec<Effect> {
        match event {
            Event::Add(orders) => self.add(orders),
            Event::Front(game) => self.front_changed(game),
            Event::Told(id, told) => self.told(at, id, told),
            Event::Cancel => self.cancel(),
            Event::CancelAll => self.cancel_all(),
            Event::Close => {
                if self.has_ended() {
                    self.clear();
                }
                Vec::new()
            }
            Event::Toggle => {
                self.is_open = !self.is_open;
                Vec::new()
            }
            Event::Retry => self.retry(),
        }
    }

    /// Names each export's clip again, in the language in use now, where `title` knows its video.
    pub fn retitle(&mut self, title: impl Fn(&Path) -> Option<String>) {
        for order in self.jobs.iter_mut().map(|job| &mut job.order) {
            if let Some(title) = title(&order.source) {
                order.clip = title;
            }
        }
    }

    /// The batch, in the order asked.
    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }

    /// The name of the game in front.
    pub fn front(&self) -> Option<&str> {
        self.front.as_deref()
    }

    /// Whether the card shows the batch's other exports.
    pub const fn is_open(&self) -> bool {
        self.is_open
    }

    /// The exports that run or wait: what a close of the app would cancel.
    pub fn pending(&self) -> usize {
        self.jobs.iter().filter(|job| is_pending(job)).count()
    }

    /// Nothing runs and nothing waits.
    pub fn has_ended(&self) -> bool {
        self.pending() == 0
    }

    /// Whether the batch's Explorer window waits for the game in front to leave.
    pub fn reveal_waits(&self) -> bool {
        self.has_ended() && self.reveal == Reveal::Due && self.made().next().is_some()
    }

    /// The files the batch made, in the order asked.
    pub fn made(&self) -> impl Iterator<Item = &Made> {
        self.jobs.iter().filter_map(|job| match &job.state {
            State::Done(made) => Some(made),
            _ => None,
        })
    }

    fn add(&mut self, orders: Vec<Order>) -> Vec<Effect> {
        if orders.is_empty() {
            return Vec::new();
        }
        if self.has_ended() {
            self.clear();
        }
        // New exports are worth their window, also after a Cancel all whose export still ends.
        self.reveal = Reveal::Due;
        for order in orders {
            let state =
                if order.make.is_some() { State::Waiting } else { State::Failed(Fault::NoPreset) };
            self.last += 1;
            self.jobs.push(Job { id: JobId(self.last), order, state });
        }
        self.advance()
    }

    fn clear(&mut self) {
        self.jobs.clear();
        self.is_open = false;
        self.reveal = Reveal::Due;
    }

    fn front_changed(&mut self, game: Option<String>) -> Vec<Effect> {
        let (was_in_front, is_in_front) = (self.front.is_some(), game.is_some());
        self.front = game;
        // Another game took the front from the first: nothing new to say.
        if was_in_front == is_in_front {
            return Vec::new();
        }
        let mut effects = Vec::new();
        if let Some(run) = self.run_mut().filter(|run| run.hears()) {
            run.is_paused = is_in_front;
            run.rest();
            effects.push(Effect::Say(if is_in_front { Word::Pause } else { Word::Resume }));
        }
        effects.extend(self.advance());
        effects
    }

    fn told(&mut self, at: Timestamp, id: JobId, told: Told) -> Vec<Effect> {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return Vec::new();
        };
        let State::Running(run) = &mut job.state else {
            return Vec::new();
        };
        match told {
            Told::Named(file) => run.file = Some(file),
            Told::Notice(notice) => run.take(at, &notice),
            Told::NoWorker => run.result = Some(Err(Fault::NoWorker)),
            Told::NoName => run.result = Some(Err(Fault::NoName)),
            Told::Gone => return self.gone(id),
        }
        Vec::new()
    }

    /// The worker of job `id` is gone: the job takes its result, or leaves when it was
    /// cancelled, and the next one starts.
    fn gone(&mut self, id: JobId) -> Vec<Effect> {
        let Some(at) = self.jobs.iter().position(|job| job.id == id) else {
            return Vec::new();
        };
        let job = self.jobs.remove(at);
        let State::Running(run) = job.state else {
            self.jobs.insert(at, job);
            return Vec::new();
        };
        let state = match (run.result, run.file) {
            // Written before the cancel reached it: the file is there, so it counts.
            (Some(Ok(finished)), Some(file)) => Some(State::Done(Made {
                file,
                plan: run.plan,
                bytes: finished.bytes,
                elapsed: finished.elapsed,
            })),
            _ if run.is_cancelled => None,
            (Some(Err(Fault::Worker(ExportFailure::Cancelled))), _) => None,
            (Some(Err(fault)), _) => Some(State::Failed(fault)),
            (None, _) | (Some(Ok(_)), None) => Some(State::Failed(Fault::Crashed)),
        };
        if let Some(state) = state {
            self.jobs.insert(at, Job { state, ..job });
        }
        self.advance()
    }

    fn cancel(&mut self) -> Vec<Effect> {
        if let Some(run) = self.run_mut() {
            if !run.hears() {
                return Vec::new();
            }
            run.is_cancelled = true;
            return vec![Effect::Say(Word::Cancel)];
        }
        // Nothing runs: the export that waits for the game goes.
        if let Some(at) = self.jobs.iter().position(|job| job.state == State::Waiting) {
            self.jobs.remove(at);
        }
        self.advance()
    }

    fn cancel_all(&mut self) -> Vec<Effect> {
        self.jobs.retain(|job| job.state != State::Waiting);
        self.reveal = Reveal::Never;
        match self.run_mut().filter(|run| run.hears()) {
            Some(run) => {
                run.is_cancelled = true;
                vec![Effect::Say(Word::Cancel)]
            }
            None => Vec::new(),
        }
    }

    fn retry(&mut self) -> Vec<Effect> {
        if !self.has_ended() {
            return Vec::new();
        }
        let failed = |job: &Job| matches!(job.state, State::Failed(fault) if fault.can_retry());
        let again = self.jobs.iter().filter(|job| failed(job)).map(|job| job.order.clone());
        let again: Vec<Order> = again.collect();
        self.add(again)
    }

    fn run_mut(&mut self) -> Option<&mut Run> {
        self.jobs.iter_mut().find_map(|job| match &mut job.state {
            State::Running(run) => Some(run),
            _ => None,
        })
    }

    /// Starts the next export when none runs and no game is in front; at the batch's end, the
    /// Explorer window (module doc).
    fn advance(&mut self) -> Vec<Effect> {
        if self.jobs.iter().any(|job| matches!(job.state, State::Running(_))) {
            return Vec::new();
        }
        let is_in_front = self.front.is_some();
        if let Some(job) = self.jobs.iter_mut().find(|job| job.state == State::Waiting) {
            if is_in_front {
                return Vec::new();
            }
            job.state = State::Running(Run::default());
            return vec![Effect::Start(job.id, Box::new(job.order.clone()))];
        }
        if self.reveal != Reveal::Due || is_in_front {
            return Vec::new();
        }
        let files: Vec<PathBuf> = self.made().map(|made| made.file.clone()).collect();
        if files.is_empty() {
            return Vec::new();
        }
        self.reveal = Reveal::Done;
        vec![Effect::Reveal(files)]
    }
}

const fn is_pending(job: &Job) -> bool {
    matches!(job.state, State::Waiting | State::Running(_))
}

#[cfg(test)]
#[path = "queue_tests.rs"]
pub(super) mod tests;
