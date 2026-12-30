//! The storages in the app: what it needs to run a storage's jobs and to play a clip that lies
//! only there. A storage is an add-on of the host that keeps clips elsewhere (`crate::app::host`);
//! the host runs the engine, and the app speaks to it over a pipe of the storage's own
//! (`bsp_ipc::storage`).
//!
//! [`Addons`] is what the shell holds:
//! - **The storages** ([`Storage`]): at the start those the packages on the disk and the user's
//!   choices name ([`on_disk`]), so a clip's card is right in the first frame; then those the host
//!   tells ([`Addons::follow`], `crate::app::host::storages`). One that is on and has a place gets
//!   a link.
//! - **Links** (`link`, `dial`): each reached and greeted on a thread of its own; the frame reads
//!   what they pushed and never a pipe.
//! - **Jobs**: the app's actions on a clip's copy (`upload_now`, `bring_back`, `remove_from_pc`,
//!   `delete_remote`) are `Invoke` messages under a job number; their end comes back through
//!   [`Addons::poll`]. The app writes no copy's entry itself: a storage patches its own entry
//!   (`bsp_store::library::patch_copy`) and says `ClipChanged`. A job that runs on a clip can be
//!   stopped from the clip's menu ([`Addons::stop_job`]); a storage's own uploads are no jobs
//!   of the app's and pause only as a whole.
//! - **Streams** (`stream`): [`Streamer::open`] on a worker turns a clip's copy into the
//!   player's byte source over the files the storage writes.
//! - **A trim of a clip only on its copy** (`trim`): the app's own job over a storage's fetch, the
//!   editor's save on this PC, the storage's upload and its removal.
//! - **Moving clips away** (`moving`): from a storage to another one, to this PC or into a folder:
//!   the app's own job.
//!
//! **A clip whose storage is missing** keeps its card and everything on the disk; what needs the
//! storage answers with [`needs_addon`]'s sentence, and nothing is ever deleted remotely.
//!
//! - **The library's view of them** ([`Addons::live`], [`Addons::offers`], [`Addons::serves`]):
//!   what runs on a clip (the user's upload from the frame it was picked, a storage's slot, a job
//!   of the app's, a storage's upload in flight; a Bring back in the library's words is
//!   `ui::bringing_back`), the menu entries a storage answered (asked with [`Addons::ask_offers`]
//!   when a clip's menu opens: one ask for that clip and, in a multi-selection, for every selected
//!   clip, whose entries for the selection join the menu; `bsp_ipc::storage::message::action`, One
//!   ask per menu and A selection), and whether a clip only on a copy can be reached. Each link
//!   that is ready gets `Watch` once, so its storage pushes its slots. A clip whose slot turned to
//!   done is stamped with the frame's time ([`Addons::poll`]) for the card's "Uploaded" moment, and
//!   the stamp goes once the moment passed.
//!
//! `ui` draws them in the app: the library's [`ui_library::Copies`] and the settings' places.

pub mod deletes;
pub mod dial;
pub mod link;
pub mod moving;
mod platform;
pub mod stream;
pub mod trim;
pub mod ui;

#[cfg(test)]
pub(in crate::app) mod fake;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use backspin_contract::package::Package;
use backspin_contract::place::Place;
use bsp_i18n::{Kept, kept, language, text};
use bsp_ipc::storage::message::action::{Action, MAX_ASKED, UPLOAD_EDITED, UPLOAD_NOW};
use bsp_ipc::storage::message::{ClipSlot, Phase, Progress, Status, ToStorage};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;
use bsp_store::packages::{self, Choices};
use bsp_store::retention::UsableAddons;
use ui_theme::theme::icons::Icon;

use self::link::{Dial, Link, LinkState, Note};
use self::stream::open::{self, Prepared};

/// A storage add-on of this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Storage {
    /// What clips know their copies there by, and its pipe is named by.
    pub id: AddonId,
    /// The id of its package.
    pub addon: String,
    pub name: String,
    /// The title of its page in the settings, which is short, and its icon.
    pub title: String,
    pub icon: Option<Icon>,
    pub standing: Standing,
}

/// Whether a storage takes clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Off,
    /// It cannot run here.
    Broken,
    /// It is on and has no place yet.
    Unset,
    /// The host runs its engine.
    On,
}

