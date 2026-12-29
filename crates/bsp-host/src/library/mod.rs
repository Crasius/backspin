//! The clips as add-ons see them ([`Library`]), in memory, and the thread that keeps them true and
//! writes what add-ons change ([`Librarian`]).
//!
//! - **Reading** is a look into a list that never changes ([`Clips`]): a change makes a new list
//!   that shares every clip with the old one. An add-on's question is answered on its own thread,
//!   and waits only for the first scan after the start.
//! - **Writing** goes through the clip's own lock (`bsp_store::library`), one change after the
//!   other, so two changes of an add-on never pass each other.
//! - **Who tells of a change**: the app names the clips it changed, the recorder names the file
//!   it saved, and what an add-on changed the librarian knows itself. A clip whose file is no
//!   longer where it was (renamed, deleted) is looked for by a new scan, which reads only what
//!   changed.
//!
//! **A clip has a version** ([`Held::version`]), a new one whenever something the contract says of
//! it is different: whoever knows a clip knows by a number whether it is still the same. An
//! operation on many clips makes one new list.
//!
//! It holds what the contract says of a clip and where its video lies, nothing else of the
//! sidecar.
//!
//! **What a moment is called** and a title the app made are in the user's language, as everywhere
//! in the app; the file keeps them in English. So another language reads all clips again. The
//! words of the games are read from their packages for the first language that is not English.

pub(crate) mod pictures;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread;

use backspin_contract::clip::{
    Clip, ClipId, Described, Moment, MomentKind, Origin, SessionWords, Span, Time,
};
use backspin_contract::op::{ClipOp, Fault, FaultKind, Query, Track};
use backspin_contract::package::CLIP_SETTINGS;
use backspin_contract::view::Icon;
use backspin_contract::{Blob, encode};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_i18n::t;
use bsp_i18n::{Language, set_language};
use bsp_model::clip::overlay::of_addon;
use bsp_model::clip::words::facet as said;
use bsp_model::clip::{AudioTrackKind, ClipKind, FacetKind, Sidecar, kinds};
use bsp_store::library::{self, ClipEntry};
use bsp_store::{AppPaths, settings_file};

use crate::collections;

/// A clip and where its video lies.
#[derive(Debug, PartialEq)]
pub struct Held {
    pub clip: Clip,
    pub video: PathBuf,
    /// Whether what was recorded of the mouse and the keys may be shown: not once the user took it
    /// out of the clip, even while the file still lies there.
    pub has_input: bool,
    /// What its own file describes its moments and its session by; clips that say the same share it.
    pub described: Arc<Described>,
    /// Another one each time any of this changed (module doc).
    pub version: u64,
}

/// The clips at one time, the newest first.
#[derive(Default)]
pub struct Clips {
    list: Vec<Arc<Held>>,
    at: HashMap<ClipId, usize>,
    /// What they are described by together, put together when somebody asks first.
    described: OnceLock<Described>,
}

impl Clips {
    fn new(mut list: Vec<Arc<Held>>) -> Self {
        list.sort_by_key(|held| std::cmp::Reverse((held.clip.created, held.clip.id)));
        let at = list.iter().enumerate().map(|(at, held)| (held.clip.id, at)).collect();
        Self { list, at, described: OnceLock::new() }
    }

    pub fn described(&self) -> &Described {
        self.described.get_or_init(|| {
            let mut all = Described::default();
            let mut seen: HashSet<*const Described> = HashSet::new();
            for own in self.list.iter().map(|held| &held.described) {
                if !seen.insert(Arc::as_ptr(own)) {
                    continue;
                }
                for kind in &own.kinds {
                    if all.kinds.iter().all(|known| known.id != kind.id) {
                        all.kinds.push(kind.clone());
                    }
                }
                for words in &own.session {
                    if !all.session.contains(words) {
                        all.session.push(words.clone());
                    }
                }
            }
            all
        })
    }

    pub fn get(&self, id: ClipId) -> Option<&Arc<Held>> {
        self.at.get(&id).and_then(|&at| self.list.get(at))
    }

    pub fn of_game(&self, game: &str) -> impl Iterator<Item = &Arc<Held>> {
        self.list.iter().filter(move |held| held.clip.game == game)
    }

