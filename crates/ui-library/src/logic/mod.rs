//! The page's model: the library as the last scan found it, the user's edits on top, and the pure
//! views drawn from both ([`derived`], [`filter`], [`words`]). No egui here.
//!
//! # Optimistic edits and the write epoch (UW-05)
//!
//! A favourite, a rename or a delete shows at once ([`Model::issue`]): [`Model::shown`] is the
//! known disk state with every waiting edit applied, and [`Model::is_pending`] dims the clip until
//! its write settles. A write that fails is taken back and leaves a [`Notice`] naming the clip
//! and the reason (UW-03); one that lands updates the known disk state.
//!
//! A scan reads the disk while writes may land, so its result can be older than an edit. Every
//! scan start and every settled write takes the next tick of one counter: a settled write whose
//! tick is later than the scan's start may be missing from the scan, so [`Model::apply_scan`]
//! lays it over the scan again; one that settled before the scan started is in it and is let go.
//! Waiting writes are laid over every scan. A rename followed by a stale refresh therefore keeps
//! the new name, and a deleted clip never comes back from a scan that still listed it.
//!
//! # Clips only on a copy
//!
//! A clip whose video left this PC while a copy stands for it
//! (`bsp_store::library::LibraryScan::remote_only`) is shown like any other: its card, title, tags
//! and favourite are sidecar edits. [`Model::is_here`] says whether its video is on this PC, and
//! [`Model::place`] where the clip is; the view marks it, filters by it and opens it through the
//! add-on that serves it ([`place`]).
//!
//! # Clips from elsewhere
//!
//! A clip the recorder saved, or one the editor wrote or deleted, comes in through
//! [`Model::landed`] without a scan of the folder. It takes a tick like a settled write and is
//! laid over a scan that started before it, so a scan that ran meanwhile neither hides a new
//! clip nor brings a deleted one back.
//!
//! # One entry of each clip
//!
//! A library holds thousands of clips, and a frame that copies or compares all of them comes late. The
//! model, its views and the app share each [`ClipEntry`], so a list of all clips costs a pointer each,
//! and only a clip that changes is copied. What a scan needs each clip for it does on its worker
//! ([`Found::of`]): the clips it found as they were stay the entries they were.

pub mod best;
pub mod choices;
pub mod derived;
pub mod filter;
pub mod groups;
pub mod lines;
pub mod moment;
pub mod place;
pub mod selection;
pub mod upload;
pub mod words;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_i18n::t;
use bsp_model::clip::ClipPlace;
use bsp_model::ids::ClipId;
use bsp_store::library::view::sort_newest_first;
use bsp_store::library::{ClipEntry, KeptReason, LibraryScan, ScanNote};

/// The stamp of one write, in the order the user gave them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Epoch(u64);

/// What the user changed on a clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Favourite(bool),
    Title(String),
    /// The clip as the user saw it when they were asked: its files go and no others, however long this
    /// waits and whatever the library has read since (`bsp_store::library::delete_clips`).
    Delete(Arc<ClipEntry>),
}

/// What a write left on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    /// The entry as the disk holds it now (a rename moves its files); boxed, as a sidecar is
    /// large next to a delete.
    Entry(Box<ClipEntry>),
    /// Its files are deleted for good.
    Deleted,
}

/// Why a write failed, in the words the notice uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A clip of that name is already in the folder.
    Exists,
    /// The clip's files were moved or deleted outside the app.
    Gone,
    /// Windows denied the access, mostly because another program holds the file.
    Denied,
    /// The title has no character a file name can use.
    BadTitle,
    /// The delete left the clip in place, for this reason.
    Kept(KeptReason),
    /// Another part of the app needs the clip as it is; its own sentence why.
    Busy(String),
    /// The write's worker stopped before it reported.
    Lost,
    Other(String),
}

