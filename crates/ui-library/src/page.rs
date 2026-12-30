//! [`Library`]: the page the app shell holds. It owns the model, the derived view, the filter,
//! the pictures and the view's state, runs the scan and the user's writes on the app's
//! [`Background`] pool, and draws the page each frame it is shown.
//!
//! - One scan at a time: a refresh asked for while one runs follows it, so the clip saved during
//!   a scan still shows.
//! - Single clips come in without a scan ([`Library::add_saved`], [`Library::put`],
//!   [`Library::remove`]): the recorder's saved clip is read on a worker, the editor's entries
//!   land as they are (the model's Clips from elsewhere). A saved clip that cannot be read, or
//!   that lies outside this library's folder, asks for a scan instead, which lists it or notes
//!   why not.
//! - The user's writes run one at a time in the order given (a favourite then a rename of the same
//!   clip land in that order), each as a kept job, so a write the user made right before closing
//!   the app still ends (`Spawner::spawn_kept`).
//! - A write that fails is taken back by the model and leaves an error toast naming the clip and
//!   the reason, with the clip's folder and, when trying again can work, Retry (UW-01, UW-03). A
//!   delete that landed confirms itself with a toast, because the card it removes is gone; a delete
//!   of several selected clips confirms once for all that went, and each clip that stayed leaves
//!   its own error toast with its name and reason.
//! - The selection lives while the page shows: a frame without the page (another page, the
//!   editor) clears it.

mod batch;

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use bsp_i18n::t;
use bsp_model::ids::ClipId;
use bsp_store::library::{self, Chosen, ClipEntry, KeptReason, ScanNote, Trigger};
use egui::{Context, Id, Ui};
use ui_base::platform::open_folder_action;
use ui_base::runtime::{Background, LOST, Task, TaskPoll};
use ui_theme::toasts::{MAX_VISIBLE, ToastAction, Toasts, WaysOut, take_retry};
use ui_view::places::Taken;
use ui_view::{Painter, Places};

use self::batch::Batch;
use crate::logic::derived::Derived;
use crate::logic::filter::Filter;
use crate::logic::words::{self, Day};
use crate::logic::{Change, Epoch, Failure, Found, Model, Notice, WriteJob, Written};
use crate::sources::{Sources, Writes};
use crate::thumbs::ThumbStore;
use crate::ui::{self, Action, DrawnCard, Page, View, ViewState};

/// The Retry of a scan that stopped.
const SCAN_RETRY: &str = "library scan retry";
/// The most clips read again one by one ([`Library::read_again`]).
const MOST_READS: usize = 32;

/// The library page.
pub struct Library {
    sources: Sources,
    model: Model,
    derived: Derived,
    filter: Filter,
    thumbs: ThumbStore,
    state: ViewState,
    scan: Option<Scan>,
    scan_again: bool,
    has_started: bool,
    /// The saved clips being read, oldest first.
    reads: Vec<Task<io::Result<ClipEntry>>>,
    /// The writes issued and not started yet, oldest first.
    queue: VecDeque<Queued>,
    write: Option<Writing>,
    /// The changes the standing error toasts offer to try again.
    retries: VecDeque<Retry>,
    next_retry: u64,
    offset_minutes: i32,
    /// The delete of several clips under way (module doc).
    batch: Batch,
    /// The last pass the page showed in.
    shown_in: Option<u64>,
    /// The changes the head asked for (the selection bar), issued with the page's next frame.
    head_changes: Vec<(ClipId, Change)>,
}

struct Scan {
    task: Task<Found>,
    started: u64,
}

/// A write that waits for its turn.
struct Queued {
    epoch: Epoch,
    /// What the user chose to delete, once a worker has asked the file who it is: the library may read
    /// its folders before the delete has its turn, and must not change what is meant.
    chosen: Option<Receiver<Chosen>>,
}

struct Writing {
    epoch: Epoch,
    clip: ClipId,
    change: Change,
    result: Receiver<Result<Written, Failure>>,
}

struct Retry {
    id: Id,
    clip: ClipId,
    change: Change,
}