    /// The clips a query names, for the add-on `addon`: a fact without an add-on before it is
    /// its own.
    pub fn find(&self, query: &Query, addon: &str) -> Vec<Clip> {
        let fact = query
            .fact
            .as_ref()
            .map(|name| if name.contains('/') { name.clone() } else { format!("{addon}/{name}") });
        let fits = |clip: &Clip| {
            query.game.as_ref().is_none_or(|game| clip.game == *game)
                && query.from.is_none_or(|from| clip.created >= from)
                && query.to.is_none_or(|to| clip.created <= to)
                && query
                    .tag
                    .as_ref()
                    .is_none_or(|tag| clip.tags.iter().any(|own| own.eq_ignore_ascii_case(tag)))
                && (!query.only_favourites || clip.favourite)
                && fact.as_ref().is_none_or(|fact| clip.facts.contains_key(fact))
        };
        let most = query.limit.map_or(usize::MAX, |limit| limit as usize);
        let own = self.list.iter().filter(|held| fits(&held.clip)).take(most);
        own.map(|held| held.clip.clone()).collect()
    }
}

/// The clips as they are now, shared by every thread of the host.
#[derive(Clone, Default)]
pub struct Library(Arc<Shared>);

#[derive(Default)]
struct Shared {
    now: Mutex<Option<Arc<Clips>>>,
    loaded: Condvar,
}

impl Library {
    /// The clips now; the first call after the start waits for the first scan.
    pub fn clips(&self) -> Arc<Clips> {
        let now = self.0.now.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.0.loaded.wait_while(now, |now| now.is_none());
        now.unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default()
    }

    pub fn get(&self, id: ClipId) -> Option<Arc<Held>> {
        self.clips().get(id).cloned()
    }

    /// A library of one clip with this video.
    #[cfg(test)]
    pub(crate) fn with(id: ClipId, video: PathBuf) -> Self {
        let own = Self::default();
        own.set(Clips::new(vec![Arc::new(Held {
            clip: Clip { id, ..Clip::default() },
            video,
            has_input: true,
            described: Arc::default(),
            version: 0,
        })]));
        own
    }

    fn set(&self, clips: Clips) {
        *self.0.now.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(clips));
        self.0.loaded.notify_all();
    }

    fn known(&self) -> Option<Arc<Clips>> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// What the librarian says about the library.
pub(crate) struct ClipsChanged {
    /// Empty means anything may have changed.
    pub(crate) clips: Vec<ClipId>,
    /// Whether the host changed them, so the app must hear of it.
    pub(crate) is_ours: bool,
    /// The clip the recorder just saved.
    pub(crate) saved: Option<ClipId>,
}

enum Work {
    /// Reads these clips again; an empty list means all.
    Look(Vec<ClipId>),
    /// The recorder wrote a new clip.
    Saved(PathBuf),
    /// Somebody made a clip for an add-on: it is new for the app too. The answer is that the
    /// library has it.
    Made(PathBuf, Sender<()>),
    /// Runs when everything before it is done.
    After(Box<dyn FnOnce() + Send>),
    /// The host itself changed this one.
    Touched(ClipId),
    /// The user reads this language now, by its tag.
    Speak(String),
    /// There are other packages of games.
    LearnGames,
    Change {
        addon: String,
        op: ClipOp,
        done: Box<dyn FnOnce(Result<Blob, Fault>) + Send>,
    },
}

/// Gives work to the library's thread, which ends with the last of these.
#[derive(Clone)]
pub struct Librarian(Sender<Work>);

impl Librarian {
    /// Starts the thread and its first scan. `heard` runs on it after every change.
    pub(crate) fn start(
        paths: AppPaths,
        programs: PathBuf,
        library: Library,
        heard: impl Fn(ClipsChanged) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (send, work) = channel();
        let desk = Desk::new(paths, programs, library, Box::new(heard));
        thread::Builder::new().name("bsp-host-library".into()).spawn(move || {
            let mut desk = desk;
            desk.run(&work);
        })?;
        Ok(Self(send))
    }

    pub(crate) fn look(&self, clips: Vec<ClipId>) {
        self.send(Work::Look(clips));
    }

