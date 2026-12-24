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
//! - The user's collections live in the page's [`Shelf`]: read with the first scan, saved after
//!   each change; a hand add or remove is one more of the clip's writes (`Change::Membership`),
//!   shown at once and taken back with its toast when it fails.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use bsp_model::clip::tags::TagIndex;
use bsp_model::collection::{CollectionId, Collections};
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::library::view::tag_index;
use bsp_store::library::{self, ClipEntry, KeptReason, LibraryScan, ScanNote, Trigger};
use egui::{Context, Id, Ui};
use ui_base::platform::open_folder_action;
use ui_base::runtime::{Background, LOST, Task, TaskPoll};
use ui_theme::toasts::{MAX_VISIBLE, ToastAction, Toasts, WaysOut, take_retry};

use crate::logic::derived::Derived;
use crate::logic::filter::Filter;
use crate::logic::words::{self, Day};
use crate::logic::{Change, Epoch, Failure, Model, Notice, WriteJob, Written};
use crate::shelf::Shelf;
use crate::sources::Sources;
use crate::thumbs::ThumbStore;
use crate::ui::{self, Action, DrawnCard, Page, View, ViewState};

/// The Retry of a scan that stopped.
const SCAN_RETRY: &str = "library scan retry";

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
    queue: VecDeque<Epoch>,
    write: Option<Writing>,
    /// The changes the standing error toasts offer to try again.
    retries: VecDeque<Retry>,
    next_retry: u64,
    offset_minutes: i32,
    /// The delete of several clips under way (module doc).
    batch: Option<Batch>,
    /// The last pass the page showed in.
    shown_in: Option<u64>,
    /// The library's tags by use, and the model version they were counted at.
    tags: (Option<u64>, Arc<TagIndex>),
    /// The changes the head asked for (the selection bar), issued with the page's next frame.
    head_changes: Vec<(ClipId, Change)>,
    /// The user's collections (module doc).
    shelf: Shelf,
}

/// A delete of several clips: those whose write has not settled, and how many went.
struct Batch {
    waiting: Vec<ClipId>,
    moved: usize,
}