impl Library {
    /// The page over `sources`, with the filter the app kept (`filter`); the first frame shown
    /// starts the first scan.
    pub fn new(sources: Sources, filter: Filter) -> Self {
        let thumbs = ThumbStore::new(&sources);
        let offset_minutes = (sources.utc_offset_minutes)();
        Self {
            sources,
            model: Model::default(),
            derived: Derived::default(),
            filter,
            thumbs,
            state: ViewState::default(),
            scan: None,
            scan_again: false,
            has_started: false,
            reads: Vec::new(),
            queue: VecDeque::new(),
            write: None,
            retries: VecDeque::new(),
            next_retry: 0,
            offset_minutes,
            batch: Batch::default(),
            shown_in: None,
            head_changes: Vec::new(),
        }
    }

    /// Reads the library again: when a clip was saved, a file changed or the app came back to
    /// the front. A refresh asked for while a scan runs follows it.
    pub fn refresh(&mut self, background: &Background) {
        self.has_started = true;
        self.offset_minutes = (self.sources.utc_offset_minutes)();
        if self.scan.is_some() {
            self.scan_again = true;
            return;
        }
        let started = self.model.scan_started();
        let (own, known) = (Arc::clone(&self.sources.library), self.model.known());
        let task = background.spawn(move || Found::of(library::scan(&own), &known));
        self.scan = Some(Scan { task, started });
    }

    /// A clip the recorder saved after the last scan (`ClipSaved`): read on a worker, it joins
    /// the library without a scan (module doc).
    pub fn add_saved(&mut self, video_path: PathBuf, background: &Background) {
        if !video_path.starts_with(self.sources.paths.clips_dir()) {
            self.refresh(background);
            return;
        }
        self.reads.push(background.spawn(move || library::read_entry(&video_path)));
    }

    /// These clips changed on the disk: each is read again. The whole library is when one of them is
    /// new, when there are many, and for none named, which means any may have changed.
    pub fn read_again(&mut self, clips: &[ClipId], background: &Background) {
        let known = |id: &ClipId| self.model.entry(*id).map(|entry| entry.video_path.clone());
        match clips.iter().map(known).collect::<Option<Vec<PathBuf>>>() {
            Some(videos) if (1..=MOST_READS).contains(&videos.len()) => {
                for video in videos {
                    self.reads.push(background.spawn(move || library::read_listed(&video)));
                }
            }
            _ => self.refresh(background),
        }
    }

    /// A clip another part of the app wrote (the editor's trimmed copy, its changes to a clip):
    /// it shows as written at once.
    pub fn put(&mut self, entry: ClipEntry) {
        self.model.landed(entry.id, Written::Entry(Box::new(entry)));
        self.thumbs.look_for_missing();
    }

    /// A clip another part of the app deleted (the editor): it leaves at once.
    pub fn remove(&mut self, id: ClipId) {
        self.model.landed(id, Written::Deleted);
    }

    /// Deletes `id` here as the user's delete does, with the next frame: the delete dialog's "also
    /// there" once the add-on deleted the copy ([`crate::AddonAsk::then_delete`]).
    pub fn delete_here(&mut self, id: ClipId) {
        self.head_changes.push((id, Change::Delete));
    }

    /// The clip `id` stays although a delete asked for it: its copy could not be deleted, and the
    /// app said why.
    pub fn stays(&mut self, id: ClipId, toasts: (&mut Toasts, f64)) {
        self.batch.settle(id, false, toasts);
    }

    /// Whether the delete of several clips still waits for `id`.
    pub fn is_in_batch(&self, id: ClipId) -> bool {
        self.batch.holds(id)
    }

    /// The clips whose video is on this PC, newest first: what retention plans with and the
    /// storage figures count (a clip only on a copy is neither).
    pub fn entries_here(&self) -> Vec<Arc<ClipEntry>> {
        let model = &self.model;
        model.shown().iter().filter(|entry| model.is_here(entry.id)).cloned().collect()
    }

    /// The pixels of the picture `id`'s card shows; `None` while it has none.
    pub fn picture_size(&self, id: ClipId) -> Option<[usize; 2]> {
        self.thumbs.picture_size(id)
    }