impl Storage {
    /// The storage of `package`, when it is one.
    pub fn of(package: &Package, standing: Standing) -> Option<Self> {
        let at = |place| package.setup.contributions.iter().find(|own| own.place == place);
        at(Place::Storage)?;
        let id = AddonId::new(packages::name_in_sidecars(&package.id))?;
        let page = at(Place::Settings);
        let title = page.map(|page| page.title.as_str()).filter(|title| !title.is_empty());
        Some(Self {
            id,
            addon: package.id.clone(),
            name: package.name.clone(),
            title: title.unwrap_or(&package.name).to_owned(),
            icon: page
                .and_then(|page| page.icon.as_ref())
                .or(package.icon.as_ref())
                .and_then(|icon| Icon::named(&icon.0)),
            standing,
        })
    }
}

/// The storages the packages on the disk name, until the host tells more (module doc): one that is
/// on counts as set up.
pub fn on_disk(paths: &AppPaths, programs: &Path) -> Vec<Storage> {
    let (choices, _) = Choices::load(paths, false);
    let found = packages::find(paths, programs);
    let works = packages::working(&found, &choices);
    let storage = |own: &packages::Found| {
        let standing = match (&own.problem, choices.is_on(own)) {
            _ if works(own) => Standing::On,
            (None, false) => Standing::Off,
            (_, true) => Standing::Broken,
            // Nobody can switch it on: it is no place to pick.
            (Some(_), false) => return None,
        };
        Storage::of(&own.package, standing)
    };
    found.iter().filter_map(storage).collect()
}

/// The shell's storages (module doc).
pub struct Addons {
    storages: Vec<Storage>,
    links: Vec<Arc<Link>>,
    dial: Arc<dyn Dial>,
    wake: Arc<dyn Fn() + Send + Sync>,
    clock: Arc<dyn Clock>,
    next_job: u64,
    /// The number of the next menu's ask ([`Self::ask_offers`]).
    next_ask: u64,
    next_stream: Arc<AtomicU32>,
    /// Clips that went up while the app looked, with the frame time it saw that (module doc).
    moments: Vec<(String, f64)>,
}

/// What runs on a clip ([`Addons::live`]): the add-on that says it, its slot, and when the
/// app saw it go up.
#[derive(Clone, Debug, PartialEq)]
pub struct OnClip {
    pub addon: String,
    pub slot: ClipSlot,
    pub done_at: Option<f64>,
}

/// A moment's stamp is kept this long past the moment itself (our own: the frame after the
/// moment's end still finds it, then it goes).
const MOMENT_KEPT: f64 = ui_library::logic::upload::MOMENT_HOLD + 1.0;

/// The sentence for what needs `copy`'s storage while it is not running here (module doc): an
/// installed one by its name; one that is not installed by no name at all, since its id may
/// belong to an add-on that no longer exists.
pub fn needs_addon(copy: &ClipCopy, storages: &[Storage]) -> Kept {
    match storages.iter().find(|own| own.id == copy.addon) {
        None => kept!("addons.not_installed", place = &copy.label),
        Some(own) => kept!("addons.needed", place = &copy.label, name = &own.name),
    }
}

