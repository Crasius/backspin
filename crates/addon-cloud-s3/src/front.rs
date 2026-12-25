//! The front: every message of the app on the add-on's pipe arrives here, on the pipe's dispatch
//! thread, and goes where it is served.
//!
//! | Messages | Served by |
//! |---|---|
//! | `OpenStream`, `CloseStream` | a thread per open (`crate::clip::stream`), the kit's pipes |
//! | `OpenView`, `CloseView` | the kit's view thread with the settings page (`crate::ui`) |
//! | `ClipActions` | a thread per ask, for all its clips (`crate::clip::actions`, `offered`) |
//! | `Invoke` of an action on a clip's copy (a fetch and a Bring back say how far they are with `Progress`), `Cancel` | a thread per job (`crate::clip::actions`); a Bring back beyond the places waits its turn (`crate::places`) |
//! | everything else: `Hello`, the status, pause and resume, `Shutdown`, the upload's actions | the control thread's mailbox (`crate::upload`) |
//!
//! The dispatch thread never waits for the bucket or the disk: an open, a menu's actions and a
//! job each run on a thread of their own and answer the app themselves. An app that goes away
//! takes its streams with it (their pipes close) and its views, which end when the pipe tells that
//! the app left.
//!
//! **Bring backs of a selection** (`crate::clip::actions`, A selection). The pipe's thread first
//! asks whether the clip's video is here (a look at one file): then the job is done at once,
//! with nothing to say. Else the job takes one of the places (`crate::places`) and runs on a
//! thread of its own, or joins the line without one, in the order the app asked; a job that
//! ends runs the next one of the line on its own thread. `Cancel` for a job in the line takes it out and ends it with the sentence of a
//! stopped download.
//!
//! **The menu of a selection** is one ask for every selected clip
//! (`bsp_addon::message::action`, One ask per menu), answered on one thread: the settings read
//! once, each clip the last library read listed, its video here or only on its copy, read from
//! its own sidecar without a scan, the others found with one scan for them all
//! (`crate::clip::Site`), and the answer sent in as few messages as fit the pipe
//! (`bsp_addon_kit::menu`). So the answers, Bring back among them, come at once whatever the
//! size of the selection and of the library.
//!
//! [`Facts`] is what the control thread keeps for the front: the recorder's word on games, the
//! placement of the fetch threads, the video paths of the last library read (of the clips here
//! and of those only on a copy) and what the settings page shows.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use bsp_addon::message::{FromAddon, Outcome, Progress, StreamState, ToAddon};
use bsp_addon_kit::threads::NetworkThreads;
use bsp_addon_kit::view::OpenView;
use bsp_cloud::KeyStore;
use bsp_cloud::source::StreamSetup;
use bsp_cloud::wait::{StopSignal, Timing};
use bsp_i18n::t;
use bsp_ipc::{AddonPipe, ClientId, FromClient, PipeSender};
use bsp_model::ids::ClipId;
use bsp_model::time::Clock;
use bsp_store::AppPaths;

use crate::addon::{self, Asked, OnCopy, SETTINGS_VIEW};
use crate::clip::stream::Opened;
use crate::clip::{Site, actions, stream};
use crate::mailbox::{Mail, Post};
use crate::places::Places;
use crate::ui;

/// What the control thread keeps for the front (module doc).
#[derive(Default)]
pub(crate) struct Facts {
    no_game: AtomicBool,
    /// Where the fetch threads run (PL-07).
    pub(crate) threads: NetworkThreads,
    clips: Mutex<HashMap<ClipId, PathBuf>>,
    /// What the settings page shows.
    pub(crate) page: Mutex<ui::Model>,
}

