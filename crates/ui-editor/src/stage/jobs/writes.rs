//! The writes to a clip's own files: rename, the favourite, labels, its own overlay with the files of its
//! pictures, the removal of its input data, the cut of its video and the delete.
//!
//! They run one at a time in the order the user made them, each on the entry the previous one left (a
//! rename moves the files the next write touches), so no write undoes another (UW-05).

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use bsp_i18n::Kept;
use bsp_model::clip::overlay::films::FilmId;
use bsp_model::clip::{InputOverlay, Label, Sidecar};
use bsp_model::ids::ClipId;
use bsp_store::library::{self, ClipEntry, DeleteOutcome, KeptReason, Trigger};
use ui_base::runtime::Spawner;

use super::{ClipFiles, Done, write_sentence};
use crate::logic::export::CutPlan;

/// What a write to a clip's own files does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Rename(String),
    /// Into the favourites, or out of them.
    Favourite(bool),
    /// "Trim this clip": the clip's video cut down to the kept part.
    Cut(CutPlan),
    Label(Label),
    /// Deleted for good, after the label, if any.
    Delete(Option<Label>),
    /// The clip's own overlay; `None` takes it away, and the clip follows its game's again.
    Overlay(Option<Box<InputOverlay>>),
    /// The files of these pictures go, unless the clip's look names one again.
    Films(Vec<FilmId>),
    /// "Remove input data": the clip's companion file goes.
    RemoveInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Rename,
    Favourite,
    Cut,
    Label,
    Delete,
    Overlay,
    Films,
    RemoveInput,
}

impl Op {
    fn kind(&self) -> OpKind {
        match self {
            Self::Rename(_) => OpKind::Rename,
            Self::Favourite(_) => OpKind::Favourite,
            Self::Cut(_) => OpKind::Cut,
            Self::Label(_) => OpKind::Label,
            Self::Delete(_) => OpKind::Delete,
            Self::Overlay(_) => OpKind::Overlay,
            Self::Films(_) => OpKind::Films,
            Self::RemoveInput => OpKind::RemoveInput,
        }
    }
}

pub enum Written {
    Entry(Box<ClipEntry>),
    Deleted(DeleteOutcome),
    /// The files were not those the user had seen, so nothing was deleted; the clip as it is now, for
    /// their next yes.
    Changed(Box<ClipEntry>),
}

/// The writes to clips' own files, one at a time (module doc).
pub struct Writes {
    files: Arc<dyn ClipFiles>,
    /// Those that wait for their turn.
    queue: VecDeque<(ClipId, Op)>,
    is_busy: bool,
    /// The newest entry of each clip with writes queued or running.
    latest: HashMap<ClipId, ClipEntry>,
}

impl Writes {
    /// No writes yet; each goes through `files`.
    pub fn new(files: Arc<dyn ClipFiles>) -> Self {
        Self { files, queue: VecDeque::new(), is_busy: false, latest: HashMap::new() }
    }

    /// Queues `op` on the clip of `entry`.
    pub fn push(&mut self, entry: &ClipEntry, op: Op, jobs: (&Spawner, &Sender<Done>)) {
        self.latest.entry(entry.id).or_insert_with(|| entry.clone());
        self.queue.push_back((entry.id, op));
        self.next(jobs);
    }

    /// Takes the result of the running write: the newest entry of its clip is the one it left.
    pub fn finished(
        &mut self,
        id: ClipId,
        result: &Result<Written, Kept>,
        jobs: (&Spawner, &Sender<Done>),
    ) {
        self.is_busy = false;
        match result {
            Ok(Written::Entry(entry)) => {
                self.latest.insert(id, ClipEntry::clone(entry));
            }
            Ok(Written::Deleted(_) | Written::Changed(_)) | Err(_) => {
                // A failed write leaves the next ones of this clip without a known state.
                self.queue.retain(|(queued, _)| *queued != id);
            }
        }
        if !self.queue.iter().any(|(queued, _)| *queued == id) {
            self.latest.remove(&id);
        }
        self.next(jobs);
    }

    pub fn is_busy(&self) -> bool {
        self.is_busy || !self.queue.is_empty()
    }

    fn next(&mut self, (spawner, done): (&Spawner, &Sender<Done>)) {
        if self.is_busy {
            return;
        }
        let Some((id, op)) = self.queue.pop_front() else { return };
        let Some(entry) = self.latest.get(&id).cloned() else { return };
        self.is_busy = true;
        let (done, files) = (done.clone(), Arc::clone(&self.files));
        spawner.spawn_kept(move || {
            let kind = op.kind();
            let result = write(&entry, op, files.as_ref());
            // The editor is gone when nobody listens; the write is on disk either way.
            let _editor_gone = done.send(Done::Wrote { id, op: kind, result });
        });
    }
}

fn write(entry: &ClipEntry, op: Op, files: &dyn ClipFiles) -> Result<Written, Kept> {
    let labelled = |entry: &ClipEntry, label: Option<Label>| match label {
        Some(label) => {
            files.update_sidecar(entry, &mut |sidecar| sidecar.labels.push(label.clone()))
        }
        None => Ok(entry.clone()),
    };
    let written = |entry: ClipEntry| Written::Entry(Box::new(entry));
    let result = match op {
        Op::Rename(title) => files.rename(entry, &title).map(written),
        Op::Favourite(is_favourite) => files
            .update_sidecar(entry, &mut |sidecar| sidecar.favourite = is_favourite)
            .map(written),
        // The cut words its own failures: they come from the trim, the check or the swap.
        Op::Cut(plan) => return files.cut(entry, &plan).map(written),
        Op::Label(label) => labelled(entry, Some(label)).map(written),
        Op::Overlay(overlay) => {
            let given = overlay.as_ref().map(|own| files.give_films(entry, &own.films));
            given.unwrap_or(Ok(())).and_then(|()| {
                let change = &mut |sidecar: &mut Sidecar| {
                    sidecar.overlay = overlay.as_deref().cloned();
                };
                files.update_sidecar(entry, change).map(written)
            })
        }
        Op::Films(gone) => files.remove_films(entry, &gone).map(written),
        Op::RemoveInput => files.remove_input(entry).map(written),
        // The entry is the one the user saw, or what their own writes since made of it.
        Op::Delete(label) => labelled(entry, label)
            .and_then(|_| files.delete(entry, Trigger::Owner))
            .map(|outcome| match outcome.kept_reason(entry.id) {
                Some(KeptReason::Changed) => library::read_listed(&entry.video_path)
                    .map_or(Written::Deleted(outcome), |now| Written::Changed(Box::new(now))),
                _ => Written::Deleted(outcome),
            }),
    };
    result.map_err(|error| write_sentence(&error))
}