impl Failure {
    pub fn of(error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::AlreadyExists => Self::Exists,
            io::ErrorKind::NotFound => Self::Gone,
            io::ErrorKind::PermissionDenied => Self::Denied,
            io::ErrorKind::InvalidInput => Self::BadTitle,
            io::ErrorKind::ResourceBusy if error.get_ref().is_some() => {
                Self::Busy(error.to_string())
            }
            _ => Self::Other(error.to_string()),
        }
    }

    /// The reason as a plain sentence (UW-03).
    pub fn reason(&self) -> String {
        match self {
            Self::Exists => t!("why.exists").to_owned(),
            Self::Gone => t!("why.gone").to_owned(),
            Self::Denied => t!("why.denied").to_owned(),
            Self::BadTitle => t!("why.bad_title").to_owned(),
            Self::Kept(KeptReason::NoStandingCopy) => t!("why.no_copy").to_owned(),
            Self::Kept(KeptReason::Failed(_)) => t!("why.kept").to_owned(),
            Self::Kept(KeptReason::Changed) => t!("why.changed").to_owned(),
            Self::Kept(KeptReason::Away) => t!("why.away").to_owned(),
            Self::Busy(why) => why.clone(),
            Self::Lost => t!("why.lost").to_owned(),
            Self::Other(detail) => t!("why.other", detail),
        }
    }

    /// Whether the same write can succeed later without the user changing anything. A delete of a clip
    /// that changed needs a new yes.
    pub fn can_retry(&self) -> bool {
        matches!(
            self,
            Self::Denied
                | Self::Kept(KeptReason::Failed(_) | KeptReason::Away)
                | Self::Lost
                | Self::Other(_)
        )
    }
}

/// A write that failed and was taken back: the notice's sentence, the clip's folder and the
/// change to try again when that can work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub folder: Option<PathBuf>,
    pub retry: Option<(ClipId, Change)>,
}

/// A write to run: the clip as the disk holds it when the write starts, or for a delete as the user saw it.
#[derive(Clone, Debug)]
pub struct WriteJob {
    pub epoch: Epoch,
    pub entry: Arc<ClipEntry>,
    pub change: Change,
}

struct Edit {
    epoch: Epoch,
    id: ClipId,
    change: Change,
    state: State,
}

enum State {
    Waiting,
    /// `was` is the clip before it.
    Settled {
        tick: u64,
        was: Option<Arc<ClipEntry>>,
        written: Written,
    },
}

/// A clip written or removed elsewhere (module doc, Clips from elsewhere).
struct Landed {
    tick: u64,
    id: ClipId,
    written: Written,
}

/// What a scan found, as the model takes it (module doc, One entry of each clip).
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// Newest first.
    entries: Vec<Arc<ClipEntry>>,
    remote: HashSet<ClipId>,
    notes: Vec<ScanNote>,
}

impl Found {
    /// What `scan` found, where the model has `known` ([`Model::known`]).
    pub fn of(scan: LibraryScan, known: &[Arc<ClipEntry>]) -> Self {
        let remote = scan.remote_only.iter().map(|entry| entry.id).collect();
        let known: HashMap<ClipId, &Arc<ClipEntry>> =
            known.iter().map(|entry| (entry.id, entry)).collect();
        let shared = |entry: ClipEntry| match known.get(&entry.id) {
            Some(same) if ***same == entry => Arc::clone(same),
            _ => Arc::new(entry),
        };
        let mut entries: Vec<_> =
            scan.entries.into_iter().chain(scan.remote_only).map(shared).collect();
        sort_newest_first(&mut entries);
        Self { entries, remote, notes: scan.notes }
    }
}

/// The library as the page knows it.
#[derive(Default)]
pub struct Model {
    /// The disk as known: the last scan with the writes it may have missed.
    base: Vec<Arc<ClipEntry>>,
    edits: Vec<Edit>,
    landed: Vec<Landed>,
    /// `base` with the waiting edits applied, newest first, and the place of each clip in it.
    shown: Vec<Arc<ClipEntry>>,
    places: HashMap<ClipId, usize>,
    pending: HashSet<ClipId>,
    /// The clips of `base` whose video is not on this PC (module doc, Clips only on a copy).
    remote: HashSet<ClipId>,
    /// The files the last scan left out, and those of them nobody was told of yet.
    notes: Vec<ScanNote>,
    left_out: Vec<ScanNote>,
    version: u64,
    tick: u64,
    next_epoch: u64,
    is_scanned: bool,
}

impl Model {
    /// The clips to show, newest first.
    pub fn shown(&self) -> &[Arc<ClipEntry>] {
        &self.shown
    }

    pub fn entry(&self, id: ClipId) -> Option<&ClipEntry> {
        self.shared(id).map(AsRef::as_ref)
    }

    /// The entry of the clip `id` for whoever keeps it as it is now.
    pub fn shared(&self, id: ClipId) -> Option<&Arc<ClipEntry>> {
        self.shown.get(*self.places.get(&id)?)
    }

    /// Rises whenever [`Self::shown`] or the pending set changes.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Whether a first scan arrived.
    pub fn is_scanned(&self) -> bool {
        self.is_scanned
    }

    /// Whether the video of `id` is on this PC (module doc, Clips only on a copy).
    pub fn is_here(&self, id: ClipId) -> bool {
        !self.remote.contains(&id)
    }

    /// The clips whose video is not on this PC.
    pub fn remote(&self) -> &HashSet<ClipId> {
        &self.remote
    }

