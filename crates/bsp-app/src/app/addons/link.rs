//! One add-on's control link: the thread that reaches the add-on, the handshake, and the board that
//! keeps what the add-on pushed, so the app's frame reads memory and never a pipe.
//!
//! - **Off the UI thread** (requirement c). The link thread dials ([`Dial`]): the pipe, and when
//!   no add-on serves it, the add-on's program started and the pipe tried again. It sends
//!   [`ToAddon::Hello`] and then sleeps until the app wants it to dial again or to stop.
//! - **The handshake.** The add-on's answer arrives on the transport's reader thread
//!   ([`Board::take`]): a `Welcome` with a contract this build speaks and the add-on's own id
//!   makes the link [`LinkState::Ready`]; anything else makes it [`LinkState::Refused`] and the
//!   connection is dropped. Before `Ready` the app sends nothing else.
//! - **What the add-on pushes** (status, slots, a job's progress and end, a stream's tracks and
//!   state, a changed clip) lands on the board under one short lock; the frame reads it.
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

use bsp_addon::manifest::Manifest;
use bsp_addon::message::action::{Action, UPLOAD_NOW};
use bsp_addon::message::slot::{MAX_LINKS, MAX_MATCHES, MAX_SLOTS, Match, Phase};
use bsp_addon::message::{
    ClipOffer, ClipSlot, FromAddon, Links, Outcome, Progress, Status, Step, StreamState, ToAddon,
    Track,
};
use bsp_i18n::{Kept, kept, language};
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::stream::PipeStream;

/// An add-on as the app runs it: from an accepted manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Addon {
    pub id: String,
    /// Its manifest, for its name in the language in use.
    pub manifest: Arc<Manifest>,
    /// Its program, inside its package folder.
    pub exe: Option<std::path::PathBuf>,
}

impl Addon {
    /// Its name in the language in use.
    pub fn name(&self) -> &str {
        self.manifest.name_in(language().tag)
    }
}

/// What a transport hands the link.
pub enum Incoming {
    Message(FromAddon),
    /// The connection ended; why, in words.
    Gone(Kept),
}

/// Where a transport delivers what it receives.
pub type Deliver = Box<dyn FnMut(Incoming) + Send>;

/// The sending end of a connection. Never waits.
pub trait Wire: Send {
    fn send(&self, message: &ToAddon) -> Result<(), String>;
}

/// Reaches an add-on; blocks, so only the link thread calls it.
pub trait Dial: Send + Sync {
    fn dial(&self, addon: &Addon, deliver: Deliver) -> Result<Box<dyn Wire>, Kept>;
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
    /// `copies` is text it made for the user, which goes on the clipboard; `slots` is
    /// [`Board::slots_seen`] at that moment.
    Finished {
        job: u64,
        clip: Option<String>,
        result: Result<(Outcome, Option<String>), Kept>,
        copies: Option<String>,
        slots: u64,
    },
    /// The add-on changed `clip` on the disk.
    Changed(String),
    /// Open view `open` failed or the add-on ended under it.
    ViewFailed { open: u32, sentence: Kept },
    /// Sheet `open` closed itself: `done`, or cancelled.
    ViewResult { open: u32, done: bool },
}

/// A running job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub number: u64,
    pub clip: Option<String>,
    pub action: String,
    pub progress: Option<Progress>,
    /// The step `progress` counts, of a job in steps.
    pub step: Option<Step>,
}

/// The answer to an `OpenStream`: the tracks, or the sentence and whether "Try again" helps.
pub type Opened = Result<Vec<Track>, (Kept, bool)>;

