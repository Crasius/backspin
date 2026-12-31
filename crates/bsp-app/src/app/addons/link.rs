//! One add-on's control link: the thread that reaches the add-on, the handshake, and the board that
//! keeps what the add-on pushed, so the app's frame reads memory and never a pipe.
//!
//! - **Off the UI thread.** The link thread dials ([`Dial`]), sends [`ToStorage::Hello`] and then
//!   sleeps until the app wants it to dial again or to stop.
//! - **The handshake.** The add-on's answer arrives on the transport's reader thread
//!   ([`Board::take`]): a `Welcome` with this build's version and the storage's own id
//!   makes the link [`LinkState::Ready`]; anything else makes it [`LinkState::Refused`] and the
//!   connection is dropped. Before `Ready` the app sends nothing else.
//! - **What the add-on pushes** (status, slots, a job's progress and end, a stream's tracks and
//!   state, a changed clip) lands on the board under one short lock; the frame reads it. What came of
//!   an open clip goes straight to its reader (`super::stream`).
//! - **A menu's ask** ([`Board::ask`]): the board keeps the offers of the last ask, of every clip
//!   it named, and the clips whose offer has not come; an offer of an older ask, or of a clip the
//!   ask did not name, is dropped. So what a board keeps is bounded by the selection.
//! - **An upload's first and last moment.** The user's upload of a clip shows as queued from the
//!   job's start until the add-on's next slots ([`Board::queued`]), and a clip whose slot turns to
//!   `Done` is noted once ([`Board::uploaded`]) for the card's "Uploaded" moment; not on the first
//!   slots after a connection, which name clips that went up before the app looked.
//! - **A link that ends** fails its running jobs and streams with a sentence; the next request
//!   that needs it dials again ([`Link::redial`]).
//! - **A worker that needs the link** waits for its state ([`Link::settled`]): every change of the
//!   board notifies [`Shared::changed`], from the link thread and the transport's reader thread.
//! - Two transports behind [`Dial`]: the pipe (`super::dial`) and the in-memory add-on of the
//!   tests (`super::fake`).

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bsp_i18n::{Kept, kept, language};
use bsp_ipc::storage::VERSION;
use bsp_ipc::storage::message::action::{Action, UPLOAD_NOW};
use bsp_ipc::storage::message::slot::{MAX_SLOTS, Phase};
use bsp_ipc::storage::message::{
    ClipOffer, ClipSlot, FromStorage, Outcome, Progress, Status, StreamState, ToStorage, Track,
};
use bsp_media::held::{HeldMap, HeldStream};
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::Storage;

/// What a transport hands the link.
pub enum Incoming {
    Message(FromStorage),
    /// The connection ended; why, in words.
    Gone(Kept),
}

/// Where a transport delivers what it receives.
pub type Deliver = Box<dyn FnMut(Incoming) + Send>;

/// The sending end of a connection. Never waits.
pub trait Wire: Send {
    fn send(&self, message: &ToStorage) -> Result<(), String>;
}

/// Reaches an add-on; blocks, so only the link thread calls it.
pub trait Dial: Send + Sync {
    fn dial(&self, storage: &Storage, deliver: Deliver) -> Result<Box<dyn Wire>, Kept>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// Dialling, or waiting for the add-on's answer to `Hello`.
    Connecting,
    Ready,
    /// The add-on refused the session or answered with a contract or an id it may not.
    Refused(Kept),
    /// The connection ended or never came.
    Gone(Kept),
}

/// What the shell takes from a link ([`Board::notes`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Job `job` on `clip` ended: what it did and the toast's sentence, or why it failed.
    /// `slots` is [`Board::slots_seen`] at that moment.
    Finished {
        job: u64,
        clip: Option<String>,
        result: Result<(Outcome, Option<String>), Kept>,
        slots: u64,
    },
    /// The add-on changed `clip` on the disk.
    Changed(String),
}

/// A running job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub number: u64,
    pub clip: Option<String>,
    pub action: String,
    pub progress: Option<Progress>,
}

/// The answer to an `OpenStream`: the tracks, or the sentence and whether "Try again" helps.
pub type Opened = Result<Vec<Track>, (Kept, bool)>;

