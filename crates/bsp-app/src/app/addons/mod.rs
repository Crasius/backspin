//! The add-on host inside the app: what the app needs to run its add-ons' jobs, play a clip an
//! add-on serves and show an add-on's view. Nothing here links an add-on or the kit: both sides
//! share only `bsp-addon`'s formats, and the app reaches an add-on through pipes and sections.
//!
//! [`Addons`] is what the shell holds:
//! - **Discovery** (`bsp_store::addons::discover`) beside the app, once at the start: every
//!   package is listed, and only one of a contract this build speaks and switched on gets a link
//!   ([`Addons::follow`]). An add-on with a wrong contract is listed and never started.
//! - **Links** (`link`, `dial`): one per usable add-on, each reached and greeted on a thread of
//!   its own; the frame reads what they pushed and never a pipe.
//! - **Jobs**: the app's actions on a clip's copy (`upload_now`, `bring_back`, `remove_from_pc`,
//!   `delete_remote`) are `Invoke` messages under a job number; their end comes back through
//!   [`Addons::poll`]. The app writes no copy's entry itself: an add-on patches its own entry
//!   (`bsp_store::library::patch_copy`) and says `ClipChanged`. A job that runs on a clip can be
//!   stopped from the clip's menu ([`Addons::stop_job`]); the add-on's own uploads are no jobs
//!   of the app's and pause only as a whole.
//! - **Streams** (`stream`): [`Streamer::open`] on a worker turns a clip's copy into the
//!   player's byte source over the add-on's data pipes.
//! - **A trim of a clip only on its copy** (`trim`): the app's own job over an add-on's fetch, the
//!   editor's save on this PC, the add-on's upload and its removal.
//! - **Moving clips from one place to another** (`moving`): the app's own job over two add-ons.
//! - **Views** (`view`): an add-on's page or sheet drawn in the app's frame. A declared sheet
//!   opens in the foreground and takes the keyboard (`ui::sheet` hosts it over the app).
//!
//! **A clip whose add-on is missing** keeps its card and everything on the disk; what needs the
//! add-on answers with [`needs_addon`]'s sentence, and nothing is ever deleted remotely.
//!
//! - **The library's view of them** ([`Addons::live`], [`Addons::offers`], [`Addons::serves`]):
//!   what runs on a clip (the user's upload from the frame it was picked, an add-on's slot, a job
//!   of the app's, an add-on's upload in flight; a Bring back in the library's words is
//!   `ui::bringing_back`), the menu entries an add-on answered (asked with [`Addons::ask_offers`]
//!   when a clip's menu opens: one ask for that clip and, in a multi-selection, for every selected
//!   clip, whose entries for the selection join the menu; `bsp_addon::message::action`, One ask per
//!   menu and A selection), and whether a clip only on a copy can be reached. Each link that is
//!   ready gets `Watch` once, so its add-on pushes its slots. A clip whose slot turned to done is
//!   stamped with the frame's time ([`Addons::poll`]) for the card's "Uploaded" moment, and the
//!   stamp goes once the moment passed.
//!
//! # What the hosting UI wires
//! `ui` draws them in the app: the Add-ons page in the settings, an add-on's page in the settings'
//! sidebar, and the library's [`ui_library::Copies`].

pub mod deletes;
pub mod dial;
pub mod link;
pub mod moving;
mod platform;
pub mod stream;
pub mod trim;
pub mod ui;
pub mod view;

#[cfg(test)]
pub(in crate::app) mod fake;
#[cfg(test)]
pub(in crate::app) mod fake_sheet;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;

use bsp_addon::manifest::ViewKind;
use bsp_addon::message::action::{Action, MAX_ASKED, UPLOAD_EDITED, UPLOAD_NOW};
use bsp_addon::message::slot::{Feed, Tone};
use bsp_addon::message::{ClipSlot, Phase, Progress, Status, ToAddon};
use bsp_i18n::{Kept, kept, language, text};
use bsp_model::addon::AddonSettings;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, WallTime};
use bsp_store::addons::{Discovered, UsableAddons};
use bsp_store::library::ClipEntry;

use self::link::{Addon, Dial, Link, LinkState, Note};
use self::stream::open::{self, Prepared};
use self::view::page::OpenView;
use self::view::platform::Hosted;