/// What the add-on pushed, and the requests waiting for it (module doc).
#[derive(Default)]
pub struct Board {
    pub state: Option<LinkState>,
    pub status: Option<Status>,
    pub slots: Vec<ClipSlot>,
    /// The matches the add-on knows, and how often it told them.
    pub matches: Vec<Match>,
    pub matches_seen: u64,
    /// The add-on makes public links now.
    pub can_share: bool,
    /// The clips with a public link, each with whether that is blocked.
    pub links: HashMap<String, bool>,
    pub jobs: Vec<Job>,
    pub notes: Vec<Note>,
    /// Streams waiting for `Opened`, and the tracks of open ones.
    pub opening: Vec<(u32, Sender<Opened>)>,
    pub streams: Vec<(u32, Vec<PipeStream>)>,
    /// Open views, to fail when the add-on ends.
    pub views: Vec<u32>,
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
            FromAddon::Welcome { contract, manifest } => {
                if !bsp_addon::speaks(contract) {
                    return self.refuse(kept!("link.contract", contract));
                }
                if manifest.id != id {
                    return self.refuse(kept!("link.other_id", id = format!("{:?}", manifest.id)));
                }
                self.state = Some(LinkState::Ready);
            }
            FromAddon::Refused { reason } => return self.refuse(reason.into()),
            FromAddon::Status(status) => self.status = Some(status),
            FromAddon::Slots(slots) => self.take_slots(slots),
            FromAddon::Matches(mut matches) => {
                matches.truncate(MAX_MATCHES);
                self.matches = matches;
                self.matches_seen += 1;
            }
            FromAddon::Links(Links { can_share, mut clips }) => {
                clips.truncate(MAX_LINKS);
                self.can_share = can_share;
                self.links = clips.into_iter().map(|link| (link.clip, link.blocked)).collect();
            }
            FromAddon::Progress { job, progress, step } => {
                if let Some(running) = self.jobs.iter_mut().find(|running| running.number == job) {
                    (running.progress, running.step) = (Some(progress), step);
                }
            }
            FromAddon::Done { job, outcome, sentence, copies } => {
                self.finish(job, Ok((outcome, sentence)), copies);
            }
            FromAddon::Failed { job, sentence } => self.finish(job, Err(sentence.into()), None),
            FromAddon::ViewFailed { open, sentence } => {
                self.views.retain(|view| *view != open);
                self.notes.push(Note::ViewFailed { open, sentence: sentence.into() });
            }
            FromAddon::Opened { stream, tracks } => self.answer(stream, Ok(tracks)),
            FromAddon::StreamFailed { stream, sentence, retry } => {
                self.answer(stream, Err((sentence.into(), retry)));
            }
            FromAddon::StreamState { stream, state: StreamState::Lost { sentence } } => {
                tracing::info!("add-on {id}: stream {stream} lost: {sentence}");
                let lost = self.streams.iter().filter(|(open, _)| *open == stream);
                for track in lost.flat_map(|(_, tracks)| tracks) {
                    track.lose(Some(&sentence));
                }
            }
            FromAddon::ClipChanged { clip } => self.notes.push(Note::Changed(clip)),
            FromAddon::CommandFailed { what, reason } => {
                tracing::warn!("add-on {id}: {what} failed: {reason}");
            }
            FromAddon::Actions { ask, offers } => self.offered(ask, offers),
            FromAddon::ViewResult { open, done } => {
                if self.views.contains(&open) {
                    self.notes.push(Note::ViewResult { open, done });
                }
            }
            FromAddon::Started { .. }
            | FromAddon::ViewOpened { .. }
            | FromAddon::StreamState { .. } => {}
        }
        true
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

    /// Job `job` ended; only one the app runs is noted, so no other text reaches the clipboard.
    fn finish(
        &mut self,
        job: u64,
        result: Result<(Outcome, Option<String>), Kept>,
        copies: Option<String>,
    ) {
        if let Some(at) = self.jobs.iter().position(|running| running.number == job) {
            let ended = self.jobs.swap_remove(at);
            let clip = ended.clip;
            if result.is_err() && ended.action == UPLOAD_NOW {
                self.queued.retain(|queued| Some(queued) != clip.as_ref());
            }
            let slots = self.slots_seen;
            self.notes.push(Note::Finished { job, clip, result, copies, slots });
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
            self.notes.push(Note::Finished { job, clip, result, copies: None, slots });
        }
        for (_, waiting) in self.opening.drain(..) {
            let _gave_up = waiting.send(Err((sentence.clone(), true)));
        }
        for (_, tracks) in self.streams.drain(..) {
            for track in &tracks {
                track.lose(None);
            }
        }
        for open in std::mem::take(&mut self.views) {
            self.notes.push(Note::ViewFailed { open, sentence: sentence.clone() });
        }
        self.state = Some(LinkState::Gone(sentence));
        self.asked.clear();
        self.watching = false;
        self.slots.clear();
        self.matches.clear();
        self.can_share = false;
        self.links.clear();
        self.queued.clear();
        self.slots_came = false;
    }
}

enum Control {
    Redial,
    /// Drop the connection: refused, or the link closes (`shutdown`: tell the add-on to end).
    Drop,
    Stop {
        shutdown: bool,
    },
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
    pub addon: Addon,
    shared: Arc<Shared>,
    wire: Arc<Mutex<Option<Box<dyn Wire>>>>,
    control: Sender<Control>,
}

impl Link {
    /// Starts the link thread for `addon`; `wake` asks the app for a frame.
    pub fn start(addon: Addon, dial: Arc<dyn Dial>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let shared = Arc::new(Shared::default());
        let wire: Arc<Mutex<Option<Box<dyn Wire>>>> = Arc::new(Mutex::new(None));
        let (control, controls) = mpsc::channel();
        let job = LinkThread {
            addon: addon.clone(),
            dial,
            wake,
            shared: Arc::clone(&shared),
            wire: Arc::clone(&wire),
            control: control.clone(),
        };
        let name = format!("addon-link-{}", addon.id);
        let thread = std::thread::Builder::new().name(name).spawn(move || job.run(&controls));
        // The thread ends by itself once the link closes; nothing joins it.
        if let Err(error) = thread {
            shared.board().state =
                Some(LinkState::Gone(kept!("link.no_thread", error = error.to_string())));
        }
        Self { addon, shared, wire, control }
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
    pub fn send(&self, message: &ToAddon) -> Result<(), Kept> {
        let name = self.addon.name();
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

    /// Ends the link; `shutdown` also tells the add-on to end (it was switched off).
    pub fn close(&self, shutdown: bool) {
        let _gone = self.control.send(Control::Stop { shutdown });
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _gone = self.control.send(Control::Stop { shutdown: false });
    }
}

struct LinkThread {
    addon: Addon,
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
            let next = controls.recv().unwrap_or(Control::Stop { shutdown: false });
            let wire = self.wire.lock().unwrap_or_else(PoisonError::into_inner).take();
            match next {
                Control::Stop { shutdown } => {
                    if let (true, Some(wire)) = (shutdown, &wire) {
                        // The add-on may be gone already; then there is nobody to tell.
                        let _gone = wire.send(&ToAddon::Shutdown);
                    }
                    return;
                }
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
        let id = self.addon.id.clone();
        let deliver: Deliver = Box::new(move |incoming| {
            let mut board = shared.board();
            if !board.take(&id, incoming) {
                // Before a waiter sees the end: its redial comes after this drop.
                let _closing = control.send(Control::Drop);
            }
            drop(board);
            shared.changed.notify_all();
            wake();
        });
        match self.dial.dial(&self.addon, deliver) {
            Ok(wire) => {
                let language = language().tag;
                let hello = ToAddon::Hello {
                    contracts: bsp_addon::SPOKEN.to_vec(),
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