    pub(crate) fn speak(&self, language: String) {
        self.send(Work::Speak(language));
    }

    pub(crate) fn learn_games(&self) {
        self.send(Work::LearnGames);
    }

    /// Runs `it` on the library's thread when all work that came before is done.
    pub(crate) fn after(&self, it: impl FnOnce() + Send + 'static) {
        self.send(Work::After(Box::new(it)));
    }

    pub(crate) fn saved(&self, video: PathBuf) {
        self.send(Work::Saved(video));
    }

    /// A clip was made for an add-on; its sidecar stands beside `video`. It is in the library when
    /// this returns.
    pub fn made(&self, video: PathBuf) {
        let (done, is_done) = channel();
        self.send(Work::Made(video, done));
        // Without the thread the host ends.
        let _ending = is_done.recv();
    }

    /// The host changed something of a clip: the app hears of it.
    pub(crate) fn touched(&self, clip: ClipId) {
        self.send(Work::Touched(clip));
    }

    pub(crate) fn change(
        &self,
        addon: &str,
        op: ClipOp,
        done: impl FnOnce(Result<Blob, Fault>) + Send + 'static,
    ) {
        self.send(Work::Change { addon: addon.to_owned(), op, done: Box::new(done) });
    }

    fn send(&self, work: Work) {
        // It fails only when the thread is gone, which ends with the host.
        let _ending = self.0.send(work);
    }
}

pub(crate) struct Desk {
    paths: AppPaths,
    /// Where the shipped packages lie.
    programs: PathBuf,
    library: Library,
    heard: Box<dyn Fn(ClipsChanged) + Send>,
    /// The last one given.
    version: u64,
    /// What the clips of the last scan and those since say of their moments, each once.
    described: HashSet<Arc<Described>>,
}

impl Desk {
    pub(crate) fn new(
        paths: AppPaths,
        programs: PathBuf,
        library: Library,
        heard: Box<dyn Fn(ClipsChanged) + Send>,
    ) -> Self {
        Self { paths, programs, library, heard, version: 0, described: HashSet::new() }
    }

    fn run(&mut self, work: &Receiver<Work>) {
        self.learn_games();
        self.scan();
        self.tell(Vec::new(), false);
        for work in work {
            match work {
                Work::Look(clips) => {
                    self.look(&clips);
                    self.tell(clips, false);
                }
                Work::Saved(video) => self.add(&video, false),
                Work::After(it) => it(),
                Work::Made(video, done) => {
                    self.add(&video, true);
                    let _nobody_waits = done.send(());
                }
                Work::Touched(clip) => {
                    self.look(&[clip]);
                    self.tell(vec![clip], true);
                }
                Work::Speak(tag) => {
                    let own = Language::of_tag(&tag).unwrap_or(&bsp_i18n::LANGUAGES[0]);
                    if self.speak(own) {
                        self.scan();
                        self.tell(Vec::new(), false);
                    }
                }
                Work::LearnGames => {
                    if self.learn_games() {
                        self.scan();
                        self.tell(Vec::new(), false);
                    }
                }
                Work::Change { addon, op, done } => {
                    let (changed, result) = self.change(&addon, &op);
                    if !changed.is_empty() {
                        self.tell(changed, true);
                    }
                    done(result.map(|()| Blob::default()));
                }
            }
        }
    }

    /// Says everything in `language` from now on; whether that is another one than before.
    fn speak(&self, language: &'static Language) -> bool {
        let is_other = set_language(language);
        if is_other {
            self.learn_games();
        }
        is_other
    }

    /// Reads the words of the games that are there now; whether there are other ones. In English
    /// a clip has them itself.
    fn learn_games(&self) -> bool {
        if bsp_i18n::language().tag == bsp_i18n::LANGUAGES[0].tag {
            return false;
        }
        let before = bsp_games::generation();
        let (_, problems) = bsp_games::load_installed(&self.paths, &self.programs);
        for problem in problems {
            tracing::warn!("A game does not read: {problem}");
        }
        bsp_games::generation() != before
    }

    fn tell(&self, clips: Vec<ClipId>, is_ours: bool) {
        (self.heard)(ClipsChanged { clips, is_ours, saved: None });
    }

