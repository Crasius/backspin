//! The front: every message of the app on the storage's pipe arrives here, on the pipe's dispatch
//! thread, and goes where it is served.
//!
//! | Messages | Served by |
//! |---|---|
//! | `OpenStream`, `ReadStream`, `CloseStream` | a thread per open, which then tells the app what came (`super::clip::stream`) |
//! | `ClipActions` | a thread per ask, for all its clips (`super::clip::actions`, `offered`) |
//! | `Invoke` of an action on a clip's copy (a fetch and a Bring back say how far they are with `Progress`), `Cancel` | a thread per job (`super::clip::actions`); a Bring back beyond the places waits its turn (`places`) |
//! | everything else: `Hello`, the status, pause and resume, the move's actions | the control thread's mailbox (`super::control`) |
//!
//! The dispatch thread never waits for the place or the disk: an open, a menu's actions and a
//! job each run on a thread of their own and answer the app themselves. An app that goes away
//! takes its streams with it.
//!
//! **Bring backs of a selection** (`super::clip::actions`, A selection). The pipe's thread first
//! asks whether the clip's video is here (a look at one file): then the job is done at once,
//! with nothing to say. Else the job takes one of the places (`places`) and runs on a
//! thread of its own, or joins the line without one, in the order the app asked; a job that
//! ends runs the next one of the line on its own thread. `Cancel` for a job in the line takes it out and ends it with the sentence of a
//! stopped download.
//!
//! **The menu of a selection** is one ask for every selected clip
//! (`bsp_ipc::storage::message::action`, One ask per menu), answered on one thread: the settings read
//! once, each clip the last library read listed, its video here or only on its copy, read from
//! its own sidecar without a scan, the others found with one scan for them all
//! (`super::clip::Site`), and the answer sent in as few messages as fit the pipe
//! (`crate::menu`). So the answers, Bring back among them, come at once whatever the
//! size of the selection and of the library.
//!
//! [`Facts`] is what the control thread keeps for the front: the recorder's word on games, the
//! placement of the fetch threads, the video paths of the last library read (of the clips here
//! and of those only on a copy) and the clips being copied.

pub mod asked;
mod places;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use bsp_cloud::source::StreamSetup;
use bsp_cloud::transfer::Lanes;
use bsp_cloud::wait::StopSignal;
use bsp_ipc::storage::message::{FromStorage, Outcome, Progress, StreamState, ToStorage};
use bsp_ipc::{ClientId, FromClient, PipeSender, StoragePipe};
use bsp_model::ids::ClipId;

use self::asked::{Asked, OnCopy, asked};
use self::places::Places;
use super::Shows;
use super::clip::stream::Opened;
use super::clip::{Site, actions, stream};
use super::hands::Told;
use super::mailbox::{Mail, Post};
use crate::claims::Claims;
use crate::export::InFront;
use crate::threads::NetworkThreads;

/// What the control thread keeps for the front (module doc).
#[derive(Default)]
pub struct Facts {
    no_game: AtomicBool,
    /// Where the fetch threads run (PL-07).
    pub(crate) threads: NetworkThreads,
    /// Whether a game is in front; the recorder's link keeps it.
    pub(crate) in_front: Arc<InFront>,
    /// The clips somebody works at, and who does.
    pub(crate) claims: Arc<Claims>,
    clips: Mutex<HashMap<ClipId, PathBuf>>,
    copying: Mutex<Vec<ClipId>>,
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