    /// Lets the cards' textures go; those that are drawn next are read anew.
    pub fn forget_pictures(&mut self) {
        self.thumbs.forget();
    }

    /// Whether the video of `id` is on this PC; false for a clip only on a copy.
    pub fn is_here(&self, id: ClipId) -> bool {
        self.model.is_here(id)
    }

    /// The filter and the search shown; the app keeps the filter across starts
    /// (`Filter::same_kept`).
    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    /// The clips as shown, the user's waiting edits included, newest first.
    pub fn entries(&self) -> &[Arc<ClipEntry>] {
        self.model.shown()
    }

    pub fn entry(&self, id: ClipId) -> Option<&ClipEntry> {
        self.model.entry(id)
    }

    /// The clips before and after `id` in the page's order: the editor's previous and next.
    pub fn neighbours(&self, id: ClipId) -> (Option<ClipId>, Option<ClipId>) {
        self.derived.neighbours(id)
    }

    /// Where `id` stands in the page's order and filter, from 1, and how many clips the page
    /// shows: the viewer's "3 of 42". `None` for a clip the page does not show.
    pub fn position(&self, id: ClipId) -> Option<(usize, usize)> {
        Some((self.derived.place(id)? + 1, self.derived.order().len()))
    }

    /// The files the last scan skipped, for the app's activity log.
    pub fn notes(&self) -> &[ScanNote] {
        self.model.notes()
    }

    /// Whether the first scan is still running.
    pub fn is_loading(&self) -> bool {
        !self.model.is_scanned()
    }

    /// Opens the panel with the clip's details; whether the page holds the clip.
    pub fn open_details(&mut self, id: ClipId) -> bool {
        let Some(entry) = self.model.entry(id) else { return false };
        ui::open_details(&mut self.state, entry);
        true
    }

    /// Whether a write of the clip still runs: the editor keeps its edits off meanwhile.
    pub fn is_pending(&self, id: ClipId) -> bool {
        self.model.is_pending(id)
    }

    /// Whether a scan, a write or a card's picture still runs or waits.
    pub fn is_busy(&self) -> bool {
        self.scan.is_some()
            || !self.reads.is_empty()
            || self.write.is_some()
            || !self.queue.is_empty()
            || self.thumbs.is_busy()
    }

    /// Whether the user left the rail with the add-ons' sections open; the app keeps it across
    /// starts.
    pub fn is_rail_open(&self) -> bool {
        !self.state.added.is_rail_closed
    }

    /// The page with the rail open or closed as the app kept it.
    #[must_use]
    pub fn with_rail(mut self, is_open: bool) -> Self {
        self.state.added.is_rail_closed = !is_open;
        self
    }

    /// How the user wants each game's clips grouped; the app keeps it across starts.
    pub fn grouping(&self) -> &ui::Choices {
        &self.state.added.walls.choices
    }

    /// The page with the games grouped as the app kept them.
    #[must_use]
    pub fn with_grouping(mut self, choices: ui::Choices) -> Self {
        self.state.added.walls.choices = choices;
        self
    }

    /// Puts the clips `addon` names in `shows` alone on the wall: a node on another page of the app
    /// was clicked.
    pub fn show_of(&mut self, addon: &str, shows: &backspin_contract::view::Shows) {
        ui::show_of(&mut self.page(), addon, shows);
    }

    /// The add-on whose clips stand on the wall in place of all, and its key for them.
    pub fn shown_of(&self) -> Option<(&str, &str)> {
        self.filter.own.as_ref().map(|own| (own.addon.as_str(), own.key.as_str()))
    }

    /// Takes what was read, settles the writes and starts the next one in a frame that does not
    /// draw the page.
    pub fn poll(&mut self, ctx: &Context, view: &mut View<'_>) {
        let now = ctx.input(|input| input.time);
        self.take_news((view.background, view.toasts), now);
        self.poll_write(view, now);
        let changes = std::mem::take(&mut self.head_changes);
        self.issue(changes, view, now, ctx);
        self.out_of_sight(view.background);
    }

    /// The page does not show: no picture of a clip off screen is made meanwhile.
    pub fn out_of_sight(&self, background: &Background) {
        self.thumbs.fill(false, &background.spawner());
    }