    pub(crate) fn scan(&mut self) {
        let storage = settings_file::load(&self.paths).settings.storage;
        let found = library::scan(&self.paths.clone().with_storage(&storage));
        let known = self.library.known().unwrap_or_default();
        self.described.clear();
        let here = found.entries.iter().map(|entry| (entry, true));
        let there = found.remote_only.iter().map(|entry| (entry, false));
        let list: Vec<_> =
            here.chain(there).map(|(entry, is_here)| self.held(&known, entry, is_here)).collect();
        tracing::debug!("The library has {} clips.", list.len());
        self.library.set(Clips::new(list));
    }

    /// The clip as it is now; the very same one when nothing of it changed.
    fn held(&mut self, known: &Clips, entry: &ClipEntry, is_here: bool) -> Arc<Held> {
        let described = self.described(&entry.sidecar);
        let mut new = held(entry, is_here, described);
        if let Some(own) = known.get(new.clip.id) {
            new.version = own.version;
            if **own == new {
                return Arc::clone(own);
            }
        }
        self.version += 1;
        new.version = self.version;
        Arc::new(new)
    }

    /// What the clip's file describes it by, the one everybody has who says the same.
    fn described(&mut self, own: &Sidecar) -> Arc<Described> {
        let own = described(own);
        if let Some(known) = self.described.get(&own) {
            return Arc::clone(known);
        }
        let own = Arc::new(own);
        self.described.insert(Arc::clone(&own));
        own
    }

    /// Reads the clips again where they were; one that is not there any more, or was never known,
    /// needs a scan.
    pub(crate) fn look(&mut self, clips: &[ClipId]) {
        let known = self.library.known().unwrap_or_default();
        let read = |id: &ClipId| {
            let video = &known.get(*id)?.video;
            library::read_listed(video).ok().filter(|entry| entry.id.as_u128() == id.0)
        };
        let read: Option<Vec<ClipEntry>> = clips.iter().map(read).collect();
        match read {
            Some(entries) if !entries.is_empty() => self.put(&entries),
            _ => self.scan(),
        }
    }

    /// Puts these entries in the place of the ones the library has of them.
    fn put(&mut self, entries: &[ClipEntry]) {
        let known = self.library.known().unwrap_or_default();
        let new: Vec<_> = entries
            .iter()
            .map(|entry| self.held(&known, entry, entry.video_path.exists()))
            .collect();
        let ids: HashSet<ClipId> = new.iter().map(|held| held.clip.id).collect();
        let kept = known.list.iter().filter(|held| !ids.contains(&held.clip.id)).cloned();
        let list = kept.chain(new).collect();
        self.library.set(Clips::new(list));
    }

    fn add(&mut self, video: &std::path::Path, is_ours: bool) {
        match library::read_entry(video) {
            Ok(entry) => {
                self.put(std::slice::from_ref(&entry));
                let id = ClipId(entry.id.as_u128());
                (self.heard)(ClipsChanged { clips: vec![id], is_ours, saved: Some(id) });
            }
            Err(error) => tracing::warn!("A new clip does not read: {error}"),
        }
    }

    /// Does what an add-on asked: the clips it changed, and how it went. A clip that does not take
    /// it keeps none of the others from it, and the fault names the first one's reason.
    pub(crate) fn change(&mut self, addon: &str, op: &ClipOp) -> (Vec<ClipId>, Result<(), Fault>) {
        let clips = match op {
            ClipOp::Tag { clips, .. } | ClipOp::SetFavourite { clips, .. } => clips.clone(),
            ClipOp::SetTitle { clip, .. } => vec![*clip],
            ClipOp::SetFacts { values, .. } => values.iter().map(|(clip, _)| *clip).collect(),
            // The picture is made where pictures are decoded, the bin is the app's.
            ClipOp::SetPicture { .. } | ClipOp::Delete(_) => {
                let text = "The library cannot do that by itself";
                return (Vec::new(), Err(fault(FaultKind::Failed, text)));
            }
        };
        let known = self.library.known().unwrap_or_default();
        let mut changed = Vec::new();
        let mut result = Ok(());
        let mut left = 0;
        for id in &clips {
            match change_one(&known, addon, op, *id) {
                Ok(entry) => changed.extend(entry),
                Err(fault) => {
                    left += 1;
                    result = result.and(Err(fault));
                }
            }
        }
        if let (Err(fault), true) = (&mut result, left < clips.len()) {
            let (total, why) = (clips.len(), fault.text.as_str());
            fault.text = t!("clip.partly", done = total - left, total, why);
        }
        if !changed.is_empty() {
            self.put(&changed);
        }
        (changed.iter().map(|entry| ClipId(entry.id.as_u128())).collect(), result)
    }
}