/// What the add-on pushed, and the requests waiting for it (module doc).
#[derive(Default)]
pub struct Board {
    pub state: Option<LinkState>,
    pub status: Option<Status>,
    pub slots: Vec<ClipSlot>,
    pub jobs: Vec<Job>,
    pub notes: Vec<Note>,
    /// Streams waiting for `Opened`, and the tracks of open ones.
    pub opening: Vec<(u32, Sender<Opened>)>,
    pub streams: Vec<(u32, Vec<HeldStream>)>,
    /// The number of the app's last `ClipActions` ask (`super::Addons::ask_offers`; module doc).
    pub ask: u64,
    /// The offers of the clips of the last ask, by clip: those that came for it, and those of
    /// an earlier ask for a clip it names again until its own come.
    pub actions: HashMap<String, Vec<Action>>,
    /// The clips of the last ask whose offer has not come yet.
    pub asked: HashSet<String>,
    /// `Watch` went out on this connection: the add-on pushes its slots.
    pub watching: bool,
    /// The language the add-on was told on this connection, by its tag.
    pub language: Option<&'static str>,
    /// Clips the user asked to upload whose slots have not come since (module doc).
    pub queued: Vec<String>,
    /// Clips whose slot turned to `Done` since the frame last took them (module doc).
    pub uploaded: Vec<String>,
    /// Slots came on this connection.
    slots_came: bool,
    /// How often slots came since the app started: what came after a job's end is told apart from
    /// what was there before (`super::moving`).
    pub slots_seen: u64,
}

impl Board {
    /// Takes what the transport delivered for the add-on `id`; whether the connection must go.
    fn take(&mut self, id: &str, incoming: Incoming) -> bool {
        let message = match incoming {
            Incoming::Message(message) => message,
            Incoming::Gone(reason) => {
                self.end(kept!("link.stopped", reason = &reason));
                return false;
            }
        };
        match message {
            FromStorage::Welcome { version, id: own } => {
                if version != VERSION {
                    return self.refuse(kept!("link.contract", contract = version));
                }
                if own != id {
                    return self.refuse(kept!("link.other_id", id = format!("{own:?}")));
                }
                self.state = Some(LinkState::Ready);
            }
            FromStorage::Refused { reason } => return self.refuse(reason.into()),
            FromStorage::Status(status) => self.status = Some(status),
            FromStorage::Slots(slots) => self.take_slots(slots),
            FromStorage::Progress { job, progress } => {
                if let Some(running) = self.jobs.iter_mut().find(|running| running.number == job) {
                    running.progress = Some(progress);
                }
            }
            FromStorage::Done { job, outcome, sentence } => {
                self.finish(job, Ok((outcome, sentence)));
            }
            FromStorage::Failed { job, sentence } => self.finish(job, Err(sentence.into())),
            FromStorage::Opened { stream, tracks } => self.answer(stream, Ok(tracks)),
            FromStorage::StreamFailed { stream, sentence, retry } => {
                self.answer(stream, Err((sentence.into(), retry)));
            }
            FromStorage::StreamState { stream, state: StreamState::Lost { sentence } } => {
                tracing::info!("add-on {id}: stream {stream} lost: {sentence}");
                let lost = self.streams.iter().filter(|(open, _)| *open == stream);
                for track in lost.flat_map(|(_, tracks)| tracks) {
                    track.lose(Some(&sentence));
                }
            }
            FromStorage::ClipChanged { clip } => self.notes.push(Note::Changed(clip)),
            FromStorage::CommandFailed { what, reason } => {
                tracing::warn!("add-on {id}: {what} failed: {reason}");
            }
            FromStorage::Actions { ask, offers } => self.offered(ask, offers),
            // A map goes to its track without the board (`LinkThread::connect`).
            FromStorage::Started { .. }
            | FromStorage::StreamState { .. }
            | FromStorage::Held { .. } => {}
        }
        true
    }

    /// The reader of track `track` of the open stream `stream`.
    fn reader(&self, stream: u32, track: u32) -> Option<HeldStream> {
        let (_, tracks) = self.streams.iter().find(|(open, _)| *open == stream)?;
        tracks.get(usize::try_from(track).ok()?).cloned()
    }

    /// The clips' slots as they are now; the ones that got done since the last are noted.
    fn take_slots(&mut self, mut slots: Vec<ClipSlot>) {
        slots.truncate(MAX_SLOTS);
        if self.slots_came {
            let done = |slot: &ClipSlot| slot.phase == Some(Phase::Done);
            let was_done = |clip: &str| self.slots.iter().any(|old| old.clip == clip && done(old));
            let fresh = slots.iter().filter(|slot| done(slot) && !was_done(&slot.clip));
            let fresh: Vec<String> = fresh.map(|slot| slot.clip.clone()).collect();
            self.uploaded.extend(fresh);
        }
        self.slots_came = true;
        self.slots_seen += 1;
        self.slots = slots;
        self.queued.clear();
    }