    /// Where `entry` is; `None` for a clip that is nowhere whole.
    pub fn place(&self, entry: &ClipEntry) -> Option<ClipPlace> {
        ClipPlace::of(self.is_here(entry.id), &entry.sidecar.copies)
    }

    /// The files the scans left out, each once as long as it stays so.
    pub fn take_left_out(&mut self) -> Vec<ScanNote> {
        std::mem::take(&mut self.left_out)
    }

    /// Whether a write of the clip still runs.
    pub fn is_pending(&self, id: ClipId) -> bool {
        self.pending.contains(&id)
    }

    /// Records the user's change and shows it at once. `None` when the clip is not shown or is
    /// being deleted already.
    pub fn issue(&mut self, id: ClipId, change: Change) -> Option<Epoch> {
        let is_deleting = self
            .edits
            .iter()
            .filter(|e| e.id == id && matches!(e.state, State::Waiting))
            .any(|e| matches!(e.change, Change::Delete(_)));
        if is_deleting || self.entry(id).is_none() {
            return None;
        }
        let epoch = Epoch(self.next_epoch);
        self.next_epoch += 1;
        self.edits.push(Edit { epoch, id, change, state: State::Waiting });
        self.recompute();
        Some(epoch)
    }

    /// The write of `epoch` with the clip as the disk holds it now; `None` when the edit is gone
    /// or the clip left the disk meanwhile.
    pub fn job(&self, epoch: Epoch) -> Option<WriteJob> {
        let edit = self.edits.iter().find(|e| e.epoch == epoch)?;
        let known = self.base.iter().find(|e| e.id == edit.id)?;
        let entry = if let Change::Delete(seen) = &edit.change { seen } else { known };
        Some(WriteJob { epoch, entry: Arc::clone(entry), change: edit.change.clone() })
    }

    /// The clip the edit of `epoch` changes, while it is known.
    pub fn clip_of(&self, epoch: Epoch) -> Option<ClipId> {
        self.edits.iter().find(|e| e.epoch == epoch).map(|e| e.id)
    }

    /// The write of `epoch` ended: a success becomes the known disk state, a failure is taken
    /// back and returns its notice.
    pub fn settle(&mut self, epoch: Epoch, result: Result<Written, Failure>) -> Option<Notice> {
        let at = self.edits.iter().position(|e| e.epoch == epoch)?;
        match result {
            Ok(written) => {
                self.tick += 1;
                let id = self.edits.get(at)?.id;
                let was = self.base.iter().find(|own| own.id == id).cloned();
                apply_written(&mut self.base, id, &written);
                // A delete they chose before it was through goes along with it.
                for edit in &mut self.edits {
                    if let Change::Delete(seen) = &mut edit.change
                        && let Some(now) = renamed(seen, was.as_deref(), &written)
                    {
                        *seen = now;
                    }
                }
                let edit = self.edits.get_mut(at)?;
                edit.state = State::Settled { tick: self.tick, was, written };
                self.recompute();
                None
            }
            Err(failure) => {
                let edit = self.edits.remove(at);
                let known = self.base.iter().find(|e| e.id == edit.id);
                let title = known.map(|entry| words::title(&entry.sidecar));
                let folder = known.and_then(|entry| entry.video_path.parent()).map(PathBuf::from);
                let text = failed(&edit.change, title, &failure.reason());
                let retry = failure.can_retry().then_some((edit.id, edit.change));
                self.recompute();
                Some(Notice { text, folder, retry })
            }
        }
    }

    /// The clip that the user saw as `seen`, when a write of their own gave it another name since.
    pub fn renamed(&self, seen: &ClipEntry) -> Option<Arc<ClipEntry>> {
        self.edits.iter().find_map(|edit| match &edit.state {
            State::Settled { was, written, .. } => renamed(seen, was.as_deref(), written),
            State::Waiting => None,
        })
    }

    /// A clip written (`Written::Entry`) or removed (`Written::Deleted`) elsewhere: it is the
    /// known disk state at once (module doc, Clips from elsewhere).
    pub fn landed(&mut self, id: ClipId, written: Written) {
        self.tick += 1;
        apply_written(&mut self.base, id, &written);
        self.landed.push(Landed { tick: self.tick, id, written });
        self.recompute();
    }