/// Changes one clip; `None` when it was so already.
fn change_one(
    known: &Clips,
    addon: &str,
    op: &ClipOp,
    id: ClipId,
) -> Result<Option<ClipEntry>, Fault> {
    let gone = || fault(FaultKind::Missing, t!("why.gone"));
    let video = &known.get(id).ok_or_else(gone)?.video;
    let entry = library::read_listed(video).map_err(|_| gone())?;
    let before = entry.sidecar.clone();
    let entry = match op {
        ClipOp::SetTitle { title, .. } => library::rename(&entry, title),
        _ => library::update_sidecar(&entry, |sidecar| apply(sidecar, addon, op, id)),
    };
    let entry = entry.map_err(|error| not_written(&error))?;
    Ok((entry.sidecar != before).then_some(entry))
}

/// Why a clip's files did not take a change, in the library's own words.
fn not_written(error: &io::Error) -> Fault {
    let (kind, why) = match error.kind() {
        io::ErrorKind::AlreadyExists => (FaultKind::Failed, t!("why.exists").to_owned()),
        io::ErrorKind::NotFound => (FaultKind::Missing, t!("why.gone").to_owned()),
        io::ErrorKind::PermissionDenied => (FaultKind::Failed, t!("why.denied").to_owned()),
        io::ErrorKind::InvalidInput => (FaultKind::Failed, t!("why.bad_title").to_owned()),
        // Another part of Backspin needs the clip as it is, and says why.
        io::ErrorKind::ResourceBusy if error.get_ref().is_some() => {
            (FaultKind::Busy, error.to_string())
        }
        _ => (FaultKind::Failed, t!("why.other", detail = error.to_string())),
    };
    fault(kind, why)
}

fn apply(sidecar: &mut Sidecar, addon: &str, op: &ClipOp, id: ClipId) {
    match op {
        ClipOp::Tag { add, remove, .. } => {
            let is_removed = |tag: &String| remove.iter().any(|own| own.eq_ignore_ascii_case(tag));
            let mut tags = std::mem::take(&mut sidecar.tags);
            tags.retain(|tag| !is_removed(tag));
            tags.extend(add.iter().cloned());
            sidecar.tags = bsp_model::clip::tags::cleaned(&tags);
        }
        ClipOp::SetFavourite { is_on, .. } => sidecar.favourite = *is_on,
        ClipOp::SetFacts { name, values } => {
            let Some((_, value)) = values.iter().rfind(|(own, _)| *own == id) else { return };
            let name = format!("{addon}/{name}");
            if name == collections::FILED {
                match collections::of_fact(value) {
                    Ok(own) => sidecar.collections = own,
                    Err(error) => tracing::warn!("The collections of a clip stay: {error}"),
                }
                return;
            }
            if value.0.is_empty() {
                sidecar.ext.remove(&name);
            } else {
                sidecar.ext.insert(name, BASE64.encode(&value.0));
            }
        }
        ClipOp::SetTitle { .. } | ClipOp::SetPicture { .. } | ClipOp::Delete(_) => {}
    }
}

pub(crate) fn fault(kind: FaultKind, text: impl Into<String>) -> Fault {
    Fault { kind, text: text.into() }
}

/// The names of what a game says of a session ([`Clip::session`]).
const fn session_name(kind: FacetKind) -> &'static str {
    match kind {
        FacetKind::Mode => "mode",
        FacetKind::Map => "map",
        FacetKind::Scenario => "scenario",
    }
}

