//! The front: every message of the app on the add-on's pipe arrives here, on the pipe's dispatch
//! thread, and goes where it is served.
//!
//! | Messages | Served by |
//! |---|---|
//! | `OpenStream`, `CloseStream` | a thread per open (`super::clip::stream`), the kit's pipes |
//! | `OpenView`, `CloseView` | the kit's view thread with the settings page (`super::Pages`) |
//! | `ClipActions` | a thread per ask, for all its clips (`super::clip::actions`, `offered`) |
//! | `Invoke` of an action on a clip's copy (a fetch and a Bring back say how far they are with `Progress`), `Cancel` | a thread per job (`super::clip::actions`); a Bring back beyond the places waits its turn (`super::places`) |
//! | `Invoke` of one of the add-on's own actions on a clip, `Cancel` | a thread per job (`super::own`) |
//! | everything else: `Hello`, the status, pause and resume, `Shutdown`, the move's actions | the control thread's mailbox (`super::control`) |
//!
//! The dispatch thread never waits for the place or the disk: an open, a menu's actions and a
//! job each run on a thread of their own and answer the app themselves. An app that goes away
//! takes its streams with it (their pipes close) and its views, which end when the pipe tells that
//! the app left.
//!
//! **Bring backs of a selection** (`super::clip::actions`, A selection). The pipe's thread first
//! asks whether the clip's video is here (a look at one file): then the job is done at once,
//! with nothing to say. Else the job takes one of the places (`super::places`) and runs on a
//! thread of its own, or joins the line without one, in the order the app asked; a job that
//! ends runs the next one of the line on its own thread. `Cancel` for a job in the line takes it out and ends it with the sentence of a
//! stopped download.
//!
//! **The menu of a selection** is one ask for every selected clip
//! (`bsp_addon::message::action`, One ask per menu), answered on one thread: the settings read
//! once, each clip the last library read listed, its video here or only on its copy, read from
//! its own sidecar without a scan, the others found with one scan for them all
//! (`super::clip::Site`), and the answer sent in as few messages as fit the pipe
//! (`crate::menu`). So the answers, Bring back among them, come at once whatever the
//! size of the selection and of the library.
//!
//! [`Facts`] is what the control thread keeps for the front: the recorder's word on games, the
//! placement of the fetch threads, the video paths of the last library read (of the clips here
//! and of those only on a copy) and the clip being copied.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use bsp_addon::message::{FromAddon, Outcome, Progress, Step, StreamState, ToAddon};
use bsp_cloud::source::StreamSetup;
use bsp_cloud::wait::StopSignal;
use bsp_i18n::{Kept, t};
use bsp_ipc::{AddonPipe, ClientId, FromClient, PipeSender};
use bsp_model::ids::ClipId;

use super::Pages;
use super::asked::{Asked, OnCopy, asked, not_offered};
use super::clip::stream::Opened;
use super::clip::{Site, actions, stream};
use super::mailbox::{Mail, Post};
use super::own::{Finished, Hands, Told};
use super::places::Places;
use super::sends;
use crate::export::InFront;
use crate::threads::NetworkThreads;
use crate::view::OpenView;

/// The settings page's view id, the one view such an add-on has.
pub const SETTINGS_VIEW: &str = "settings";

/// What the control thread keeps for the front (module doc).
#[derive(Default)]
pub struct Facts {
    no_game: AtomicBool,
    /// Where the fetch threads run (PL-07).
    pub(crate) threads: NetworkThreads,
    /// Whether a game is in front; the recorder's link keeps it.
    pub(crate) in_front: Arc<InFront>,
    clips: Mutex<HashMap<ClipId, PathBuf>>,
    copying: Mutex<Option<ClipId>>,
}

impl Facts {
    pub(crate) fn new(in_front: Arc<InFront>) -> Self {
        Self { in_front, ..Self::default() }
    }

    /// The recorder is there and last said that no game runs.
    pub fn no_game(&self) -> bool {
        self.no_game.load(Ordering::Acquire)
    }

    pub(crate) fn set_no_game(&self, no_game: bool) {
        self.no_game.store(no_game, Ordering::Release);
        self.threads.set_game(!no_game);
    }

    /// The video of `clip` as the last library read found it; for a clip only on its copy,
    /// where its video was.
    pub(crate) fn video_path(&self, clip: ClipId) -> Option<PathBuf> {
        lock(&self.clips).get(&clip).cloned()
    }

    /// The video paths of a new library read.
    pub(crate) fn set_clips(&self, clips: HashMap<ClipId, PathBuf>) {
        *lock(&self.clips) = clips;
    }