impl Addons {
    /// No storage yet, each reached with `dial` once there are some; `wake` asks for a frame.
    pub fn new(
        dial: Arc<dyn Dial>,
        wake: Arc<dyn Fn() + Send + Sync>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            storages: Vec::new(),
            links: Vec::new(),
            dial,
            wake,
            clock,
            next_job: 1,
            next_ask: 1,
            next_stream: Arc::new(AtomicU32::new(1)),
            moments: Vec::new(),
        }
    }

    /// Every storage of this PC, by the names clips know them by: the order of their entries in a
    /// clip's menu.
    pub fn storages(&self) -> &[Storage] {
        &self.storages
    }

    pub fn storage(&self, id: &str) -> Option<&Storage> {
        self.storages.iter().find(|own| own.id.as_str() == id)
    }

    /// The storages the host runs, which retention relies on.
    pub fn usable(&self) -> UsableAddons {
        let on = self.storages.iter().filter(|own| own.standing == Standing::On);
        UsableAddons::from_ids(on.map(|own| own.id.as_str()))
    }

    /// Takes the storages as they are now: one that is on gets a link, one that is no more loses
    /// it. Whether they are others than before.
    pub fn follow(&mut self, mut storages: Vec<Storage>) -> bool {
        storages.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
        if storages == self.storages {
            return false;
        }
        self.storages = storages;
        let is_on = |own: &&Storage| own.standing == Standing::On;
        let on: Vec<&Storage> = self.storages.iter().filter(is_on).collect();
        self.links.retain(|link| on.iter().any(|own| own.id == link.storage.id));
        for storage in on {
            if !self.links.iter().any(|link| link.storage.id == storage.id) {
                let (dial, wake) = (Arc::clone(&self.dial), Arc::clone(&self.wake));
                self.links.push(Arc::new(Link::start(storage.clone(), dial, wake)));
            }
        }
        true
    }

    pub fn link(&self, id: &str) -> Option<&Arc<Link>> {
        self.links.iter().find(|link| link.storage.id.as_str() == id)
    }

    /// The last status of the storage `id`.
    pub fn status(&self, id: &str) -> Option<Status> {
        self.link(id)?.board().status.clone()
    }

    /// Runs action `action` of add-on `id` on `clip` as a job; its number, or why not.
    pub fn start(&mut self, id: &str, action: &str, clip: Option<String>) -> Result<u64, Kept> {
        let link = self.link(id).ok_or_else(|| kept!("addons.off", id = id))?;
        let job = self.next_job;
        let invoke = ToStorage::Invoke { job, action: action.to_owned(), clip: clip.clone() };
        // On the board before it is sent: the add-on may answer before `send` returns.
        let queues = clip.clone().filter(|_| matches!(action, UPLOAD_NOW | UPLOAD_EDITED));
        let action = action.to_owned();
        let running = link::Job { number: job, clip, action, progress: None };
        let mut board = link.board();
        board.jobs.push(running);
        // Queued from this frame on (`link`, An upload's first and last moment).
        board.queued.extend(queues.clone());
        drop(board);
        if let Err(error) = link.send(&invoke) {
            let mut board = link.board();
            board.jobs.retain(|running| running.number != job);
            board.queued.retain(|queued| Some(queued) != queues.as_ref());
            return Err(error);
        }
        self.next_job += 1;
        Ok(job)
    }

    /// Asks add-on `id` to end job `job`. The add-on ends it with its usual `Done` or `Failed`,
    /// which [`Self::poll`] notes as for any job.
    pub fn cancel(&self, id: &str, job: u64) {
        if let Some(link) = self.link(id) {
            // A gone add-on ends the job by itself (`link`, a link that ends).
            let _gone = link.send(&ToStorage::Cancel { job });
        }
    }

    /// Whether the end of job `job` of add-on `id` is still to come or to be read: a job whose
    /// add-on was switched off since ends without a word, its link gone with it.
    pub fn knows_job(&self, id: &str, job: u64) -> bool {
        self.link(id).is_some_and(|link| {
            let board = link.board();
            let is_it =
                |note: &Note| matches!(note, Note::Finished { job: ended, .. } if *ended == job);
            board.jobs.iter().any(|running| running.number == job) || board.notes.iter().any(is_it)
        })
    }

    /// The app's job that runs on `clip` now: its add-on's id, its number and its action.
    pub fn job_on(&self, clip: &str) -> Option<(String, u64, String)> {
        let (addon, job) = self.job_of(clip)?;
        Some((addon, job.number, job.action))
    }

    /// The app's job that runs on `clip` now with its add-on's id: also how far the add-on says
    /// it is.
    pub fn job_of(&self, clip: &str) -> Option<(String, link::Job)> {
        self.links.iter().find_map(|link| {
            let board = link.board();
            let job = board.jobs.iter().find(|job| job.clip.as_deref() == Some(clip))?;
            Some((link.storage.id.to_string(), job.clone()))
        })
    }

    /// Ends job `job` of add-on `id` on `clip` (the clip menu's Stop, `ui::HostCopies`), and no
    /// other: one that began there since is not what the user stopped. Whether it still ran.
    pub fn stop_job(&self, id: &str, clip: &str, job: u64) -> bool {
        let is_it = |own: &link::Job| own.number == job && own.clip.as_deref() == Some(clip);
        let runs = self.link(id).is_some_and(|link| link.board().jobs.iter().any(is_it));
        if runs {
            self.cancel(id, job);
        }
        runs
    }

    /// What the links noted since the last call. A link that became ready is asked to `Watch`
    /// (module doc).
    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<Note> {
        let mut notes = Vec::new();
        let now = ctx.input(|input| input.time);
        let language = language().tag;
        self.moments.retain(|(_, at)| now - *at < MOMENT_KEPT);
        for link in &self.links {
            let mut board = link.board();
            notes.append(&mut board.notes);
            for clip in board.uploaded.drain(..) {
                self.moments.retain(|(held, _)| *held != clip);
                self.moments.push((clip, now));
            }
            let is_ready = board.state == Some(LinkState::Ready);
            let watch = is_ready && !board.watching;
            board.watching |= watch;
            let tells = is_ready && board.language != Some(language);
            if tells {
                board.language = Some(language);
            }
            drop(board);
            if tells
                && let Err(error) = link.send(&ToStorage::SetLanguage { tag: language.to_owned() })
            {
                tracing::info!(
                    "add-on {}: not told the language: {}",
                    link.storage.id,
                    error.source()
                );
                link.board().language = None;
            }
            if watch && let Err(error) = link.send(&ToStorage::Watch { on: true }) {
                tracing::info!("add-on {}: no watch: {}", link.storage.id, error.source());
                link.board().watching = false;
            }
        }
        notes
    }

    /// Asks every ready add-on what it offers for each of `clips` (module doc): one ask under a
    /// new number, in parts of [`MAX_ASKED`] clips; the answers come in through the links and
    /// [`Self::offers`] reads them. The offers kept for other clips go: they are from an earlier
    /// menu, and a clip may have changed since; those of a clip asked again stay until its new
    /// offer comes. `video` is where the video of the first of `clips` is or was.
    pub fn ask_offers(&mut self, clips: &[String], video: Option<&str>) {
        let ask = self.next_ask;
        self.next_ask += 1;
        let named: HashSet<&String> = clips.iter().collect();
        for link in self.links.iter().filter(|link| link.state() == LinkState::Ready) {
            // On the board before it is sent: the add-on may answer before `send` returns.
            let mut board = link.board();
            board.ask = ask;
            board.actions.retain(|kept, _| named.contains(kept));
            board.asked = clips.iter().cloned().collect();
            drop(board);
            for (at, part) in clips.chunks(MAX_ASKED).enumerate() {
                let video = video.filter(|_| at == 0).map(str::to_owned);
                let clips = part.to_vec();
                let message = ToStorage::ClipActions { ask, clips, video };
                // A link that went meanwhile answers nothing; the menu keeps the app's entries.
                if link.send(&message).is_err() {
                    let mut board = link.board();
                    for clip in part {
                        board.asked.remove(clip);
                    }
                }
            }
        }
    }

    /// Whether an add-on still owes the answer to what the app asked it ([`Self::ask_offers`]):
    /// the walkthroughs read a clip's menu only after it.
    #[cfg(test)]
    pub fn is_waiting(&self) -> bool {
        self.links.iter().any(|link| !link.board().asked.is_empty())
    }

    /// Whether add-on `id` answered what it offers for `clip` since the app last asked it.
    pub fn answered(&self, id: &str, clip: &str) -> bool {
        self.link(id).is_some_and(|link| link.board().actions.contains_key(clip))
    }

    /// The entries the add-ons last offered for `clip`, each with its add-on's id.
    pub fn offers(&self, clip: &str) -> Vec<(String, Action)> {
        let mut offers = Vec::new();
        for link in &self.links {
            let board = link.board();
            for action in board.actions.get(clip).map(Vec::as_slice).unwrap_or_default() {
                offers.push((link.storage.id.to_string(), action.clone()));
            }
        }
        offers
    }

    /// What runs on `clip` now (module doc), in this order: the user's upload until its add-on's
    /// next slots, an add-on's slot, a job of the app's, an add-on's upload in flight by its
    /// status; `None` while nothing does.
    pub fn live(&self, clip: &str) -> Option<OnClip> {
        let done_at = self.moments.iter().find(|(held, _)| held == clip).map(|(_, at)| *at);
        let on = |link: &Link, slot: ClipSlot| OnClip {
            addon: link.storage.id.to_string(),
            slot,
            done_at,
        };
        let bare = |phase, progress| ClipSlot {
            clip: clip.to_owned(),
            badge: None,
            line: None,
            progress,
            phase,
            rate: None,
        };
        for link in &self.links {
            let board = link.board();
            if board.queued.iter().any(|queued| queued == clip) {
                return Some(on(link, bare(Some(Phase::Queued), None)));
            }
        }
        for link in &self.links {
            let slot = link.board().slots.iter().find(|slot| slot.clip == clip).cloned();
            if let Some(slot) = slot {
                return Some(on(link, slot));
            }
        }
        for link in &self.links {
            let board = link.board();
            let running = board.jobs.iter().find(|job| job.clip.as_deref() == Some(clip));
            if let Some(progress) = running.and_then(|job| job.progress) {
                return Some(on(link, bare(None, Some(progress))));
            }
        }
        self.links.iter().find_map(|link| {
            let flight = link.board().status.as_ref()?.in_flight.clone()?;
            let progress = Some(Progress { done: flight.done, total: flight.total });
            (flight.clip == clip).then(|| on(link, bare(Some(Phase::Going), progress)))
        })
    }

    /// Whether an add-on that runs here serves a copy that stands for `entry`'s video; else the
    /// sentence of what it needs ([`needs_addon`]).
    pub fn serves(&self, entry: &ClipEntry) -> Result<(), Kept> {
        let mut first = None;
        for copy in entry.sidecar.copies.iter().filter(|copy| copy.stands_for_video) {
            first.get_or_insert(copy);
            let link = self.link(copy.addon.as_str());
            if link.is_some_and(|link| !matches!(link.state(), LinkState::Refused(_))) {
                return Ok(());
            }
        }
        Err(first.map_or_else(
            || text!("addons.no_copy").into(),
            |copy| needs_addon(copy, &self.storages),
        ))
    }

    /// Starts add-on `id` again: its link dials anew when the connection is gone.
    pub fn restart(&self, id: &str) {
        if let Some(link) = self.link(id) {
            link.redial();
        }
    }

    /// What opens a clip an add-on serves, on a worker.
    pub fn streamer(&self) -> Streamer {
        Streamer {
            links: self.links.clone(),
            storages: self.storages.clone(),
            next: Arc::clone(&self.next_stream),
            clock: Arc::clone(&self.clock),
            wake: Arc::clone(&self.wake),
        }
    }
}