fn described(own: &Sidecar) -> Described {
    let kinds = own.kinds.iter().map(|kind| MomentKind {
        id: kind.id.clone(),
        one: kind.one().to_owned(),
        many: kind.many().to_owned(),
        is_sum: kind.is_streak(),
    });
    let session = own.facets.iter().filter_map(|facet| {
        let words = said(facet.kind, &facet.value);
        (words != facet.value).then(|| SessionWords {
            name: session_name(facet.kind).to_owned(),
            value: facet.value.clone(),
            words: words.to_owned(),
        })
    });
    Described { kinds: kinds.collect(), session: session.collect() }
}

fn held(entry: &ClipEntry, is_here: bool, described: Arc<Described>) -> Held {
    Held {
        clip: clip_of(entry, is_here),
        video: entry.video_path.clone(),
        has_input: !entry.sidecar.input_removed,
        described,
        version: 0,
    }
}

fn clip_of(entry: &ClipEntry, is_here: bool) -> Clip {
    let own = &entry.sidecar;
    let moments = own.markers.iter().map(|marker| {
        let kind = kinds::find(&own.kinds, &marker.kind);
        let counted = kind.into_iter().flat_map(|kind| kinds::counted_for(&own.kinds, kind));
        let counts_as = counted.map(|kind| &kind.id).filter(|id| **id != marker.kind);
        let is_streak = kind.is_some_and(kinds::MarkerKind::is_streak);
        Moment {
            kind: marker.kind.clone(),
            counts_as: counts_as.cloned().collect(),
            count: if is_streak { marker.value } else { 0 },
            label: kinds::label_of(&own.kinds, marker),
            at: Span(marker.at.as_millis()),
            weight: kind.map_or(0, |kind| kind.weight),
            icon: Some(Icon(kinds::mark_of(&own.kinds, &marker.kind).icon_name().into())),
            ..Moment::default()
        }
    });
    let facts = own.ext.iter().filter_map(|(name, fact)| {
        let bytes = BASE64.decode(fact).ok()?;
        Some((name.clone(), Blob(bytes)))
    });
    let length = own.duration.as_millis();
    // The recorder writes down when it saved such a clip, which is its end.
    let is_dated_at_its_end = matches!(own.kind, ClipKind::Manual | ClipKind::Auto);
    let created = own.created.as_unix_millis() - if is_dated_at_its_end { length } else { 0 };
    // An older clip says it in its moments and its file's name.
    let session = FacetKind::ALL.into_iter().filter_map(|kind| {
        let value = own.facet(kind, &entry.video_path)?;
        Some((session_name(kind).to_owned(), value.to_owned()))
    });
    let tracks = own.audio.iter().map(|track| match track.kind {
        AudioTrackKind::Game => Track::Game,
        AudioTrackKind::System => Track::Others,
        AudioTrackKind::Microphone => Track::Microphone,
    });
    Clip {
        id: ClipId(entry.id.as_u128()),
        game: own.game.as_str().to_owned(),
        game_name: own.game_name.clone(),
        title: own.shown_title(),
        created: Time(created),
        length: Span(length),
        origin: match own.kind {
            ClipKind::Manual => Origin::Hotkey,
            ClipKind::Auto => Origin::Auto,
            ClipKind::Recording => Origin::Recording,
            ClipKind::Export => Origin::Export,
        },
        favourite: own.favourite,
        bytes: entry.size.as_bytes(),
        is_here,
        tracks: tracks.collect(),
        has_copy: own.standing_copy().is_some(),
        session: session.collect(),
        tags: own.tags.clone(),
        moments: moments.collect(),
        facts: facts.chain(collections::filed(&own.collections)).chain(old_looks(own)).collect(),
    }
}

/// The clip's own look from when the app drew the input overlay itself, as the settings of the
/// add-ons that draw it now, until the user gives the clip another there. The sidecar keeps it as
/// it is.
fn old_looks(own: &Sidecar) -> impl Iterator<Item = (String, Blob)> {
    of_addon::ALL.iter().filter_map(|addon| {
        let name = format!("{addon}/{CLIP_SETTINGS}");
        if own.ext.contains_key(&name) {
            return None;
        }
        let values = of_addon::values(addon, own.overlay.as_ref()?)?;
        Some((name, Blob(encode(&values))))
    })
}

#[cfg(test)]
mod tests {
    use backspin_contract::decode;
    use bsp_model::clip::ClipMarker;
    use bsp_model::collection::CollectionId;
    use bsp_model::event::{Confidence, EventSource, Mark};
    use bsp_model::time::TimeSpan;