    /// The app shows another page: what add-ons have open in this one is closed.
    pub fn left(&mut self, places: &Places) {
        ui::left(&mut self.state, places);
    }

    /// The cards the last frame drew, in drawing order, with their rects.
    pub fn drawn_cards(&self) -> &[DrawnCard] {
        &self.state.grid.drawn
    }

    /// Draws the head's controls (the search and the filter, or the selection bar) into `ui`
    /// from its cursor: the app's head calls it between its name and its status. `painter` draws what
    /// the add-ons have for the selection.
    pub fn show_head(&mut self, ui: &mut Ui, painter: Option<Painter<'_>>) {
        let mut page = self.page().with_places(painter.as_ref().map(|painter| painter.places));
        ui::show_head(ui, &mut page, painter);
        let mut changes = std::mem::take(&mut page.changes);
        self.head_changes.append(&mut changes);
    }

    /// The day it is where the user is.
    pub fn today(&self) -> Day {
        Day::of(self.sources.clock.wall_now(), self.offset_minutes)
    }

    /// One frame's [`Page`] over the page's parts.
    fn page(&mut self) -> Page<'_> {
        let today = self.today();
        Page {
            model: &self.model,
            derived: &mut self.derived,
            filter: &mut self.filter,
            thumbs: &mut self.thumbs,
            state: &mut self.state,
            clips_dir: self.sources.paths.clips_dir(),
            today,
            offset_minutes: self.offset_minutes,
            changes: Vec::new(),
            batch: Vec::new(),
            places: None,
            taken: Taken::default(),
            hand: ui::Hand::Free,
            hovered: None,
            has_wall: false,
            rows: Vec::new(),
            lines: Vec::new(),
            is_covered: false,
        }
    }

    /// Whether the date rail stands at the wall's right (the head keeps clear of it).
    pub fn has_rail(&self) -> bool {
        ui::has_rail(&self.state)
    }

    /// Whether the details panel is open; the app keeps it across starts.
    pub fn is_details_open(&self) -> bool {
        ui::has_details(&self.state)
    }

    /// The page with the details panel open or closed (the app's kept state at start).
    #[must_use]
    pub fn with_details_open(mut self, is_open: bool) -> Self {
        ui::set_details(&mut self.state, is_open);
        self
    }

    /// Where the date rail drew its thumb, marks, lit mark and bubble last frame, while it stands.
    pub fn rail_drawn(&self) -> Option<&ui::RailDrawn> {
        self.state.rail.drawn()
    }

    /// The shots' seam: the day headings say `counts` for their days (`Derived::count_days_as`).
    /// The app never calls it.
    pub fn count_days_as(&mut self, counts: HashMap<Day, usize>) {
        self.derived.count_days_as(counts);
    }

    /// The hover overlay's clip, where it stood and its preview's moment, last frame.
    pub fn overlay(&self) -> Option<(ClipId, egui::Rect, Option<bsp_model::time::TimeSpan>)> {
        ui::overlay(&self.state)
    }

    /// Draws the page into the rest of `ui`.
    pub fn show(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        let ctx = ui.ctx().clone();
        let (pass, now) = (ctx.cumulative_pass_nr(), ctx.input(|input| input.time));
        if !self.has_started {
            self.refresh(view.background);
        }
        if self.shown_in.is_some_and(|last| pass > last + 1) {
            self.state.selection.clear();
        }
        self.shown_in = Some(pass);
        self.take_news((view.background, view.toasts), now);
        self.poll_write(view, now);
        let mut changes = self.take_retries(&ctx, view.background);
        changes.append(&mut self.head_changes);
        self.thumbs.receive(pass, now);
        let places = view.painter.as_ref().map(|painter| painter.places);
        let mut page = self.page().with_places(places);
        ui::show(ui, &mut page, view);
        changes.append(&mut page.changes);
        let batch = std::mem::take(&mut page.batch);
        if !batch.is_empty() {
            batch::log(&self.model, &batch);
            self.batch.add(batch);
        }
        let spawner = view.background.spawner();
        self.thumbs.dispatch(&spawner, &ctx, pass, now);
        self.thumbs.fill(view.may_fill, &spawner);
        self.issue(changes, view, now, &ctx);
    }

    /// Issues a frame's changes and starts the next write.
    fn issue(
        &mut self,
        changes: Vec<(ClipId, Change)>,
        view: &mut View<'_>,
        now: f64,
        ctx: &Context,
    ) {
        if !changes.is_empty() {
            let mut choices = Vec::new();
            for (clip, change) in changes {
                let entry = self.model.entry(clip).filter(|_| change == Change::Delete).cloned();
                let Some(epoch) = self.model.issue(clip, change) else {
                    self.batch.settle(clip, false, (&mut *view.toasts, now));
                    continue;
                };
                let chosen = entry.map(|entry| {
                    let (sender, chosen) = mpsc::sync_channel(1);
                    choices.push((entry, sender));
                    chosen
                });
                self.queue.push_back(Queued { epoch, chosen });
            }
            if !choices.is_empty() {
                view.background.spawner().spawn_kept(move || {
                    for (entry, sender) in choices {
                        // Fails only when the page closed: nothing is deleted then.
                        let _page_closed = sender.try_send(Chosen::now(entry));
                    }
                });
            }
            // The next frame shows the edits, dimmed while they are written.
            ctx.request_repaint();
        }
        self.start_write(view, now);
    }

    /// Takes what the workers read: the page as it shows, the app for a page that counts clips.
    pub fn take_news(&mut self, (background, toasts): (&Background, &mut Toasts), now: f64) {
        self.poll_reads(background);
        let Some(scan) = self.scan.as_mut() else {
            return;
        };
        match scan.task.poll() {
            TaskPoll::Pending => return,
            TaskPoll::Done(found) => {
                let started = scan.started;
                self.scan = None;
                self.model.apply_scan(found, started);
                self.thumbs.look_for_missing();
            }
            TaskPoll::Lost => {
                self.scan = None;
                let folder = open_folder_action(self.sources.paths.clips_dir());
                let ways = WaysOut::new(ToastAction::retry(Id::unique(SCAN_RETRY))).and(folder);
                toasts.error(now, t!("scan.lost", why = LOST.get()), ways);
            }
        }
        if std::mem::take(&mut self.scan_again) {
            self.refresh(background);
        }
    }

    /// Takes the saved clips that were read; one that could not be read asks for a scan.
    fn poll_reads(&mut self, background: &Background) {
        let mut unread = false;
        let (model, thumbs) = (&mut self.model, &self.thumbs);
        self.reads.retain_mut(|read| match read.poll() {
            TaskPoll::Pending => true,
            TaskPoll::Done(Ok(entry)) => {
                model.landed(entry.id, Written::Entry(Box::new(entry)));
                thumbs.look_for_missing();
                false
            }
            TaskPoll::Done(Err(_)) | TaskPoll::Lost => {
                unread = true;
                false
            }
        });
        if unread {
            self.refresh(background);
        }
    }

    /// The Retry the user took on a scan or a write toast; the writes come back as changes.
    fn take_retries(&mut self, ctx: &Context, background: &Background) -> Vec<(ClipId, Change)> {
        if take_retry(ctx, Id::unique(SCAN_RETRY)) {
            self.refresh(background);
        }
        let mut again = Vec::new();
        self.retries.retain(|retry| {
            let is_taken = take_retry(ctx, retry.id);
            if is_taken {
                again.push((retry.clip, retry.change.clone()));
            }
            !is_taken
        });
        again
    }

    fn poll_write(&mut self, view: &mut View<'_>, now: f64) {
        let Some(writing) = self.write.as_ref() else {
            return;
        };
        let result = match writing.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(Failure::Lost),
        };
        let Some(Writing { epoch, clip, change, .. }) = self.write.take() else {
            return;
        };
        let title = self.model.entry(clip).map(|entry| words::title(&entry.sidecar));
        let is_batched = change == Change::Delete && self.batch.holds(clip);
        let done = match (&result, change) {
            (Err(_), _) | (Ok(Written::Entry(_)), Change::Delete) => None,
            (Ok(Written::Deleted), _) => Some(Action::Delete(clip)),
            (Ok(Written::Entry(_)), Change::Favourite(is_favourite)) => {
                Some(Action::Favourite(clip, is_favourite))
            }
            (Ok(Written::Entry(_)), Change::Title(renamed)) => {
                Some(Action::Rename(clip, renamed.trim().to_owned()))
            }
        };
        if let Some(notice) = self.model.settle(epoch, result) {
            self.fail(view, now, notice);
        }
        if is_batched {
            let went = matches!(done, Some(Action::Delete(_)));
            self.batch.settle(clip, went, (&mut *view.toasts, now));
        } else if let Some(Action::Delete(_)) = done {
            let (named, title) = (title.is_some(), title.unwrap_or_default());
            view.toasts.success(now, t!("deleted.one", named, title), None);
        }
        view.actions.extend(done);
    }

    /// Starts the oldest waiting write when none runs. A write whose clip left the disk meanwhile
    /// settles as gone at once.
    fn start_write(&mut self, view: &mut View<'_>, now: f64) {
        while self.write.is_none() {
            let Some(Queued { epoch, chosen }) = self.queue.pop_front() else {
                return;
            };
            let Some(job) = self.model.job(epoch) else {
                let clip = self.model.clip_of(epoch);
                if let Some(notice) = self.model.settle(epoch, Err(Failure::Gone)) {
                    self.fail(view, now, notice);
                }
                if let Some(clip) = clip {
                    self.batch.settle(clip, false, (&mut *view.toasts, now));
                }
                continue;
            };
            let (sender, result) = mpsc::sync_channel(1);
            let writes = Arc::clone(&self.sources.writes);
            let (clip, change) = (job.entry.id, job.change.clone());
            let trigger =
                if self.batch.holds(clip) { Trigger::OwnerSelection } else { Trigger::Owner };
            view.background.spawner().spawn_kept(move || {
                // Fails only when the page closed; the write itself has landed then.
                let _page_closed = sender.try_send(run(writes.as_ref(), &job, (chosen, trigger)));
            });
            self.write = Some(Writing { epoch, clip, change, result });
        }
    }

    /// Toasts a write that was taken back, with the clip's folder and Retry when it can work.
    fn fail(&mut self, view: &mut View<'_>, now: f64, notice: Notice) {
        let folder = notice.folder.unwrap_or_else(|| self.sources.paths.clips_dir().to_path_buf());
        let open = open_folder_action(folder);
        let ways = match notice.retry {
            Some((clip, change)) => {
                let id = Id::unique(("library retry", self.next_retry));
                self.next_retry += 1;
                if self.retries.len() == MAX_VISIBLE {
                    // Its toast was pushed out by the newer ones.
                    self.retries.pop_front();
                }
                self.retries.push_back(Retry { id, clip, change });
                WaysOut::new(ToastAction::retry(id)).and(open)
            }
            None => WaysOut::new(open),
        };
        view.toasts.error(now, notice.text, ways);
    }
}

/// One write on a worker. What the user chose to delete comes from the worker's job before it.
fn run(
    writes: &dyn Writes,
    job: &WriteJob,
    (chosen, trigger): (Option<Receiver<Chosen>>, Trigger<'_>),
) -> Result<Written, Failure> {
    let entry = &job.entry;
    let failure = |error: std::io::Error| Failure::of(&error);
    let written = |entry: ClipEntry| Written::Entry(Box::new(entry));
    match &job.change {
        Change::Favourite(is_favourite) => {
            writes.set_favourite(entry, *is_favourite).map(written).map_err(failure)
        }
        Change::Title(title) => writes.rename(entry, title).map(written).map_err(failure),
        Change::Delete => {
            let chosen = chosen.and_then(|own| own.recv().ok()).ok_or(Failure::Lost)?;
            let outcome = writes.delete(&chosen, trigger).map_err(failure)?;
            if outcome.deleted.contains(&entry.id) {
                return Ok(Written::Deleted);
            }
            let reason = outcome.kept_reason(entry.id).cloned();
            let unsaid = || KeptReason::Failed("the clip was not deleted".to_owned());
            Err(Failure::Kept(reason.unwrap_or_else(unsaid)))
        }
    }
}