/// Opens clips an add-on serves (module doc, Streams); cheap to clone onto a worker.
#[derive(Clone)]
pub struct Streamer {
    links: Vec<Arc<Link>>,
    storages: Vec<Storage>,
    next: Arc<AtomicU32>,
    clock: Arc<dyn Clock>,
    /// Asks the app for a frame: the map of what a stream's add-on holds changed.
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Streamer {
    /// `entry`'s video from a copy whose add-on plays it. It blocks: call it on a worker.
    pub fn open(&self, entry: &ClipEntry) -> Result<Prepared, Kept> {
        self.open_as(entry, false)
    }

    /// [`Streamer::open`] for a preview of parts of the clip (the hover): its add-on fetches
    /// near what the preview reads, never the clip whole.
    pub fn open_near(&self, entry: &ClipEntry) -> Result<Prepared, Kept> {
        self.open_as(entry, true)
    }

    fn open_as(&self, entry: &ClipEntry, near: bool) -> Result<Prepared, Kept> {
        let plays = entry.sidecar.copies.iter().filter(|copy| copy.plays);
        let mut first = None;
        for copy in plays {
            first.get_or_insert(copy);
            if let Some(link) = self.links.iter().find(|link| link.storage.id == copy.addon) {
                let stream = self.next.fetch_add(1, Ordering::Relaxed);
                return open::open(link, (stream, near), entry, (&self.clock, &self.wake));
            }
        }
        match first {
            Some(copy) => Err(needs_addon(copy, &self.storages)),
            None => Err(text!("addons.no_player").into()),
        }
    }
}