    use super::*;
    use crate::scratch::Scratch;

    /// A library of these clips.
    fn desk(scratch: &Scratch, clips: &[u128]) -> Desk {
        let folder = scratch.paths.clips_dir().join("cs2");
        std::fs::create_dir_all(&folder).unwrap();
        for id in clips {
            let json = include_str!("../../tests/clip.json");
            let json = json.replace("0a1b2c3d4e5f4a6b8c7d9e0f1a2b3c4d", &format!("{id:032x}"));
            std::fs::write(folder.join(format!("{id}.json")), json).unwrap();
            std::fs::write(folder.join(format!("{id}.mp4")), [7]).unwrap();
        }
        let (paths, library) = (scratch.paths.clone(), Library::default());
        let programs = PathBuf::new();
        let mut desk = Desk::new(paths, programs, library, Box::new(|_| {}));
        desk.scan();
        desk
    }

    fn tag(clips: &[u128]) -> ClipOp {
        let clips = clips.iter().copied().map(ClipId).collect();
        ClipOp::Tag { clips, add: vec!["best".to_owned()], remove: Vec::new() }
    }

    fn versions(desk: &Desk) -> Vec<(ClipId, u64)> {
        let clips = desk.library.clips();
        let mut all: Vec<_> = clips.list.iter().map(|own| (own.clip.id, own.version)).collect();
        all.sort();
        all
    }

    #[test]
    fn a_clip_that_is_gone_keeps_the_change_from_no_other_and_the_answer_says_how_much() {
        let scratch = Scratch::new("partial");
        let mut desk = desk(&scratch, &[1, 2, 3]);
        std::fs::remove_file(scratch.paths.clips_dir().join("cs2/2.json")).unwrap();
        std::fs::remove_file(scratch.paths.clips_dir().join("cs2/2.mp4")).unwrap();

        let (changed, result) = desk.change("tags", &tag(&[1, 2, 3]));

        assert_eq!(changed, [ClipId(1), ClipId(3)]);
        let gone = "Its files were moved or deleted outside Backspin.";
        let fault = result.unwrap_err();
        assert_eq!(fault.kind, FaultKind::Missing);
        assert_eq!(fault.text, format!("2 of 3 clips are done. {gone}"));
        assert_eq!(desk.library.get(ClipId(3)).unwrap().clip.tags, ["best"]);
        let alone = desk.change("tags", &tag(&[2])).1.unwrap_err();
        assert_eq!(alone.text, gone, "one clip needs no count");
    }

    #[test]
    fn the_collections_of_a_clip_stay_in_its_own_file() {
        let scratch = Scratch::new("filed");
        let mut desk = desk(&scratch, &[1]);
        let file = scratch.paths.clips_dir().join("cs2/1.json");
        let own = || serde_json::from_slice::<Sidecar>(&std::fs::read(&file).unwrap()).unwrap();
        let ids = [CollectionId::from_u128(10), CollectionId::from_u128(11)];
        let mut put_into = |ids: &[CollectionId]| {
            let fact = collections::filed(ids).map_or_else(Blob::default, |(_, fact)| fact);
            let values = vec![(ClipId(1), fact)];
            let op = ClipOp::SetFacts { name: "filed".to_owned(), values };
            desk.change("organise", &op).1.unwrap();
            let clip = desk.library.get(ClipId(1)).unwrap().clip.clone();
            clip.facts.get(collections::FILED).map(|fact| collections::of_fact(fact).ok().unwrap())
        };
        assert_eq!(put_into(&ids), Some(ids.to_vec()));
        assert_eq!(own().collections, ids);
        assert!(own().ext.keys().eq(["someone-else/note"]), "nowhere else");
        assert_eq!(put_into(&[]), None);
        assert_eq!(own().collections, []);
    }