    /// The offers of ask `ask` (module doc, A menu's ask): only those of the last ask, of a clip
    /// it named, once.
    fn offered(&mut self, ask: u64, offers: Vec<ClipOffer>) {
        if ask != self.ask {
            return;
        }
        for offer in offers {
            if self.asked.remove(&offer.clip) {
                self.actions.insert(offer.clip, offer.actions);
            }
        }
    }

    fn refuse(&mut self, reason: Kept) -> bool {
        self.end(reason.clone());
        self.state = Some(LinkState::Refused(reason));
        false
    }

    /// Job `job` ended; only one the app runs is noted.
    fn finish(&mut self, job: u64, result: Result<(Outcome, Option<String>), Kept>) {
        if let Some(at) = self.jobs.iter().position(|running| running.number == job) {
            let ended = self.jobs.swap_remove(at);
            let clip = ended.clip;
            if result.is_err() && ended.action == UPLOAD_NOW {
                self.queued.retain(|queued| Some(queued) != clip.as_ref());
            }
            let slots = self.slots_seen;
            self.notes.push(Note::Finished { job, clip, result, slots });
        }
    }

    fn answer(&mut self, stream: u32, opened: Opened) {
        if let Some(at) = self.opening.iter().position(|(open, _)| *open == stream) {
            // The opener gave up waiting; the add-on closes the stream with the app's close.
            let _gave_up = self.opening.swap_remove(at).1.send(opened);
        }
    }

    /// Everything that depended on the connection fails with `sentence`.
    fn end(&mut self, sentence: Kept) {
        for job in std::mem::take(&mut self.jobs) {
            let result = Err(sentence.clone());
            let slots = self.slots_seen;
            let (job, clip) = (job.number, job.clip);
            self.notes.push(Note::Finished { job, clip, result, slots });
        }
        for (_, waiting) in self.opening.drain(..) {
            let _gave_up = waiting.send(Err((sentence.clone(), true)));
        }
        for (_, tracks) in self.streams.drain(..) {
            for track in &tracks {
                track.lose(None);
            }
        }
        self.state = Some(LinkState::Gone(sentence));
        // What it offered went with it; the one that comes next says its own.
        self.actions.clear();
        self.asked.clear();
        self.watching = false;
        self.slots.clear();
        self.queued.clear();
        self.slots_came = false;
    }
}

enum Control {
    Redial,
    /// Drop the connection: refused or gone.
    Drop,
    /// The link closes.
    Stop,
}

/// The board and what a waiting worker wakes on (module doc).
#[derive(Default)]
struct Shared {
    board: Mutex<Board>,
    /// The link thread or the reader thread changed the board.
    changed: Condvar,
}

impl Shared {
    fn board(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end(&self, sentence: Kept) {
        self.board().end(sentence);
        self.changed.notify_all();
    }
}

/// How long a wait for something due at `due` on `clock` may last before it looks at the clock
/// again; `None` once it is due. Only the clock ends such a wait, never the system's timer.
pub(super) fn time_left(clock: &dyn Clock, due: Timestamp) -> Option<Duration> {
    let hns = u64::try_from(due.since(clock.now()).as_hns()).ok().filter(|hns| *hns > 0)?;
    Some(Duration::from_nanos(hns.saturating_mul(100)))
}

/// The UI's side of one link (module doc).
pub struct Link {
    pub storage: Storage,
    shared: Arc<Shared>,
    wire: Arc<Mutex<Option<Box<dyn Wire>>>>,
    control: Sender<Control>,
}

impl Link {
    /// Starts the link thread for `storage`; `wake` asks the app for a frame.
    pub fn start(storage: Storage, dial: Arc<dyn Dial>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let shared = Arc::new(Shared::default());
        let wire: Arc<Mutex<Option<Box<dyn Wire>>>> = Arc::new(Mutex::new(None));
        let (control, controls) = mpsc::channel();
        let job = LinkThread {
            storage: storage.clone(),
            dial,
            wake,
            shared: Arc::clone(&shared),
            wire: Arc::clone(&wire),
            control: control.clone(),
        };
        let name = format!("storage-link-{}", storage.id);
        let thread = std::thread::Builder::new().name(name).spawn(move || job.run(&controls));
        // The thread ends by itself once the link closes; nothing joins it.
        if let Err(error) = thread {
            shared.board().state =
                Some(LinkState::Gone(kept!("link.no_thread", error = error.to_string())));
        }
        Self { storage, shared, wire, control }
    }

    pub fn board(&self) -> MutexGuard<'_, Board> {
        self.shared.board()
    }