/// The shell's add-on host (module doc).
pub struct Addons {
    found: Vec<Discovered>,
    links: Vec<Arc<Link>>,
    dial: Arc<dyn Dial>,
    wake: Arc<dyn Fn() + Send + Sync>,
    clock: Arc<dyn Clock>,
    /// The usable set the links were last made for.
    usable: Option<UsableAddons>,
    next_job: u64,
    /// The number of the next menu's ask ([`Self::ask_offers`]).
    next_ask: u64,
    next_stream: Arc<AtomicU32>,
    next_view: u32,
    views: Vec<OpenView>,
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

/// The add-on `found` as the app runs it, when its manifest was accepted.
fn addon_of(found: &Discovered) -> Option<Addon> {
    let manifest = found.manifest.as_ref().ok()?;
    let exe = manifest.exe.as_ref().map(|exe| found.folder.join(exe));
    Some(Addon { id: manifest.id.clone(), manifest: Arc::new(manifest.clone()), exe })
}

/// The sentence for what needs `copy`'s add-on while it is not running here (module doc): an
/// installed add-on by its name; one that is not installed by no name at all, since its id may
/// belong to an add-on that no longer exists.
pub fn needs_addon(copy: &ClipCopy, found: &[Discovered]) -> Kept {
    let id = copy.addon.as_str();
    let installed = found.iter().find(|found| found.id() == Some(id));
    match installed {
        None => kept!("addons.not_installed", place = &copy.label),
        Some(found) => {
            let tag = language().tag;
            let name = found.manifest.as_ref().map_or(id, |manifest| manifest.name_in(tag));
            kept!("addons.needed", place = &copy.label, name = name)
        }
    }
}

/// A match as an add-on tells it, in the library's words; the picture is its teller's.
fn in_words(group: &bsp_addon::message::slot::Group) -> ui_library::Group {
    let set = |set: &Vec<bsp_addon::message::slot::Portrait>| {
        set.iter().map(|one| (one.file.clone(), one.words.clone())).collect()
    };
    let result = group.result.as_ref();
    ui_library::Group {
        id: group.id.clone(),
        at: WallTime::from_unix_millis(group.at),
        title: group.title.clone(),
        result: result.map(|result| (result.text.clone(), result.tone == Tone::Good)),
        details: group.details.clone(),
        picture: None,
        pictures: group.pictures.iter().map(set).collect(),
    }
}

impl Addons {
    /// The host over the add-ons `found`, reaching them with `dial`; `wake` asks for a frame.
    pub fn new(
        found: Vec<Discovered>,
        dial: Arc<dyn Dial>,
        wake: Arc<dyn Fn() + Send + Sync>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            found,
            links: Vec::new(),
            dial,
            wake,
            clock,
            usable: None,
            next_job: 1,
            next_ask: 1,
            next_stream: Arc::new(AtomicU32::new(1)),
            next_view: 1,
            views: Vec::new(),
            moments: Vec::new(),
        }
    }

    /// Every package discovery found, with why one does not run.
    pub fn listed(&self) -> &[Discovered] {
        &self.found
    }

    /// The installed, accepted add-ons of a spoken contract that `switches` turn on.
    pub fn usable(&self, switches: &AddonSettings) -> UsableAddons {
        UsableAddons::of(&self.found, switches)
    }

    /// Uninstalls the add-on at `at` of the list (`bsp_store::addons::uninstall`) and takes it off
    /// the list; its link closes with the next [`Self::follow`].
    pub fn uninstall(&mut self, at: usize) -> std::io::Result<Discovered> {
        let found = self.found.get(at).ok_or(std::io::ErrorKind::NotFound)?;
        bsp_store::addons::uninstall(&found.folder)?;
        Ok(self.found.remove(at))
    }

    /// Links every usable add-on and closes the link of one switched off (it gets `Shutdown`).
    /// Cheap when nothing changed.
    pub fn follow(&mut self, switches: &AddonSettings) {
        let usable = self.usable(switches);
        if self.usable.as_ref() == Some(&usable) {
            return;
        }
        self.links.retain(|link| {
            let keep = usable.contains(&link.addon.id);
            if !keep {
                link.close(true);
            }
            keep
        });
        for addon in self.found.iter().filter(|found| found.runs_here()).filter_map(addon_of) {
            if usable.contains(&addon.id) && self.link(&addon.id).is_none() {
                let link = Link::start(addon, Arc::clone(&self.dial), Arc::clone(&self.wake));
                self.links.push(Arc::new(link));
            }
        }
        self.usable = Some(usable);
    }