    /// `cap` lanes for clips. The threads on them run below normal priority, and while a game runs on the
    /// recorder's processors (PL-07).
    pub(crate) fn lanes(self: &Arc<Self>, cap: usize) -> Lanes {
        let facts = Arc::clone(self);
        Lanes::new(cap).entering(move || facts.threads.place_current())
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

    /// The clips being copied to the place.
    pub(crate) fn copying(&self) -> Vec<ClipId> {
        lock(&self.copying).clone()
    }

    pub(crate) fn set_copying(&self, clips: Vec<ClipId>) {
        *lock(&self.copying) = clips;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What is open for the apps, by client and the app's number.
#[derive(Default)]
struct Open {
    streams: HashMap<(ClientId, u32), Opened>,
    jobs: HashMap<(ClientId, u64), Arc<Stopping>>,
    /// The Bring backs that run and those that wait (module doc).
    backs: Places<CopyJob>,
}

/// An action on a clip an app asked for, under the app's job number.
struct CopyJob {
    client: ClientId,
    job: u64,
    task: OnCopy,
    clip: String,
    stop: Arc<Stopping>,
}

/// The end of a job before its time.
struct Stopping {
    signal: StopSignal,
    /// The user stopped it, not the program's end: what a Bring back has so far goes.
    is_given_up: AtomicBool,
}

/// The front (module doc).
pub(super) struct Front<M> {
    site: Arc<Site>,
    post: Post<M>,
    shows: Arc<dyn Shows>,
    notices: OnceLock<PipeSender<StoragePipe>>,
    open: Mutex<Open>,
}

impl<M: Send + 'static> Front<M> {
    pub(super) fn new(site: Arc<Site>, post: Post<M>, shows: Arc<dyn Shows>) -> Self {
        let (notices, open) = (OnceLock::new(), Mutex::new(Open::default()));
        Self { site, post, shows, notices, open }
    }

    /// The pipe's sending side, once the server runs.
    pub(crate) fn connect(&self, notices: PipeSender<StoragePipe>) {
        let _set_once = self.notices.set(notices);
    }

    fn send(&self, client: ClientId, message: &FromStorage) {
        if let Some(notices) = self.notices.get()
            && let Err(error) = notices.send(client, message)
        {
            tracing::debug!("No answer to {client}: {error}");
        }
    }

    /// What the pipe hands over from `client`: a message, or that it left.
    pub(crate) fn hear(self: &Arc<Self>, client: ClientId, heard: FromClient<ToStorage>) {
        match heard {
            FromClient::Command(command) => self.on(client, command),
            FromClient::Gone => self.post.send(Mail::Gone { client }),
        }
    }

    /// One message of `client` (module doc).
    fn on(self: &Arc<Self>, client: ClientId, command: ToStorage) {
        crate::language::heard(&command);
        match command {
            ToStorage::OpenStream { stream, clip, near } => {
                self.open_stream(client, (stream, near), clip);
            }
            ToStorage::ReadStream { stream, want, .. } => {
                if let Some(opened) = lock(&self.open).streams.get(&(client, stream)) {
                    opened.want(want);
                }
            }
            ToStorage::CloseStream { stream } => {
                let opened = lock(&self.open).streams.remove(&(client, stream));
                if let Some(opened) = opened {
                    opened.close();
                }
            }
            ToStorage::ClipActions { ask, clips, video } => {
                self.site.facts.learn(clips.first(), video);
                let front = Arc::clone(self);
                spawn("copy-menu", move || {
                    let offers = actions::offered(&front.site, &clips);
                    for answer in crate::menu::answers(ask, offers) {
                        front.send(client, &answer);
                    }
                });
            }
            ToStorage::Invoke { job, action, clip } => {
                let asked = asked(self.site.place.words(), &action, clip.as_deref());
                match (asked, clip) {
                    (Ok(Asked::OnCopy(on_copy, _)), Some(clip)) => {
                        self.run_job((client, job), on_copy, clip);
                    }
                    (_, clip) => {
                        let command = ToStorage::Invoke { job, action, clip };
                        self.post.send(Mail::Command { client, command });
                    }
                }
            }
            ToStorage::Cancel { job } => self.cancel(client, job),
            command => self.post.send(Mail::Command { client, command }),
        }
    }

    fn open_stream(self: &Arc<Self>, client: ClientId, (number, near): (u32, bool), clip: String) {
        let front = Arc::clone(self);
        spawn("copy-open", move || {
            // A preview's stream fetches near what it reads, never the clip whole.
            let setup = if near { StreamSetup::near() } else { StreamSetup::default() };
            let opened = match stream::open(&front.site, &clip, setup) {
                Ok(opened) => opened,
                Err((why, retry)) => {
                    tracing::info!("Clip {clip} did not open: {}", why.source());
                    let sentence = why.said();
                    let failed = FromStorage::StreamFailed { stream: number, sentence, retry };
                    return front.send(client, &failed);
                }
            };
            let (tracks, tell) = (opened.tracks(), opened.teller());
            lock(&front.open).streams.insert((client, number), opened);
            front.send(client, &FromStorage::Opened { stream: number, tracks });
            let ended = tell(&|map| {
                front.send(client, &FromStorage::Held { stream: number, track: 0, map });
            });
            if let Some(why) = ended {
                let why = front.site.place.words().ended(why);
                tracing::info!("Stream {number} ended: {}", why.source());
                let state = StreamState::Lost { sentence: why.said() };
                front.send(client, &FromStorage::StreamState { stream: number, state });
            }
        });
    }

    fn run_job(self: &Arc<Self>, (client, job): (ClientId, u64), task: OnCopy, clip: String) {
        let signal = StopSignal::on(self.site.timing.clone());
        let stop = Arc::new(Stopping { signal, is_given_up: AtomicBool::new(false) });
        lock(&self.open).jobs.insert((client, job), Arc::clone(&stop));
        let front = Arc::clone(self);
        let asked = CopyJob { client, job, task, clip, stop };
        // Here, on the pipe's thread: the places and the line go in the order asked.
        let Some(first) = self.admit(asked) else { return };
        spawn("copy-job", move || {
            let mut next = Some(first);
            while let Some(job) = next {
                front.work(&job);
                let held_place = job.task == OnCopy::BringBack;
                next = if held_place { lock(&front.open).backs.leave() } else { None };
            }
        });
    }

    /// `asked` when it runs now (module doc, Bring backs of a selection): every job but a
    /// Bring back does; a Bring back of a clip whose video is here is done at once, and one
    /// beyond the places joins the line.
    fn admit(&self, asked: CopyJob) -> Option<CopyJob> {
        if asked.task != OnCopy::BringBack {
            return Some(asked);
        }
        if actions::is_here(&self.site, &asked.clip) {
            let done =
                FromStorage::Done { job: asked.job, outcome: Outcome::Nothing, sentence: None };
            self.end(&asked, &done);
            return None;
        }
        lock(&self.open).backs.enter(asked)
    }

    /// Runs `job` on this thread and answers its app.
    fn work(self: &Arc<Self>, job: &CopyJob) {
        let (client, number) = (job.client, job.job);
        self.send(client, &FromStorage::Started { job: number });
        // How far it is, once per percent.
        let (front, last) = (Arc::clone(self), AtomicU64::new(u64::MAX));
        let told: Told = Arc::new(move |done, total| {
            let percent = done.saturating_mul(100).checked_div(total).unwrap_or(0);
            if last.swap(percent, Ordering::Relaxed) != percent {
                let progress = Progress { done, total };
                front.send(client, &FromStorage::Progress { job: number, progress });
            }
        });
        let ended =
            actions::run(&self.site, job.task, &job.clip, (&job.stop.signal, told.as_ref()));
        if ended.is_err() && job.stop.is_given_up.load(Ordering::Relaxed) {
            self.site.forget_download(&job.clip);
        }
        let answer = match ended {
            Ok((outcome, sentence, changed)) => {
                if let Some(changed) = changed {
                    if let FromStorage::ClipChanged { clip } = &changed {
                        self.shows.clip_changed(clip);
                    }
                    if let Some(notices) = self.notices.get()
                        && let Err(error) = notices.broadcast(&changed)
                    {
                        tracing::warn!("The apps were not told of the change: {error}");
                    }
                }
                let sentence = sentence.map(|sentence| sentence.said());
                FromStorage::Done { job: number, outcome, sentence }
            }
            Err(why) => FromStorage::Failed { job: number, sentence: why.said() },
        };
        self.end(job, &answer);
    }

    /// `job` ended with `answer`.
    fn end(&self, job: &CopyJob, answer: &FromStorage) {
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
            if let Some(own) = running {
                own.is_given_up.store(true, Ordering::Relaxed);
                own.signal.stop();
            }
            return;
        };
        let sentence = actions::STOPPED.get().to_owned();
        self.end(&waiting, &FromStorage::Failed { job, sentence });
    }

    /// Closes every open stream and stops every job; the storage ends next.
    pub(crate) fn close_all(&self) {
        let open = std::mem::take(&mut *lock(&self.open));
        open.jobs.values().for_each(|own| own.signal.stop());
        open.streams.into_values().for_each(Opened::close);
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