    pub fn state(&self) -> LinkState {
        self.board().state.clone().unwrap_or(LinkState::Connecting)
    }

    /// Blocks until the link is no longer connecting (module doc), at most `limit` on `clock`:
    /// its state then, [`LinkState::Connecting`] when the limit passed.
    pub fn settled(&self, clock: &dyn Clock, limit: TimeSpan) -> LinkState {
        let due = clock.now() + limit;
        let mut board = self.board();
        loop {
            match &board.state {
                None | Some(LinkState::Connecting) => {}
                Some(state) => return state.clone(),
            }
            let Some(left) = time_left(clock, due) else { return LinkState::Connecting };
            let woken = self.shared.changed.wait_timeout(board, left);
            board = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Sends `message` once the link is ready; else the sentence why not.
    pub fn send(&self, message: &ToStorage) -> Result<(), Kept> {
        let name = &self.storage.name;
        match self.state() {
            LinkState::Ready => {}
            LinkState::Connecting => return Err(kept!("link.starting", name = name)),
            LinkState::Refused(why) | LinkState::Gone(why) => {
                return Err(kept!("link.not_running_why", name = name, why = &why));
            }
        }
        let wire = self.wire.lock().unwrap_or_else(PoisonError::into_inner);
        let wire = wire.as_ref().ok_or_else(|| kept!("link.not_running", name = name))?;
        wire.send(message).map_err(|error| kept!("link.not_taken", name = name, error = error))
    }

    /// Dials again when the connection is gone (not when the add-on refused).
    pub fn redial(&self) {
        let mut board = self.board();
        if matches!(board.state, Some(LinkState::Gone(_))) {
            board.state = Some(LinkState::Connecting);
            drop(board);
            // The thread is gone only when the link closes.
            let _closing = self.control.send(Control::Redial);
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _gone = self.control.send(Control::Stop);
    }
}

struct LinkThread {
    storage: Storage,
    dial: Arc<dyn Dial>,
    wake: Arc<dyn Fn() + Send + Sync>,
    shared: Arc<Shared>,
    wire: Arc<Mutex<Option<Box<dyn Wire>>>>,
    control: Sender<Control>,
}

impl LinkThread {
    fn run(self, controls: &Receiver<Control>) {
        loop {
            self.connect();
            (self.wake)();
            let next = controls.recv().unwrap_or(Control::Stop);
            let wire = self.wire.lock().unwrap_or_else(PoisonError::into_inner).take();
            match next {
                Control::Stop => return,
                Control::Drop => {
                    drop(wire);
                    // Refused: stay down until the link closes or is asked to dial again.
                    match controls.recv() {
                        Ok(Control::Redial) => {}
                        _ => return,
                    }
                }
                Control::Redial => {}
            }
        }
    }

    fn connect(&self) {
        self.shared.board().state = Some(LinkState::Connecting);
        let (shared, wake, control) =
            (Arc::clone(&self.shared), Arc::clone(&self.wake), self.control.clone());
        let id = self.storage.id.to_string();
        let deliver: Deliver = Box::new(move |incoming| {
            if let Incoming::Message(FromStorage::Held { stream, track, map }) = &incoming {
                // For the reader alone, who wakes the app when the timeline shows another part.
                let reader = shared.board().reader(*stream, *track);
                if let Some((reader, map)) = reader.zip(HeldMap::decode(map)) {
                    reader.came(map);
                }
                return;
            }
            let mut board = shared.board();
            if !board.take(&id, incoming) {
                // Before a waiter sees the end: its redial comes after this drop.
                let _closing = control.send(Control::Drop);
            }
            drop(board);
            shared.changed.notify_all();
            wake();
        });
        match self.dial.dial(&self.storage, deliver) {
            Ok(wire) => {
                let language = language().tag;
                let hello = ToStorage::Hello {
                    version: VERSION,
                    base_version: env!("CARGO_PKG_VERSION").to_owned(),
                    language: Some(language.to_owned()),
                };
                // Noted before `Hello` goes: once the answer is here, a frame tells the language
                // again when none stands on the board.
                self.shared.board().language = Some(language);
                // Held before `Hello` goes, so the answer finds the wire in place.
                let mut held = self.wire.lock().unwrap_or_else(PoisonError::into_inner);
                let sent = wire.send(&hello);
                *held = Some(wire);
                drop(held);
                if let Err(error) = sent {
                    self.shared.end(kept!("link.no_hello", error = error));
                }
            }
            Err(error) => self.shared.end(error),
        }
    }
}