    pub fn link(&self, id: &str) -> Option<&Arc<Link>> {
        self.links.iter().find(|link| link.addon.id == id)
    }

    /// The add-on `id`'s last status.
    pub fn status(&self, id: &str) -> Option<Status> {
        self.link(id)?.board().status.clone()
    }

    /// Runs action `action` of add-on `id` on `clip` as a job; its number, or why not.
    pub fn start(
        &mut self,
        id: &str,
        action: &str,
        clip: Option<String>,
        choice: Option<String>,
    ) -> Result<u64, Kept> {
        let link = self.link(id).ok_or_else(|| kept!("addons.off", id = id))?;
        let job = self.next_job;
        let invoke = ToAddon::Invoke { job, action: action.to_owned(), clip: clip.clone(), choice };
        // On the board before it is sent: the add-on may answer before `send` returns.
        let queues = clip.clone().filter(|_| matches!(action, UPLOAD_NOW | UPLOAD_EDITED));
        let action = action.to_owned();
        let running = link::Job { number: job, clip, action, progress: None, step: None };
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
            let _gone = link.send(&ToAddon::Cancel { job });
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
            Some((link.addon.id.clone(), job.clone()))
        })
    }

    /// Ends the app's job on `clip`, if one runs (the clip menu's Stop, `ui::HostCopies`); the
    /// job's number.
    pub fn stop_job(&self, clip: &str) -> Option<u64> {
        let (id, job, _) = self.job_on(clip)?;
        self.cancel(&id, job);
        Some(job)
    }

    /// Whether `clip` has a public link; `Some(true)` for one the service blocked.
    pub fn link_on(&self, clip: &str) -> Option<bool> {
        self.links.iter().find_map(|link| link.board().links.get(clip).copied())
    }

    /// The add-on that makes public links now and did not say yet what it offers for `clip`: its
    /// id, whether it makes new ones and whether the clip has one.
    pub fn sharing(&self, clip: &str) -> Option<(String, bool, bool)> {
        self.links.iter().find_map(|link| {
            let board = link.board();
            let has_link = board.links.contains_key(clip);
            let is_open = (board.can_share || has_link) && !board.actions.contains_key(clip);
            is_open.then(|| (link.addon.id.clone(), board.can_share, has_link))
        })
    }

    /// What the links noted since the last call; a failed view is marked here. A link that
    /// became ready is asked to `Watch` (module doc).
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
                && let Err(error) = link.send(&ToAddon::SetLanguage { tag: language.to_owned() })
            {
                tracing::info!(
                    "add-on {}: not told the language: {}",
                    link.addon.id,
                    error.source()
                );
                link.board().language = None;
            }
            if watch && let Err(error) = link.send(&ToAddon::Watch { on: true }) {
                tracing::info!("add-on {}: no watch: {}", link.addon.id, error.source());
                link.board().watching = false;
            }
        }
        notes.retain(|note| {
            let Note::ViewFailed { open, sentence } = note else { return true };
            if let Some(view) = self.views.iter_mut().find(|view| view.open == *open) {
                view.fail(ctx, sentence.clone());
            }
            false
        });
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
                let message = ToAddon::ClipActions { ask, clips, copies_text: true, video };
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

    /// Whether every open view answered every frame-in it was sent: the walkthroughs run no
    /// frame ahead of a view's answer, which would replace the input the view has not read yet
    /// (a view reads the newest frame-in, `bsp_addon::section`).
    #[cfg(test)]
    pub fn views_answered(&self) -> bool {
        self.views.iter().filter_map(OpenView::view).all(view::View::answered_all)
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
                offers.push((link.addon.id.clone(), action.clone()));
            }
        }
        offers
    }

    /// What runs on `clip` now (module doc), in this order: the user's upload until its add-on's
    /// next slots, an add-on's slot, a job of the app's, an add-on's upload in flight by its
    /// status, and last a slot with only a line, which describes the clip; `None` while nothing
    /// does.
    pub fn live(&self, clip: &str) -> Option<OnClip> {
        let done_at = self.moments.iter().find(|(held, _)| held == clip).map(|(_, at)| *at);
        let on =
            |addon: &Link, slot: ClipSlot| OnClip { addon: addon.addon.id.clone(), slot, done_at };
        let bare = |phase, progress| ClipSlot {
            clip: clip.to_owned(),
            badge: None,
            line: None,
            progress,
            phase,
            rate: None,
            portrait: None,
            group: None,
            feed: None,
        };
        for link in &self.links {
            let board = link.board();
            if board.queued.iter().any(|queued| queued == clip) {
                return Some(on(link, bare(Some(Phase::Queued), None)));
            }
        }
        let describes = |slot: &ClipSlot| {
            slot.badge.is_none() && slot.progress.is_none() && slot.phase.is_none()
        };
        let slot_of = |link: &Link, quiet: bool| {
            let board = link.board();
            board.slots.iter().find(|s| s.clip == clip && describes(s) == quiet).cloned()
        };
        for link in &self.links {
            if let Some(slot) = slot_of(link, false) {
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
        let flying = self.links.iter().find_map(|link| {
            let flight = link.board().status.as_ref()?.in_flight.clone()?;
            let progress = Some(Progress { done: flight.done, total: flight.total });
            (flight.clip == clip).then(|| on(link, bare(Some(Phase::Going), progress)))
        });
        flying.or_else(|| self.links.iter().find_map(|link| Some(on(link, slot_of(link, true)?))))
    }

    /// The match the add-ons name for each clip, in the library's words.
    pub fn groups(&self) -> HashMap<ClipId, ui_library::Group> {
        let mut groups: HashMap<ClipId, ui_library::Group> = HashMap::new();
        for link in &self.links {
            for slot in &link.board().slots {
                let (Some(group), Ok(clip)) = (&slot.group, slot.clip.parse()) else {
                    continue;
                };
                groups.entry(clip).or_insert_with(|| ui_library::Group {
                    picture: slot.portrait.as_ref().map(|portrait| portrait.file.clone()),
                    ..in_words(group)
                });
            }
        }
        // One clip carries them for its whole group.
        let carried = groups.values().filter(|group| !group.pictures.is_empty());
        let carried: HashMap<String, _> =
            carried.map(|group| (group.id.clone(), group.pictures.clone())).collect();
        for group in groups.values_mut() {
            if let Some(pictures) = carried.get(&group.id) {
                group.pictures.clone_from(pictures);
            }
        }
        groups
    }

    /// Every match the add-ons know, in the library's words.
    pub fn history(&self) -> Vec<ui_library::Played> {
        let mut history = Vec::new();
        for link in &self.links {
            let board = link.board();
            history.extend(board.matches.iter().map(|found| ui_library::Played {
                group: ui_library::Group {
                    picture: found.picture.clone(),
                    ..in_words(&found.group)
                },
                game: found.game.clone(),
                score: found.score.clone(),
                logo: found.logo.clone(),
            }));
        }
        history
    }

    /// Who killed whom in `clip`, as the first add-on that knows tells it.
    pub fn feed(&self, clip: &str) -> Option<Arc<Feed>> {
        self.links.iter().find_map(|link| {
            let board = link.board();
            let slot = board.slots.iter().find(|slot| slot.clip == clip && slot.feed.is_some())?;
            slot.feed.clone()
        })
    }

    /// Another number whenever slots or matches came or went.
    pub fn groups_key(&self) -> u64 {
        self.links.iter().fold(0, |key: u64, link| {
            let board = link.board();
            let seen = board.slots_seen + board.matches_seen;
            let is_empty = board.slots.is_empty() && board.matches.is_empty();
            let of_link = seen.wrapping_mul(2) + u64::from(is_empty);
            key.wrapping_mul(1_000_003).wrapping_add(of_link)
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
        Err(first
            .map_or_else(|| text!("addons.no_copy").into(), |copy| needs_addon(copy, &self.found)))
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
            found: self.found.clone(),
            next: Arc::clone(&self.next_stream),
            clock: Arc::clone(&self.clock),
            wake: Arc::clone(&self.wake),
        }
    }

    /// Opens add-on `id`'s declared view `view` (for `clip` or none); its number, or why not.
    /// The section is made and `OpenView` sent off the UI thread (`view::page`). A sheet is
    /// drawn in the foreground and takes the keyboard once it is open.
    pub fn open_view(&mut self, id: &str, view: &str, clip: Option<String>) -> Result<u32, Kept> {
        let link = Arc::clone(self.link(id).ok_or_else(|| kept!("addons.off", id = id))?);
        let declared = self.found.iter().find(|found| found.id() == Some(id));
        let declared = declared.and_then(|found| found.manifest.as_ref().ok()?.view(view));
        let Some(declared) = declared else {
            return Err(kept!("addons.no_view", id = id, view = view));
        };
        let is_sheet = declared.kind == ViewKind::Sheet;
        let open = self.next_view;
        self.next_view += 1;
        let (ready, readied) = mpsc::channel();
        let (wake, view) = (Arc::clone(&self.wake), view.to_owned());
        let made = std::thread::Builder::new().name("view-open".to_owned()).spawn(move || {
            let waker = Arc::clone(&wake);
            let hosted = platform::random_token().and_then(|token| {
                let hosted = Hosted::create(&token, move || waker())?;
                Ok((token, hosted))
            });
            let result = hosted
                .map_err(|error| kept!("addons.no_section", error = error.to_string()))
                .and_then(|(section, hosted)| {
                    link.board().views.push(open);
                    link.send(&ToAddon::OpenView { open, view, clip, section })?;
                    Ok(Box::new(hosted) as Box<dyn view::Transport>)
                });
            // The page closed before the view opened; the section goes with it.
            if ready.send(result).is_ok() {
                // The page takes the transport, or the sentence why it failed, at its next frame.
                wake();
            }
        });
        made.map_err(|error| kept!("addons.view_unopened", error = error.to_string()))?;
        let order = if is_sheet { egui::Order::Foreground } else { egui::Order::Middle };
        let mut opened =
            OpenView::opening((id.to_owned(), open), readied, Arc::clone(&self.clock), order);
        if is_sheet {
            opened.take_focus();
        }
        self.views.push(opened);
        Ok(open)
    }

    /// Draws open view `open` as a page into `rect`.
    pub fn page(&mut self, ui: &mut egui::Ui, open: u32, rect: egui::Rect) {
        if let Some(view) = self.views.iter_mut().find(|view| view.open == open) {
            view.page(ui, rect);
        }
    }

    /// The entry add-on `addon` last offered as `action` for `clip`.
    pub fn offer(&self, addon: &str, clip: &str, action: &str) -> Option<Action> {
        let offers = self.offers(clip).into_iter();
        offers
            .filter(|(id, _)| id == addon)
            .map(|(_, offer)| offer)
            .find(|offer| offer.id == action)
    }

    pub fn view(&self, open: u32) -> Option<&OpenView> {
        self.views.iter().find(|view| view.open == open)
    }

    /// Closes open view `open` here and at its add-on.
    pub fn close_view(&mut self, ctx: &egui::Context, open: u32) {
        let Some(at) = self.views.iter().position(|view| view.open == open) else { return };
        let view = self.views.swap_remove(at);
        if let Some(link) = self.link(&view.addon) {
            link.board().views.retain(|kept| *kept != open);
            // A gone add-on has nothing to close.
            let _gone = link.send(&ToAddon::CloseView { open });
        }
        view.close(ctx);
    }
}

/// Opens clips an add-on serves (module doc, Streams); cheap to clone onto a worker.
#[derive(Clone)]
pub struct Streamer {
    links: Vec<Arc<Link>>,
    found: Vec<Discovered>,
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
            if let Some(link) = self.links.iter().find(|link| link.addon.id == copy.addon.as_str())
            {
                let stream = self.next.fetch_add(1, Ordering::Relaxed);
                return open::open(link, (stream, near), entry, (&self.clock, &self.wake));
            }
        }
        match first {
            Some(copy) => Err(needs_addon(copy, &self.found)),
            None => Err(text!("addons.no_player").into()),
        }
    }
}