    #[test]
    fn a_moment_comes_with_the_sign_it_has_on_the_timeline() {
        let scratch = Scratch::new("signs");
        let mut desk = desk(&scratch, &[1]);
        let file = scratch.paths.clips_dir().join("cs2/1.json");
        let mut own: Sidecar = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let marker = |kind: &str, at| ClipMarker {
            kind: kind.to_owned(),
            value: 0,
            lead: TimeSpan::ZERO,
            at: TimeSpan::from_millis(at),
            source: EventSource::Detector,
            confidence: Confidence::CERTAIN,
            label: None,
        };
        own.markers = vec![marker("headshot", 900), marker("unheard_of", 1_200)];
        own.kinds = kinds::describe(&own.markers[..1], &[]);
        std::fs::write(&file, serde_json::to_vec(&own).unwrap()).unwrap();
        desk.scan();
        let clip = desk.library.get(ClipId(1)).unwrap().clip.clone();
        let signs = clip.moments.iter().map(|own| Mark::of_icon(&own.icon.as_ref().unwrap().0));
        let expected = [Mark::RingWithDot, Mark::Plain].map(Some);
        assert_eq!(signs.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn the_clips_say_what_their_moments_are_called_each_kind_once() {
        let scratch = Scratch::new("described");
        let mut desk = desk(&scratch, &[1, 2]);
        let file = scratch.paths.clips_dir().join("cs2/1.json");
        let mut own: Sidecar = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        own.markers = vec![ClipMarker {
            kind: "headshot".to_owned(),
            value: 0,
            lead: TimeSpan::ZERO,
            at: TimeSpan::from_millis(900),
            source: EventSource::Detector,
            confidence: Confidence::CERTAIN,
            label: None,
        }];
        own.kinds = kinds::describe(&own.markers, &[]);
        std::fs::write(&file, serde_json::to_vec(&own).unwrap()).unwrap();
        desk.scan();
        let clips = desk.library.clips();
        let kinds = &clips.described().kinds;
        let read = |id: &str| {
            let all = kinds.iter().filter(|kind| kind.id == id);
            all.map(|kind| (kind.one.as_str(), kind.many.as_str())).collect::<Vec<_>>()
        };
        assert_eq!(read("headshot"), [("Headshot", "Headshots")]);
        assert_eq!(read("kill"), [("Kill", "Kills")], "what it counts as is described too");
    }

    /// A clip from when the app drew the overlay looks as it did, until the user gives it a look of
    /// its own; its file keeps the old one.
    #[test]
    fn a_clips_old_look_is_a_fact_of_the_add_ons_until_it_has_one_of_its_own() {
        let scratch = Scratch::new("old-looks");
        let mut desk = desk(&scratch, &[1]);
        let file = scratch.paths.clips_dir().join("cs2/1.json");
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        json["overlay"] = serde_json::json!({ "mouse": { "style": { "preset": "heat" } } });
        std::fs::write(&file, serde_json::to_vec(&json).unwrap()).unwrap();
        desk.scan();
        let looks = |desk: &Desk| -> Vec<serde_json::Value> {
            let clip = desk.library.get(ClipId(1)).unwrap().clip.clone();
            let facts =
                clip.facts.iter().filter(|(name, _)| name.as_str() == "mouse-overlay/settings");
            facts.map(|(_, own)| decode(&own.0).unwrap()).collect()
        };
        assert_eq!(looks(&desk), [serde_json::json!({ "look": "Heat" })]);

        let own = Blob(encode(&serde_json::json!({ "look": "Ink" })));
        let values = vec![(ClipId(1), own)];
        let op = ClipOp::SetFacts { name: CLIP_SETTINGS.to_owned(), values };
        desk.change("mouse-overlay", &op).1.unwrap();
        assert_eq!(looks(&desk), [serde_json::json!({ "look": "Ink" })]);
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(json["overlay"]["mouse"]["style"]["preset"], "heat");
    }

    #[test]
    fn only_a_clip_that_is_different_gets_another_version() {
        let scratch = Scratch::new("versions");
        let mut desk = desk(&scratch, &[1, 2, 3]);
        let before = versions(&desk);
        desk.scan();
        desk.look(&[ClipId(1)]);
        assert_eq!(versions(&desk), before);

        desk.change("tags", &tag(&[2])).1.unwrap();

        let after = versions(&desk);
        let is_same: Vec<bool> = before.iter().zip(&after).map(|(a, b)| a == b).collect();
        assert_eq!(is_same, [true, false, true]);
    }
}