    /// A scan starts now; pass the returned tick to [`Self::apply_scan`].
    pub fn scan_started(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// The clips a scan that starts now is held against ([`Found::of`]).
    pub fn known(&self) -> Vec<Arc<ClipEntry>> {
        self.base.clone()
    }

    /// The scan that started at tick `started` arrived.
    pub fn apply_scan(&mut self, found: Found, started: u64) {
        self.remote = found.remote;
        self.base = found.entries;
        let known: HashSet<&Path> = self.notes.iter().map(|own| own.path.as_path()).collect();
        let new = found.notes.iter().filter(|own| !known.contains(own.path.as_path()));
        self.left_out = new.cloned().collect();
        self.notes = found.notes;
        self.is_scanned = true;
        self.edits.retain(|edit| match edit.state {
            State::Waiting => true,
            State::Settled { tick, .. } => tick > started,
        });
        self.landed.retain(|landed| landed.tick > started);
        // What the scan may have missed, in the order it landed.
        let settled = self.edits.iter().filter_map(|edit| match &edit.state {
            State::Settled { tick, written, .. } => Some((*tick, edit.id, written)),
            State::Waiting => None,
        });
        let landed = self.landed.iter().map(|landed| (landed.tick, landed.id, &landed.written));
        let mut missed: Vec<(u64, ClipId, &Written)> = settled.chain(landed).collect();
        missed.sort_by_key(|(tick, ..)| *tick);
        for (_, id, written) in missed {
            apply_written(&mut self.base, id, written);
        }
        // A first scan of an empty library still changes what the page shows.
        self.version += 1;
        self.recompute();
    }

    fn recompute(&mut self) {
        let mut shown = self.base.clone();
        let mut pending = HashSet::new();
        for edit in self.edits.iter().filter(|edit| matches!(edit.state, State::Waiting)) {
            let Some(entry) = shown.iter_mut().find(|entry| entry.id == edit.id) else {
                continue;
            };
            match &edit.change {
                Change::Favourite(is_favourite) => {
                    Arc::make_mut(entry).sidecar.favourite = *is_favourite;
                }
                Change::Title(title) => {
                    let sidecar = &mut Arc::make_mut(entry).sidecar;
                    sidecar.title = Some(title.trim().to_owned());
                    sidecar.interrupted = None;
                }
                Change::Delete(_) => {}
            }
            pending.insert(edit.id);
        }
        if shown != self.shown || pending != self.pending {
            self.version += 1;
            self.places = (0..).zip(&shown).map(|(place, entry)| (entry.id, place)).collect();
            self.shown = shown;
            self.pending = pending;
        }
    }
}

/// The clip `seen` under the name that the write from `was` to `written` gave it; `None` when it gave it none, and
/// when its files are others now.
fn renamed(seen: &ClipEntry, was: Option<&ClipEntry>, written: &Written) -> Option<Arc<ClipEntry>> {
    let (Some(was), Written::Entry(now)) = (was, written) else { return None };
    let is_it = (was.id, &was.video_path) == (seen.id, &seen.video_path)
        && was.video_path != now.video_path
        && seen.files == now.files;
    is_it.then(|| Arc::new(ClipEntry::clone(now)))
}

fn apply_written(base: &mut Vec<Arc<ClipEntry>>, id: ClipId, written: &Written) {
    match written {
        Written::Entry(entry) => {
            let entry = Arc::new(ClipEntry::clone(entry));
            if let Some(known) = base.iter_mut().find(|known| known.id == id) {
                *known = entry;
            } else {
                base.push(entry);
                sort_newest_first(base);
            }
        }
        Written::Deleted => base.retain(|known| known.id != id),
    }
}

/// "Could not rename “Ancient overtime”: ...": the notice of a change that failed for `reason`;
/// "the clip" when it left the library meanwhile.
fn failed(change: &Change, title: Option<String>, reason: &str) -> String {
    let (named, title) = (title.is_some(), title.unwrap_or_default());
    match change {
        Change::Favourite(true) => t!("fail.star", named, title, reason),
        Change::Favourite(false) => t!("fail.unstar", named, title, reason),
        Change::Title(_) => t!("fail.rename", named, title, reason),
        Change::Delete(_) => t!("fail.delete", named, title, reason),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io;
    use std::path::PathBuf;
    use std::sync::Arc;

    use bsp_model::addon::AddonId;
    use bsp_model::clip::kinds::MarkerKind;
    use bsp_model::clip::{
        ClipCopy, ClipKind, ClipMarker, ClipPlace, SIDECAR_VERSION, Sidecar, VideoCodec, VideoInfo,
    };
    use bsp_model::event::{Confidence, EventSource};
    use bsp_model::game::GameId;
    use bsp_model::ids::ClipId;
    use bsp_model::time::{TimeSpan, WallTime};
    use bsp_model::units::{Bitrate, ByteSize, FrameRate};
    use bsp_store::library::{
        ClipEntry, ClipFiles, KeptReason, LibraryScan, ScanNote, ScanProblem,
    };

    use super::{Change, Failure, Found, Model, Written};

    /// 2026-11-06 21:30 UTC.
    pub(crate) const NEWEST_MS: i64 = 1_794_000_600_000;

    /// A clip of `game` ("cs2" and "the-finals" carry their real names), ten minutes older than
    /// the clip of the id before, with a 45 s video of 20 MiB. Its kinds are those `markers`
    /// name, as a clip from before its own kinds reads ([`described`]).
    pub(crate) fn clip(id: u128, game: &str, kind: ClipKind, markers: &[ClipMarker]) -> ClipEntry {
        let name = match game {
            "cs2" => "Counter-Strike 2",
            "the-finals" => "THE FINALS",
            other => other,
        };
        let minutes = i64::try_from(id).unwrap_or(0);
        let created = WallTime::from_unix_millis(NEWEST_MS - minutes * 600_000);
        let mut sidecar = Sidecar {
            overlay: None,
            version: SIDECAR_VERSION,
            id: ClipId::from_u128(id),
            game: GameId::new(game),
            game_name: name.to_owned(),
            kind,
            created,
            began: None,
            duration: TimeSpan::from_secs(45),
            video: VideoInfo {
                codec: VideoCodec::Av1,
                width: 1920,
                height: 1080,
                frame_rate: FrameRate::fps(60),
                bitrate: Bitrate::from_mbps(50),
                hdr: false,
            },
            audio: Vec::new(),
            markers: Vec::new(),
            kinds: Vec::new(),
            title: None,
            favourite: false,
            trim: None,
            labels: Vec::new(),
            source_clip: None,
            facets: Vec::new(),
            copies: Vec::new(),
            brought_back: false,
            moved_from: Vec::new(),
            interrupted: None,
            input_removed: false,
            ext: std::collections::BTreeMap::new(),
            collections: Vec::new(),
            rounds: Vec::new(),
            matches: Vec::new(),
            tags: Vec::new(),
        };
        sidecar.keep_markers(markers.to_vec());
        let stem = PathBuf::from(format!("D:\\Clips\\{name}\\{name} clip {id}"));
        ClipEntry {
            id: ClipId::from_u128(id),
            sidecar,
            video_path: stem.with_extension("mp4"),
            sidecar_path: stem.with_extension("json"),
            size: ByteSize::from_mib(20),
            modified: created,
            files: ClipFiles::default(),
        }
    }

    /// `entry` with a copy on the target labelled `label` that stands for its video.
    pub(crate) fn copied(mut entry: ClipEntry, label: &str) -> ClipEntry {
        entry.sidecar.copies.push(ClipCopy {
            addon: AddonId::cloud_s3(),
            label: label.to_owned(),
            target: "main".to_owned(),
            size: entry.size,
            file_modified: entry.modified,
            recorded: entry.modified,
            stands_for_video: true,
            plays: true,
            detail: serde_json::Value::Null,
        });
        entry
    }

    /// A marker of the kind `id`, half a minute in.
    pub(crate) fn marker(id: &str) -> ClipMarker {
        ClipMarker {
            kind: id.to_owned(),
            value: 0,
            lead: TimeSpan::ZERO,
            at: TimeSpan::from_secs(30),
            source: EventSource::GameApi,
            confidence: Confidence::CERTAIN,
            label: None,
        }
    }

    /// A marker of the kind `id` that carries `value`: a streak's count.
    pub(crate) fn valued(id: &str, value: u32) -> ClipMarker {
        ClipMarker { value, ..marker(id) }
    }

    pub(crate) fn kill(headshot: bool) -> ClipMarker {
        marker(if headshot { "headshot" } else { "kill" })
    }

    /// The kinds a clip holding `markers` describes them by.
    pub(crate) fn described(markers: &[ClipMarker]) -> Vec<MarkerKind> {
        clip(1, "cs2", ClipKind::Auto, markers).sidecar.kinds
    }

    fn scan(entries: &[ClipEntry]) -> Found {
        Found::of(LibraryScan { entries: entries.to_vec(), ..LibraryScan::default() }, &[])
    }

    fn titled(entry: &ClipEntry, title: &str) -> ClipEntry {
        let mut renamed = entry.clone();
        renamed.sidecar.title = Some(title.to_owned());
        renamed.video_path = renamed.video_path.with_file_name(format!("{title}.mp4"));
        renamed
    }

    fn shown_title(model: &Model, id: u128) -> Option<String> {
        model.entry(ClipId::from_u128(id)).and_then(|e| e.sidecar.title.clone())
    }

    fn loaded(entries: &[ClipEntry]) -> Model {
        let mut model = Model::default();
        let started = model.scan_started();
        model.apply_scan(scan(entries), started);
        model
    }

    #[test]
    fn a_rename_followed_by_a_stale_refresh_keeps_the_new_name() {
        let old = clip(1, "cs2", ClipKind::Auto, &[]);
        let mut model = loaded(std::slice::from_ref(&old));
        // The refresh starts before the write lands and reads the old sidecar.
        let stale_started = model.scan_started();
        let epoch = model.issue(old.id, Change::Title("Ancient overtime".to_owned())).unwrap();
        assert_eq!(shown_title(&model, 1).as_deref(), Some("Ancient overtime"), "shown at once");
        assert!(model.is_pending(old.id), "dimmed while the write runs");
        let job = model.job(epoch).unwrap();
        assert_eq!(*job.entry, old, "the write starts from the disk state");
        let renamed = titled(&old, "Ancient overtime");
        assert_eq!(model.settle(epoch, Ok(Written::Entry(Box::new(renamed.clone())))), None);
        assert!(!model.is_pending(old.id));
        model.apply_scan(scan(std::slice::from_ref(&old)), stale_started);
        assert_eq!(shown_title(&model, 1).as_deref(), Some("Ancient overtime"), "UW-05");
        assert_eq!(model.entry(old.id).map(|e| &e.video_path), Some(&renamed.video_path));
        // A scan that started after the write sees it on disk; the edit is let go.
        let fresh_started = model.scan_started();
        model.apply_scan(scan(std::slice::from_ref(&renamed)), fresh_started);
        assert_eq!(shown_title(&model, 1).as_deref(), Some("Ancient overtime"));
        let later = model.scan_started();
        model.apply_scan(scan(std::slice::from_ref(&old)), later);
        assert_eq!(shown_title(&model, 1), None, "a newer scan is the truth again");
    }

    #[test]
    fn a_failed_write_is_taken_back_with_a_notice_naming_the_clip_and_reason() {
        let entry = clip(1, "cs2", ClipKind::Auto, &[kill(true)]);
        let mut model = loaded(std::slice::from_ref(&entry));
        let epoch = model.issue(entry.id, Change::Title("Mirage".to_owned())).unwrap();
        let version = model.version();
        let notice = model.settle(epoch, Err(Failure::Exists)).unwrap();
        assert_eq!(
            notice.text,
            "Could not rename \u{201c}Headshot\u{201d}: A clip with that name is already in its folder."
        );
        assert_eq!(notice.folder, Some(PathBuf::from("D:\\Clips\\Counter-Strike 2")));
        assert_eq!(notice.retry, None, "the same name fails again");
        assert_eq!(shown_title(&model, 1), None, "reverted");
        assert!(!model.is_pending(entry.id) && model.version() > version);
        let epoch = model.issue(entry.id, Change::Favourite(true)).unwrap();
        let notice = model.settle(epoch, Err(Failure::Denied)).unwrap();
        assert_eq!(notice.retry, Some((entry.id, Change::Favourite(true))), "a held file frees up");
        assert_eq!(model.entry(entry.id).map(|e| e.sidecar.favourite), Some(false));
    }

    #[test]
    fn a_delete_dims_then_removes_and_a_stale_scan_does_not_bring_it_back() {
        let entries = [clip(1, "cs2", ClipKind::Auto, &[]), clip(2, "cs2", ClipKind::Manual, &[])];
        let mut model = loaded(&entries);
        let stale_started = model.scan_started();
        let epoch = model.issue(entries[0].id, delete(&entries[0])).unwrap();
        assert!(model.is_pending(entries[0].id) && model.entry(entries[0].id).is_some());
        assert_eq!(model.issue(entries[0].id, Change::Favourite(true)), None, "being deleted");
        model.settle(epoch, Ok(Written::Deleted));
        model.apply_scan(scan(&entries), stale_started);
        let ids: Vec<_> = model.shown().iter().map(|e| e.id.as_u128()).collect();
        assert_eq!(ids, [2]);
    }

    fn delete(seen: &ClipEntry) -> Change {
        Change::Delete(Arc::new(seen.clone()))
    }

    /// A delete is for the clip as the user saw it, whatever a scan finds under its id by then. A rename
    /// of their own that was still on its way is no other clip.
    #[test]
    fn a_delete_keeps_to_the_clip_the_user_saw_through_scans_and_their_own_rename() {
        let entry = clip(1, "cs2", ClipKind::Auto, &[]);
        let other = ClipEntry { video_path: "D:\\Clips\\other.mp4".into(), ..entry.clone() };
        let mut model = loaded(std::slice::from_ref(&entry));
        let epoch = model.issue(entry.id, delete(&entry)).unwrap();
        let started = model.scan_started();
        model.apply_scan(scan(std::slice::from_ref(&other)), started);
        assert_eq!(*model.job(epoch).unwrap().entry, entry);
        let notice = model.settle(epoch, Err(Failure::Denied)).unwrap();
        assert_eq!(notice.retry, Some((entry.id, delete(&entry))));

        for (was, is_theirs) in [(&entry, true), (&other, false)] {
            let mut model = loaded(std::slice::from_ref(was));
            let rename = model.issue(entry.id, Change::Title("B site".to_owned())).unwrap();
            let epoch = model.issue(entry.id, delete(&entry)).unwrap();
            let now = ClipEntry { video_path: "D:\\Clips\\B site.mp4".into(), ..entry.clone() };
            model.settle(rename, Ok(Written::Entry(Box::new(now.clone()))));
            let seen = if is_theirs { &now } else { &entry };
            assert_eq!(&*model.job(epoch).unwrap().entry, seen);
        }
    }

    /// Each file a scan leaves out is told once, for as long as it stays so.
    #[test]
    fn a_file_the_scans_leave_out_is_told_once() {
        let mut model = Model::default();
        let mut told = |names: &[&str]| {
            let note = |name: &&str| ScanNote {
                path: PathBuf::from("D:\\Clips\\cs2").join(name),
                problem: ScanProblem::VideoMissing,
            };
            let notes = names.iter().map(note).collect();
            let started = model.scan_started();
            model.apply_scan(Found { notes, ..Found::default() }, started);
            let left_out = super::words::left_out(&model.take_left_out());
            left_out.into_iter().map(|(said, folder)| (said.said(), folder)).collect::<Vec<_>>()
        };
        let said = |words: &str| vec![(words.to_owned(), PathBuf::from("D:\\Clips\\cs2"))];
        let one =
            "The video of \u{201c}a.json\u{201d} is missing, so the library leaves the clip out.";
        assert_eq!(told(&["a.json"]), said(one));
        assert_eq!(told(&["a.json"]), []);
        let two = "The library leaves out 2 files in \u{201c}cs2\u{201d}, the first is \u{201c}b.json\u{201d}.";
        assert_eq!(told(&["a.json", "b.json", "c.json"]), said(two));
        assert_eq!(told(&[]), []);
        assert_eq!(told(&["a.json"]), said(one));
    }

    #[test]
    fn a_waiting_edit_lies_over_every_scan_and_writes_start_from_the_disk() {
        let entry = clip(1, "cs2", ClipKind::Auto, &[]);
        let mut model = loaded(std::slice::from_ref(&entry));
        let favourite = model.issue(entry.id, Change::Favourite(true)).unwrap();
        let rename = model.issue(entry.id, Change::Title("B site".to_owned())).unwrap();
        let started = model.scan_started();
        model.apply_scan(scan(std::slice::from_ref(&entry)), started);
        let shown = model.entry(entry.id).unwrap();
        assert!(shown.sidecar.favourite && shown.sidecar.title.as_deref() == Some("B site"));
        let mut kept = entry.clone();
        kept.sidecar.favourite = true;
        model.settle(favourite, Ok(Written::Entry(Box::new(kept.clone()))));
        assert_eq!(*model.job(rename).unwrap().entry, kept, "after the favourite");
        assert!(model.is_pending(entry.id), "the rename still runs");
    }

    #[test]
    fn a_clip_from_elsewhere_shows_at_once_and_a_stale_scan_neither_hides_nor_revives_it() {
        let old = clip(2, "cs2", ClipKind::Auto, &[]);
        let mut model = loaded(std::slice::from_ref(&old));
        let stale_started = model.scan_started();
        let saved = clip(1, "cs2", ClipKind::Manual, &[]);
        model.landed(saved.id, Written::Entry(Box::new(saved.clone())));
        let ids = |model: &Model| model.shown().iter().map(|e| e.id.as_u128()).collect::<Vec<_>>();
        assert_eq!(ids(&model), [1, 2], "newest first, without a scan");
        model.landed(old.id, Written::Deleted);
        model.apply_scan(scan(std::slice::from_ref(&old)), stale_started);
        assert_eq!(ids(&model), [1], "the stale scan missed the save and still listed the delete");
        let fresh_started = model.scan_started();
        model.apply_scan(scan(std::slice::from_ref(&saved)), fresh_started);
        assert_eq!(ids(&model), [1]);
        let later = model.scan_started();
        model.apply_scan(scan(&[]), later);
        assert_eq!(ids(&model), Vec::<u128>::new(), "a newer scan is the truth again");
    }

    #[test]
    fn a_clip_only_on_a_copy_is_shown_in_its_place_and_a_later_scan_brings_it_home() {
        let here = clip(1, "cs2", ClipKind::Auto, &[]);
        let away = copied(clip(2, "cs2", ClipKind::Auto, &[]), "Backblaze B2");
        let mut model = Model::default();
        let started = model.scan_started();
        let scan_of = |remote: &[ClipEntry]| LibraryScan {
            entries: vec![here.clone()],
            remote_only: remote.to_vec(),
            ..LibraryScan::default()
        };
        model.apply_scan(Found::of(scan_of(std::slice::from_ref(&away)), &[]), started);
        let ids: Vec<_> = model.shown().iter().map(|e| e.id.as_u128()).collect();
        assert_eq!(ids, [1, 2], "newest first, the remote clip among them");
        assert!(model.is_here(here.id) && !model.is_here(away.id));
        let only = ClipPlace::Only { label: "Backblaze B2".to_owned() };
        assert_eq!(model.place(&away), Some(only));
        let version = model.version();
        let started = model.scan_started();
        let mut back = scan_of(&[]);
        back.entries.push(away.clone());
        model.apply_scan(Found::of(back, &model.known()), started);
        assert!(model.is_here(away.id) && model.version() > version, "brought back");
    }

    #[test]
    fn the_version_rises_only_when_the_shown_library_changes() {
        let entries = [clip(1, "cs2", ClipKind::Auto, &[])];
        let mut model = loaded(&entries);
        let version = model.version();
        model.recompute();
        assert_eq!(model.version(), version);
        let gone = clip(9, "cs2", ClipKind::Auto, &[]);
        assert_eq!(model.issue(gone.id, delete(&gone)), None, "not in the library");
        assert_eq!(model.version(), version);
    }

    /// Regression: a library of 5,000 clips was copied whole with each change, and the frame came late.
    #[test]
    fn only_a_clip_that_changed_is_another_entry() {
        let entries = [clip(1, "cs2", ClipKind::Auto, &[]), clip(2, "cs2", ClipKind::Manual, &[])];
        let mut model = loaded(&entries);
        let before = model.shown().to_vec();
        let same = |model: &Model| {
            let pairs = before.iter().zip(model.shown());
            pairs.map(|(old, new)| Arc::ptr_eq(old, new)).collect::<Vec<_>>()
        };
        model.issue(entries[0].id, Change::Favourite(true)).unwrap();
        assert_eq!(same(&model), [false, true], "the user's star");
        let mut model = loaded(&[]);
        model.apply_scan(Found { entries: before.clone(), ..Found::default() }, 0);
        let started = model.scan_started();
        let renamed = [entries[0].clone(), titled(&entries[1], "Mirage")];
        let scan = LibraryScan { entries: renamed.to_vec(), ..LibraryScan::default() };
        model.apply_scan(Found::of(scan, &model.known()), started);
        assert_eq!(same(&model), [true, false], "a scan after a rename elsewhere");
        assert_eq!(shown_title(&model, 2).as_deref(), Some("Mirage"));
    }

    #[test]
    fn io_errors_map_to_plain_reasons() {
        let kinds = [
            (io::ErrorKind::AlreadyExists, Failure::Exists),
            (io::ErrorKind::NotFound, Failure::Gone),
            (io::ErrorKind::PermissionDenied, Failure::Denied),
            (io::ErrorKind::InvalidInput, Failure::BadTitle),
        ];
        for (kind, failure) in kinds {
            assert_eq!(Failure::of(&io::Error::from(kind)), failure);
        }
        let other = Failure::of(&io::Error::other("disk full"));
        assert_eq!(other.reason(), "Windows reported: disk full.");
        let busy = Failure::of(&io::Error::new(io::ErrorKind::ResourceBusy, "It is moved."));
        assert_eq!((busy.reason().as_str(), busy.can_retry()), ("It is moved.", false));
        assert!(other.can_retry() && !Failure::BadTitle.can_retry());
        let unbacked = Failure::Kept(KeptReason::NoStandingCopy);
        assert!(!unbacked.can_retry(), "no copy comes by waiting");
        let held = Failure::Kept(KeptReason::Failed("in use".to_owned()));
        assert!(held.can_retry());
        assert!(Failure::Kept(KeptReason::Away).can_retry(), "the drive comes back");
        assert!(!Failure::Kept(KeptReason::Changed).can_retry(), "that needs a new yes");
    }
}