    /// The app says that the video of `clip` is, or was, at `video`; a path that is wrong costs the
    /// scan it cost without one (`crate::library::entries`).
    pub(crate) fn learn(&self, clip: Option<&String>, video: Option<String>) {
        if let (Some(Ok(clip)), Some(video)) = (clip.map(|clip| clip.parse()), video) {
            lock(&self.clips).insert(clip, video.into());
        }
    }

    /// The clip being copied to the place, if one is.
    pub(crate) fn copying(&self) -> Option<ClipId> {
        *lock(&self.copying)
    }

    pub(crate) fn set_copying(&self, clip: Option<ClipId>) {
        *lock(&self.copying) = clip;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What is open for the apps, by client and the app's number.
#[derive(Default)]
struct Open {
    streams: HashMap<(ClientId, u32), Opened>,
    views: HashMap<(ClientId, u32), OpenView>,
    jobs: HashMap<(ClientId, u64), Arc<StopSignal>>,
    /// The Bring backs that run and those that wait (module doc).
    backs: Places<CopyJob>,
}

/// What a job does.
#[derive(Clone, PartialEq, Eq)]
enum Task {
    OnCopy(OnCopy),
    /// One of the add-on's own actions, with the choice of its confirmation.
    Own {
        action: String,
        choice: Option<String>,
    },
}

/// An action on a clip an app asked for, under the app's job number.
struct CopyJob {
    client: ClientId,
    job: u64,
    task: Task,
    clip: String,
    stop: Arc<StopSignal>,
}

/// How an action ended: what it did, the toast's sentence, the text for the clipboard and the
/// `ClipChanged` for every app; or why not, in the user's words.
type Ended = Result<(Finished, Option<FromAddon>), Kept>;

/// The front (module doc).
pub(super) struct Front<M> {
    site: Arc<Site>,
    /// The add-on id the data pipes are named by.
    data_pipes: String,
    post: Post<M>,
    pages: Pages,
    notices: OnceLock<PipeSender<AddonPipe>>,
    open: Mutex<Open>,
}

impl<M: Send + 'static> Front<M> {
    pub(super) fn new(site: Site, data_pipes: String, post: Post<M>, pages: Pages) -> Self {
        Self {
            site: Arc::new(site),
            data_pipes,
            post,
            pages,
            notices: OnceLock::new(),
            open: Mutex::new(Open::default()),
        }
    }

    /// The pipe's sending side, once the server runs.
    pub(crate) fn connect(&self, notices: PipeSender<AddonPipe>) {
        let _set_once = self.notices.set(notices);
    }

    fn send(&self, client: ClientId, message: &FromAddon) {
        if let Some(notices) = self.notices.get()
            && let Err(error) = notices.send(client, message)
        {
            tracing::debug!("No answer to {client}: {error}");
        }
    }

    /// Has every open view drawn again (`crate::language`).
    pub(crate) fn draw_again(&self) {
        lock(&self.open).views.values().for_each(OpenView::draw_again);
    }

    /// What the pipe hands over from `client`: a message, or that it left.
    pub(crate) fn hear(self: &Arc<Self>, client: ClientId, heard: FromClient<ToAddon>) {
        match heard {
            FromClient::Command(command) => self.on(client, command),
            FromClient::Gone => self.gone(client),
        }
    }

    /// `client` left, with nothing of it still to come: its views end, and the control thread
    /// hears of it.
    fn gone(&self, client: ClientId) {
        let mut open = lock(&self.open);
        let left: Vec<_> = open.views.extract_if(|(of, _), _| *of == client).collect();
        drop(open);
        for (_, view) in left {
            view.close();
        }
        self.post.send(Mail::Gone { client });
    }

    /// One message of `client` (module doc).
    fn on(self: &Arc<Self>, client: ClientId, command: ToAddon) {
        crate::language::heard(&command);
        match command {
            ToAddon::OpenStream { stream, clip, near } => {
                self.open_stream(client, (stream, near), clip);
            }
            ToAddon::CloseStream { stream } => {
                let opened = lock(&self.open).streams.remove(&(client, stream));
                if let Some(opened) = opened {
                    opened.close();
                }
            }
            ToAddon::OpenView { open, view, section, .. } => {
                self.open_view(client, open, &view, &section);
            }
            ToAddon::CloseView { open } => {
                let view = lock(&self.open).views.remove(&(client, open));
                if let Some(view) = view {
                    view.close();
                }
            }
            ToAddon::ClipActions { ask, clips, copies_text, video } => {
                self.site.facts.learn(clips.first(), video);
                let front = Arc::clone(self);
                spawn("copy-menu", move || {
                    let offers = actions::offered(&front.site, &clips, copies_text);
                    for answer in crate::menu::answers(ask, offers) {
                        front.send(client, &answer);
                    }
                });
            }
            ToAddon::Invoke { job, action, clip, choice } => {
                let place = &self.site.place;
                let is_own = place.own().is_some_and(|own| own.serves(&action));
                match (asked(place.words(), &action, clip.as_deref()), clip) {
                    (_, Some(clip)) if is_own => {
                        self.run_job((client, job), Task::Own { action, choice }, clip);
                    }
                    (Ok(Asked::OnCopy(on_copy, _)), Some(clip)) => {
                        self.run_job((client, job), Task::OnCopy(on_copy), clip);
                    }
                    (_, clip) => {
                        let command = ToAddon::Invoke { job, action, clip, choice };
                        self.post.send(Mail::Command { client, command });
                    }
                }
            }
            ToAddon::Cancel { job } => self.cancel(client, job),
            command => self.post.send(Mail::Command { client, command }),
        }
    }

    fn open_stream(self: &Arc<Self>, client: ClientId, (number, near): (u32, bool), clip: String) {
        let front = Arc::clone(self);
        spawn("copy-open", move || {
            // A preview's stream fetches near what it reads, never the clip whole.
            let setup = if near { StreamSetup::near() } else { StreamSetup::default() };
            // Weak: the stream it is kept in is held by the front.
            let teller = Arc::downgrade(&front);
            let lost: stream::Lost = Arc::new(move |why| {
                tracing::info!("Stream {number} ended: {}", why.source());
                let state = StreamState::Lost { sentence: why.get().to_owned() };
                if let Some(front) = teller.upgrade() {
                    front.send(client, &FromAddon::StreamState { stream: number, state });
                }
            });
            let pipes = (front.data_pipes.as_str(), number);
            let opened = stream::open(&front.site, pipes, &clip, setup, lost);
            match opened {
                Ok(opened) => {
                    let tracks = opened.tracks().to_vec();
                    lock(&front.open).streams.insert((client, number), opened);
                    front.send(client, &FromAddon::Opened { stream: number, tracks });
                }
                Err((why, retry)) => {
                    tracing::info!("Clip {clip} did not open: {}", why.source());
                    let sentence = why.said();
                    let failed = FromAddon::StreamFailed { stream: number, sentence, retry };
                    front.send(client, &failed);
                }
            }
        });
    }

    fn open_view(&self, client: ClientId, open: u32, view: &str, section: &str) {
        if view != SETTINGS_VIEW {
            let (addon, view) = (self.site.place.words().addon, format!("{view:?}"));
            let sentence = t!("view.unknown", addon, view);
            return self.send(client, &FromAddon::ViewFailed { open, sentence });
        }
        match OpenView::open(section, format!("copy-view-{open}"), (self.pages)()) {
            Ok(view) => {
                lock(&self.open).views.insert((client, open), view);
                self.send(client, &FromAddon::ViewOpened { open });
            }
            Err(error) => {
                let sentence = t!("view.not_opened", error = error.to_string());
                self.send(client, &FromAddon::ViewFailed { open, sentence });
            }
        }
    }

    fn run_job(self: &Arc<Self>, (client, job): (ClientId, u64), task: Task, clip: String) {
        let stop = Arc::new(StopSignal::on(self.site.timing.clone()));
        lock(&self.open).jobs.insert((client, job), Arc::clone(&stop));
        let front = Arc::clone(self);
        let asked = CopyJob { client, job, task, clip, stop };
        // Here, on the pipe's thread: the places and the line go in the order asked.
        let Some(first) = self.admit(asked) else { return };
        spawn("copy-job", move || {
            let mut next = Some(first);
            while let Some(job) = next {
                front.work(&job);
                let held_place = job.task == Task::OnCopy(OnCopy::BringBack);
                next = if held_place { lock(&front.open).backs.leave() } else { None };
            }
        });
    }

    /// `asked` when it runs now (module doc, Bring backs of a selection): every job but a
    /// Bring back does; a Bring back of a clip whose video is here is done at once, and one
    /// beyond the places joins the line.
    fn admit(&self, asked: CopyJob) -> Option<CopyJob> {
        if asked.task != Task::OnCopy(OnCopy::BringBack) {
            return Some(asked);
        }
        if actions::is_here(&self.site, &asked.clip) {
            let done = FromAddon::Done {
                job: asked.job,
                outcome: Outcome::Nothing,
                sentence: None,
                copies: None,
            };
            self.end(&asked, &done);
            return None;
        }
        lock(&self.open).backs.enter(asked)
    }

    /// Runs `job` on this thread and answers its app.
    fn work(self: &Arc<Self>, job: &CopyJob) {
        let (client, number) = (job.client, job.job);
        self.send(client, &FromAddon::Started { job: number });
        // How far the job, or the step it is at, is: once per percent.
        let (front, last) = (Arc::clone(self), Arc::new(AtomicU64::new(u64::MAX)));
        let at: Arc<Mutex<Option<Step>>> = Arc::default();
        let (said, step_now) = (Arc::clone(&last), Arc::clone(&at));
        let told: Told = Arc::new(move |done, total| {
            let percent = done.saturating_mul(100).checked_div(total).unwrap_or(0);
            if said.swap(percent, Ordering::Relaxed) != percent {
                let (progress, step) = (Progress { done, total }, *lock(&step_now));
                front.send(client, &FromAddon::Progress { job: number, progress, step });
            }
        });
        let begin = |step: Step| {
            *lock(&at) = Some(step);
            last.store(u64::MAX, Ordering::Relaxed);
            let progress = Progress { done: 0, total: 0 };
            let step = Some(step);
            self.send(client, &FromAddon::Progress { job: number, progress, step });
        };
        let ended = match &job.task {
            Task::OnCopy(on_copy) => {
                actions::run(&self.site, *on_copy, &job.clip, (&job.stop, told.as_ref())).map(
                    |(outcome, sentence, changed)| {
                        (Finished { outcome, sentence, copies: None }, changed)
                    },
                )
            }
            Task::Own { action, choice } => {
                self.work_own(job, (&told, &begin), (action, choice.as_deref()))
            }
        };
        let answer = match ended {
            Ok((Finished { outcome, sentence, copies }, changed)) => {
                if let Some(changed) = changed
                    && let Some(notices) = self.notices.get()
                    && let Err(error) = notices.broadcast(&changed)
                {
                    tracing::warn!("The apps were not told of the change: {error}");
                }
                let sentence = sentence.map(|sentence| sentence.said());
                FromAddon::Done { job: number, outcome, sentence, copies }
            }
            Err(why) => FromAddon::Failed { job: number, sentence: why.said() },
        };
        self.end(job, &answer);
    }

    /// Runs one of the add-on's own actions (`super::own`).
    fn work_own(
        &self,
        job: &CopyJob,
        (told, step): (&Told, &dyn Fn(Step)),
        asked: (&str, Option<&str>),
    ) -> Ended {
        let words = self.site.place.words();
        let own = self.site.place.own().ok_or_else(|| not_offered(words))?;
        // A courtesy to a game that runs now, as for a Bring back.
        self.site.facts.threads.place_current();
        let entry = self.site.entry(&job.clip)?;
        let send = |clip| sends::send(&self.post, clip, &job.stop);
        let hands = Hands { site: &self.site, send: &send, stop: &job.stop, told, step };
        let finished = own.run(&hands, &entry, asked)?;
        let is_changed = finished.outcome != Outcome::Nothing;
        Ok((finished, is_changed.then(|| FromAddon::ClipChanged { clip: job.clip.clone() })))
    }

    /// `job` ended with `answer`.
    fn end(&self, job: &CopyJob, answer: &FromAddon) {
        lock(&self.open).jobs.remove(&(job.client, job.job));
        self.send(job.client, answer);
    }

    /// The app stops its job `job`: one in the line of the Bring backs ends here, a running
    /// one is told to stop and ends itself.
    fn cancel(&self, client: ClientId, job: u64) {
        let mut open = lock(&self.open);
        let waiting = open.backs.withdraw(|held| held.client == client && held.job == job);
        let running = open.jobs.get(&(client, job)).cloned();
        // What a stop ends may take a moment (`StopSignal::on_stop`): nobody waits for the lock.
        drop(open);
        let Some(waiting) = waiting else {
            if let Some(stop) = running {
                stop.stop();
            }
            return;
        };
        let sentence = actions::STOPPED.get().to_owned();
        self.end(&waiting, &FromAddon::Failed { job, sentence });
    }

    /// Closes every open stream and view and stops every job; the program ends next.
    pub(crate) fn close_all(&self) {
        let open = std::mem::take(&mut *lock(&self.open));
        open.jobs.values().for_each(|stop| stop.stop());
        open.streams.into_values().for_each(Opened::close);
        open.views.into_values().for_each(OpenView::close);
    }
}

/// Runs `work` on a thread of its own, below normal priority (module doc).
fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new().name(name.to_owned()).spawn(move || {
        if let Err(error) = crate::threads::lower_thread_priority() {
            tracing::debug!("A clip thread keeps normal priority: {error}");
        }
        work();
    });
    if let Err(error) = spawned {
        tracing::error!("A thread for the app's request did not start: {error}");
    }
}