struct Scan {
    task: Task<LibraryScan>,
    started: u64,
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
            batch: None,
            shown_in: None,
            tags: (None, Arc::default()),
            head_changes: Vec::new(),
            shelf: Shelf::default(),
        }
    }

    /// Reads the library again: when a clip was saved, a file changed or the app came back to
    /// the front. A refresh asked for while a scan runs follows it.
    pub fn refresh(&mut self, background: &Background) {
        self.has_started = true;
        self.shelf.load(&self.sources.paths, background);
        self.offset_minutes = (self.sources.utc_offset_minutes)();
        if self.scan.is_some() {
            self.scan_again = true;
            return;
        }
        let started = self.model.scan_started();
        let paths = self.sources.paths.clone();
        self.scan = Some(Scan { task: background.spawn(move || library::scan(&paths)), started });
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

    /// A clip another part of the app wrote (the editor's trimmed copy, its changes to a clip):
    /// it shows as written at once.
    pub fn put(&mut self, entry: ClipEntry) {
        self.model.landed(entry.id, Written::Entry(Box::new(entry)));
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

    /// The clips whose video is on this PC, newest first: what retention plans with and the
    /// storage figures count (a clip only on a copy is neither).
    pub fn entries_here(&self) -> Vec<ClipEntry> {
        let model = &self.model;
        model.shown().iter().filter(|entry| model.is_here(entry.id)).cloned().collect()
    }

    /// The pixels of the picture `id`'s card shows; `None` while it has none.
    pub fn picture_size(&self, id: ClipId) -> Option<[usize; 2]> {
        self.thumbs.picture_size(id)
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
    pub fn entries(&self) -> &[ClipEntry] {
        self.model.shown()
    }

    pub fn entry(&self, id: ClipId) -> Option<&ClipEntry> {
        self.model.entry(id)
    }

    /// The clips before and after `id` in the page's order: the editor's previous and next.
    pub fn neighbours(&self, id: ClipId) -> (Option<ClipId>, Option<ClipId>) {
        self.derived.neighbours(&self.model, id)
    }

    /// Where `id` stands in the page's order and filter, from 1, and how many clips the page
    /// shows: the viewer's "3 of 42". `None` for a clip the page does not show.
    pub fn position(&self, id: ClipId) -> Option<(usize, usize)> {
        let shown = self.model.shown();
        let order = self.derived.order();
        let place = order.iter().position(|&index| shown.get(index).is_some_and(|e| e.id == id))?;
        Some((place + 1, order.len()))
    }

    /// The files the last scan skipped, for the app's activity log.
    pub fn notes(&self) -> &[ScanNote] {
        self.model.notes()
    }

    /// Whether the first scan is still running.
    pub fn is_loading(&self) -> bool {
        !self.model.is_scanned()
    }

    /// Whether a write of the clip still runs: the editor keeps its edits off meanwhile.
    pub fn is_pending(&self, id: ClipId) -> bool {
        self.model.is_pending(id)
    }

    /// Whether a scan, a write or a picture still runs or waits.
    pub fn is_busy(&self) -> bool {
        self.scan.is_some()
            || !self.reads.is_empty()
            || self.write.is_some()
            || !self.queue.is_empty()
            || self.thumbs.is_busy()
            || self.shelf.is_busy()
    }

    /// The user's collections as the page holds them.
    pub fn collections(&self) -> &Collections {
        self.shelf.collections()
    }

    /// The collections `id` is in by the user's hand, by path ("Highlights / Aces"), for the
    /// Viewer's details; empty for a clip the page does not hold.
    pub fn collections_of(&self, id: ClipId) -> Vec<(CollectionId, String)> {
        let collections = self.shelf.collections();
        let Some(entry) = self.model.entry(id) else {
            return Vec::new();
        };
        let held = bsp_model::collection::member::cleaned(&entry.sidecar.collections, collections);
        held.into_iter().map(|held| (held, collections.path_name(held))).collect()
    }

    /// Shared snapshots for the open clip. New allocations only follow library edits.
    pub fn viewer_tags(&self) -> Arc<TagIndex> {
        Arc::clone(&self.tags.1)
    }

    pub fn viewer_collections(&self) -> Option<Arc<Collections>> {
        self.shelf.known()
    }

    /// The viewer uses the same membership queue and definition writer as the wall.
    pub fn collect_clip(
        &mut self,
        clip: ClipId,
        edit: bsp_model::collection::Edit,
    ) -> Result<(), String> {
        if let bsp_model::collection::Edit::Add(id) = edit {
            let at = self.sources.clock.wall_now();
            self.shelf.change(|tree| tree.mark_used(id, at)).map_err(|why| why.to_string())?;
        }
        self.head_changes.push((clip, Change::Membership(edit)));
        Ok(())
    }

    /// Resolve a typed path against the current tree, then add only after creation succeeds.
    pub fn collect_new(&mut self, clip: ClipId, path: &str) -> Result<(), String> {
        let target =
            crate::logic::collections::quick::create_target(self.shelf.collections(), path);
        let Some((parent, name)) = target else {
            return Err("Choose an existing collection or enter a new name.".to_owned());
        };
        if parent.is_none() && path.contains('/') {
            return Err("Choose an existing parent collection before the slash.".to_owned());
        }
        let clock = self.sources.clock.as_ref();
        let id = self
            .shelf
            .change(|tree| tree.create(clock, &name, parent))
            .map_err(|why| why.to_string())?;
        self.collect_clip(clip, bsp_model::collection::Edit::Add(id))
    }

    /// Whether the collections rail stands open, and the collections whose wall leaves out
    /// their sub-collections: the app keeps both across starts.
    pub fn rail_state(&self) -> (bool, Vec<CollectionId>) {
        ui::rail_state(&self.state)
    }

    /// The page with the rail and the collections' switches as the app kept them.
    #[must_use]
    pub fn with_rail(mut self, is_open: bool, without_subs: Vec<CollectionId>) -> Self {
        ui::set_rail(&mut self.state, is_open, without_subs);
        self
    }

    /// Draws what the page shows over another view (the quick-add popover over the Viewer):
    /// the app calls it after that view, in each frame the page itself is not drawn.
    pub fn show_over(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|input| input.time);
        self.poll_write(view, now);
        self.shelf.poll(view.toasts, now);
        let mut changes = std::mem::take(&mut self.head_changes);
        let mut page = self.page();
        ui::show_over(ui, &mut page, view);
        changes.append(&mut page.changes);
        self.issue(changes, view, now, &ctx);
    }

    /// The cards the last frame drew, in drawing order, with their rects.
    pub fn drawn_cards(&self) -> &[DrawnCard] {
        &self.state.grid.drawn
    }

    /// Draws the head's controls (the search and the filter, or the selection bar) into `ui`
    /// from its cursor: the app's head calls it between its name and its status.
    pub fn show_head(&mut self, ui: &mut Ui) {
        self.count_tags();
        let mut page = self.page();
        ui::show_head(ui, &mut page);
        let mut changes = std::mem::take(&mut page.changes);
        self.head_changes.append(&mut changes);
    }

    /// One frame's [`Page`] over the page's parts; the collections' index is brought up to
    /// date first (`crate::logic::collections::Index::update`, once per change).
    fn page(&mut self) -> Page<'_> {
        let now = self.sources.clock.wall_now();
        let today = Day::of(now, self.offset_minutes);
        self.shelf.update_index(&self.model, today, now);
        Page {
            model: &self.model,
            derived: &mut self.derived,
            filter: &mut self.filter,
            thumbs: &mut self.thumbs,
            state: &mut self.state,
            tags: &self.tags.1,
            clips_dir: self.sources.paths.clips_dir(),
            today,
            offset_minutes: self.offset_minutes,
            changes: Vec::new(),
            batch: Vec::new(),
            shelf: &mut self.shelf,
            clock: self.sources.clock.as_ref(),
            now,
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

    fn count_tags(&mut self) {
        let version = self.model.version();
        if self.tags.0 != Some(version) {
            self.tags = (Some(version), Arc::new(tag_index(self.model.shown())));
        }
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
        self.count_tags();
        self.thumbs.receive(pass, now);
        let mut page = self.page();
        ui::show(ui, &mut page, view);
        changes.append(&mut page.changes);
        let batch = std::mem::take(&mut page.batch);
        if !batch.is_empty() {
            log_batch(&self.model, &batch);
            self.batch = Some(Batch { waiting: batch, moved: 0 });
        }
        let spawner = view.background.spawner();
        self.thumbs.dispatch(&spawner, &ctx, pass, now);
        let model = &self.model;
        self.thumbs.backfill(&spawner, model.shown(), |id| model.is_here(id));
        self.issue(changes, view, now, &ctx);
    }

    /// Issues a frame's changes, starts the next write and saves the collections after a
    /// change of them.
    fn issue(
        &mut self,
        changes: Vec<(ClipId, Change)>,
        view: &mut View<'_>,
        now: f64,
        ctx: &Context,
    ) {
        self.shelf.save(&self.sources.collections, view.background);
        if !changes.is_empty() {
            for (clip, change) in changes {
                match self.model.issue(clip, change) {
                    Some(epoch) => self.queue.push_back(epoch),
                    None => self.settled_in_batch(clip, false, view, now),
                }
            }
            // The next frame shows the edits, dimmed while they are written.
            ctx.request_repaint();
        }
        self.start_write(view, now);
    }

    /// Takes what the workers read: the page as it shows, the app for a page that counts clips.
    pub fn take_news(&mut self, (background, toasts): (&Background, &mut Toasts), now: f64) {
        self.poll_reads(background);
        self.shelf.poll(toasts, now);
        let Some(scan) = self.scan.as_mut() else {
            return;
        };
        match scan.task.poll() {
            TaskPoll::Pending => return,
            TaskPoll::Done(found) => {
                let started = scan.started;
                self.scan = None;
                self.model.apply_scan(found, started);
            }
            TaskPoll::Lost => {
                self.scan = None;
                let folder = open_folder_action(self.sources.paths.clips_dir());
                let ways = WaysOut::new(ToastAction::retry(Id::unique(SCAN_RETRY))).and(folder);
                toasts.error(now, format!("Could not read the clips folder. {LOST}"), ways);
            }
        }
        if std::mem::take(&mut self.scan_again) {
            self.refresh(background);
        }
    }

    /// Takes the saved clips that were read; one that could not be read asks for a scan.
    fn poll_reads(&mut self, background: &Background) {
        let mut unread = false;
        let model = &mut self.model;
        self.reads.retain_mut(|read| match read.poll() {
            TaskPoll::Pending => true,
            TaskPoll::Done(Ok(entry)) => {
                model.landed(entry.id, Written::Entry(Box::new(entry)));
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
        let is_batched = change == Change::Delete && self.is_batched(clip);
        let done = match (&result, change) {
            (Err(_), _)
            | (Ok(Written::Entry(_)), Change::Delete | Change::Tags(_) | Change::Membership(_)) => {
                None
            }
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
            self.settled_in_batch(clip, matches!(done, Some(Action::Delete(_))), view, now);
        } else if let Some(Action::Delete(_)) = done {
            let clip = title
                .map_or_else(|| "the clip".to_owned(), |title| format!("\u{201c}{title}\u{201d}"));
            view.toasts.success(now, format!("Deleted {clip} permanently."), None);
        }
        view.actions.extend(done);
    }

    /// Starts the oldest waiting write when none runs. A write whose clip left the disk meanwhile
    /// settles as gone at once.
    fn start_write(&mut self, view: &mut View<'_>, now: f64) {
        while self.write.is_none() {
            let Some(epoch) = self.queue.pop_front() else {
                return;
            };
            let Some(job) = self.model.job(epoch) else {
                let clip = self.model.clip_of(epoch);
                if let Some(notice) = self.model.settle(epoch, Err(Failure::Gone)) {
                    self.fail(view, now, notice);
                }
                if let Some(clip) = clip {
                    self.settled_in_batch(clip, false, view, now);
                }
                continue;
            };
            let (sender, result) = mpsc::sync_channel(1);
            let writes = Seams { sources: self.sources.clone(), known: self.shelf.known() };
            let (clip, change) = (job.entry.id, job.change.clone());
            let trigger =
                if self.is_batched(clip) { Trigger::OwnerSelection } else { Trigger::Owner };
            view.background.spawner().spawn_kept(move || {
                // Fails only when the page closed; the write itself has landed then.
                let _page_closed = sender.try_send(run(&writes, &job, trigger));
            });
            self.write = Some(Writing { epoch, clip, change, result });
        }
    }

    fn is_batched(&self, clip: ClipId) -> bool {
        self.batch.as_ref().is_some_and(|batch| batch.waiting.contains(&clip))
    }

    /// A clip of the batch delete settled (`moved` when it went, else it left its own notice);
    /// once none waits, one toast says how many went.
    fn settled_in_batch(&mut self, clip: ClipId, moved: bool, view: &mut View<'_>, now: f64) {
        let Some(batch) = self.batch.as_mut() else {
            return;
        };
        let before = batch.waiting.len();
        batch.waiting.retain(|waiting| *waiting != clip);
        if batch.waiting.len() == before {
            return;
        }
        batch.moved += usize::from(moved);
        if !batch.waiting.is_empty() {
            return;
        }
        let moved = batch.moved;
        self.batch = None;
        let text = match moved {
            0 => return,
            1 => "Deleted 1 clip permanently.".to_owned(),
            _ => format!("Deleted {moved} clips permanently."),
        };
        view.toasts.success(now, text, None);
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

/// The one summary line of a selection's delete (bsp-store's module doc, Log); the clips follow one
/// by one with [`Trigger::OwnerSelection`].
fn log_batch(model: &Model, clips: &[ClipId]) {
    let size = clips
        .iter()
        .filter_map(|&id| model.entry(id))
        .fold(ByteSize::ZERO, |sum, entry| sum.saturating_add(entry.size));
    library::log_delete_summary(clips.len(), size, Trigger::Owner);
}

/// What a write on a worker writes through: the page's seams and the collections as they were
/// when it started (`Shelf::known`).
struct Seams {
    sources: Sources,
    known: Option<Arc<Collections>>,
}

/// One write on a worker.
fn run(seams: &Seams, job: &WriteJob, trigger: Trigger<'_>) -> Result<Written, Failure> {
    let entry = &job.entry;
    let failure = |error: std::io::Error| Failure::of(&error);
    let written = |entry: ClipEntry| Written::Entry(Box::new(entry));
    let (writes, known) = (seams.sources.writes.as_ref(), seams.known.as_deref());
    match &job.change {
        Change::Favourite(is_favourite) => {
            writes.set_favourite(entry, *is_favourite, known).map(written).map_err(failure)
        }
        Change::Title(title) => writes.rename(entry, title, known).map(written).map_err(failure),
        Change::Tags(tags) => writes.set_tags(entry, tags, known).map(written).map_err(failure),
        Change::Membership(edit) => {
            let Some(known) = known else {
                return Err(Failure::Other("the collections are not read yet".to_owned()));
            };
            let collections = seams.sources.collections.as_ref();
            collections.edit_membership(entry, *edit, known).map(written).map_err(failure)
        }
        Change::Delete => match writes.delete(entry, trigger) {
            Ok(outcome) if outcome.deleted.contains(&entry.id) => Ok(Written::Deleted),
            Ok(outcome) => {
                let reason = outcome.kept_reason(entry.id).cloned();
                let unsaid = || KeptReason::Failed("the clip was not deleted".to_owned());
                Err(Failure::Kept(reason.unwrap_or_else(unsaid)))
            }
            Err(error) => Err(failure(error)),
        },
    }
}