impl Facts {
    /// The recorder is there and last said that no game runs.
    pub(crate) fn no_game(&self) -> bool {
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
    /// scan it cost without one (`bsp_addon_kit::library::entries`).
    pub(crate) fn learn(&self, clip: Option<&String>, video: Option<String>) {
        if let (Some(Ok(clip)), Some(video)) = (clip.map(|clip| clip.parse()), video) {
            lock(&self.clips).insert(clip, video.into());
        }
    }

    pub(crate) fn page(&self) -> MutexGuard<'_, ui::Model> {
        lock(&self.page)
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

/// An action on a clip's copy an app asked for, under the app's job number.
struct CopyJob {
    client: ClientId,
    job: u64,
    on_copy: OnCopy,
    clip: String,
    stop: Arc<StopSignal>,
}

/// The front (module doc).
pub(crate) struct Front {
    site: Arc<Site>,
    /// The add-on id the data pipes are named by.
    data_pipes: String,
    post: Post,
    notices: OnceLock<PipeSender<AddonPipe>>,
    open: Mutex<Open>,
}

impl Front {
    pub(crate) fn new(
        paths: &AppPaths,
        (clock, timing): (&Arc<dyn Clock>, Timing),
        keys: &KeyStore,
        data_pipes: String,
        post: Post,
    ) -> Self {
        let facts = Arc::new(Facts::default());
        let site = Site::new(paths.clone(), (Arc::clone(clock), timing), keys.clone(), facts);
        Self {
            site: Arc::new(site),
            data_pipes,
            post,
            notices: OnceLock::new(),
            open: Mutex::new(Open::default()),
        }
    }

    /// The pipe's sending side, once the server runs.
    pub(crate) fn connect(&self, notices: PipeSender<AddonPipe>) {
        let _set_once = self.notices.set(notices);
    }

    pub(crate) fn facts(&self) -> Arc<Facts> {
        Arc::clone(&self.site.facts)
    }

    fn send(&self, client: ClientId, message: &FromAddon) {
        if let Some(notices) = self.notices.get()
            && let Err(error) = notices.send(client, message)
        {
            tracing::debug!("No answer to {client}: {error}");
        }
    }

    /// Has every open view drawn again (`bsp_addon_kit::language`).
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
        bsp_addon_kit::language::heard(&command);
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
            ToAddon::ClipActions { ask, clips, video, .. } => {
                self.site.facts.learn(clips.first(), video);
                let front = Arc::clone(self);
                spawn("cloud-s3-menu", move || {
                    let offers = actions::offered(&front.site, &clips);
                    for answer in bsp_addon_kit::menu::answers(ask, offers) {
                        front.send(client, &answer);
                    }
                });
            }
            ToAddon::Invoke { job, action, clip, choice } => {
                if let Ok(Asked::OnCopy(on_copy, _)) = addon::asked(&action, clip.as_deref()) {
                    self.run_job(client, job, on_copy, clip.unwrap_or_default());
                } else {
                    let command = ToAddon::Invoke { job, action, clip, choice };
                    self.post.send(Mail::Command { client, command });
                }
            }
            ToAddon::Cancel { job } => self.cancel(client, job),
            command => self.post.send(Mail::Command { client, command }),
        }
    }

    fn open_stream(self: &Arc<Self>, client: ClientId, (number, near): (u32, bool), clip: String) {
        let front = Arc::clone(self);
        spawn("cloud-s3-open", move || {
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
            let sentence = t!("view.unknown", view = format!("{view:?}"));
            return self.send(client, &FromAddon::ViewFailed { open, sentence });
        }
        let draw = ui::page(self.facts(), self.post.clone());
        match OpenView::open(section, format!("cloud-s3-view-{open}"), draw) {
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

    fn run_job(self: &Arc<Self>, client: ClientId, job: u64, on_copy: OnCopy, clip: String) {
        let stop = Arc::new(StopSignal::on(self.site.timing.clone()));
        lock(&self.open).jobs.insert((client, job), Arc::clone(&stop));
        let front = Arc::clone(self);
        let asked = CopyJob { client, job, on_copy, clip, stop };
        // Here, on the pipe's thread: the places and the line go in the order asked.
        let Some(first) = self.admit(asked) else { return };
        spawn("cloud-s3-job", move || {
            let mut next = Some(first);
            while let Some(job) = next {
                front.work(&job);
                let held_place = job.on_copy == OnCopy::BringBack;
                next = if held_place { lock(&front.open).backs.leave() } else { None };
            }
        });
    }

    /// `asked` when it runs now (module doc, Bring backs of a selection): every job but a
    /// Bring back does; a Bring back of a clip whose video is here is done at once, and one
    /// beyond the places joins the line.
    fn admit(&self, asked: CopyJob) -> Option<CopyJob> {
        if asked.on_copy != OnCopy::BringBack {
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
    fn work(&self, job: &CopyJob) {
        let (client, number) = (job.client, job.job);
        self.send(client, &FromAddon::Started { job: number });
        // How far a fetch or a Bring back is, once per percent.
        let last = std::cell::Cell::new(u64::MAX);
        let told = |done: u64, total: u64| {
            let percent = done.saturating_mul(100).checked_div(total).unwrap_or(0);
            if last.replace(percent) != percent {
                let progress = Progress { done, total };
                self.send(client, &FromAddon::Progress { job: number, progress, step: None });
            }
        };
        let answer = match actions::run(&self.site, job.on_copy, &job.clip, (&job.stop, &told)) {
            Ok((outcome, sentence, changed)) => {
                if let Some(changed) = changed
                    && let Some(notices) = self.notices.get()
                    && let Err(error) = notices.broadcast(&changed)
                {
                    tracing::warn!("The apps were not told of the change: {error}");
                }
                let sentence = sentence.map(|sentence| sentence.said());
                FromAddon::Done { job: number, outcome, sentence, copies: None }
            }
            Err(why) => FromAddon::Failed { job: number, sentence: why.said() },
        };
        self.end(job, &answer);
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
        let Some(waiting) = waiting else {
            if let Some(stop) = open.jobs.get(&(client, job)) {
                stop.stop();
            }
            return;
        };
        drop(open);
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
        if let Err(error) = bsp_addon_kit::threads::lower_thread_priority() {
            tracing::debug!("A clip thread keeps normal priority: {error}");
        }
        work();
    });
    if let Err(error) = spawned {
        tracing::error!("A thread for the app's request did not start: {error}");
    }
}
