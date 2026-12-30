//! The clips as add-ons see them ([`Library`]), in memory, and the thread that keeps them true and
//! writes what add-ons change ([`Librarian`]).
//!
//! - **Cold until somebody asks.** Many hosts never need a clip (one beside a game reads what the
//!   game says), so nothing is read at the start: the first call of [`Library::clips`] has them
//!   read and waits for it. Until then a change is only told, never read: whoever asks later reads
//!   the files as they are then. A clip that was saved is told by its id at any time
//!   ([`ClipsChanged::saved`]).
//! - **Reading** is a look into a list that never changes ([`Clips`]): a change makes a new list
//!   that shares every clip with the old one. An add-on's question is answered on its own thread.
//! - **Writing** goes through the clip's own lock (`bsp_store::library`), one change after the
//!   other, so two changes of an add-on never pass each other.
//! - **Who tells of a change**: the app names the clips it changed, the recorder names the clip
//!   it saved, and what an add-on changed the librarian knows itself. A clip whose file is no
//!   longer where it was (renamed, deleted) is looked for by a new scan, which reads only what
//!   changed; one that was just saved by its id in the catalogue, for the word of it may come long
//!   after the user gave it another name.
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
mod said;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread;

use backspin_contract::Blob;
use backspin_contract::clip::{Clip, ClipId, Described};
use backspin_contract::op::{ClipOp, Fault, FaultKind, Query};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_i18n::t;
use bsp_i18n::{Language, set_language};
use bsp_model::clip::Sidecar;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, ClipEntry};
use bsp_store::{AppPaths, settings_file};

pub(crate) use self::said::clip_of;
use self::said::{described, held};
use crate::core::Telling;
use crate::{Alive, collections};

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
    pub(crate) fn new(mut list: Vec<Arc<Held>>) -> Self {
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
    now: Mutex<Now>,
    loaded: Condvar,
    /// Who reads them.
    desk: OnceLock<Weak<Sender<Work>>>,
}

#[derive(Default)]
enum Now {
    /// Nobody asked for a clip yet.
    #[default]
    Cold,
    /// Somebody waits for them.
    Asked,
    Known(Arc<Clips>),
}

impl Library {
    /// The clips now; the first call has them read and waits for it (module doc). There are none
    /// without a librarian, as while the host ends.
    pub fn clips(&self) -> Arc<Clips> {
        let mut now = self.now();
        loop {
            match &*now {
                Now::Known(clips) => return Arc::clone(clips),
                Now::Asked => {}
                Now::Cold => {
                    let desk = self.0.desk.get().and_then(Weak::upgrade);
                    if desk.is_none_or(|desk| desk.send(Work::Load).is_err()) {
                        return Arc::default();
                    }
                    *now = Now::Asked;
                }
            }
            now = self.0.loaded.wait(now).unwrap_or_else(PoisonError::into_inner);
        }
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
        *self.now() = Now::Known(Arc::new(clips));
        self.0.loaded.notify_all();
    }

    /// The clips, if somebody asked for them before; never waits.
    pub(crate) fn known(&self) -> Option<Arc<Clips>> {
        match &*self.now() {
            Now::Known(clips) => Some(Arc::clone(clips)),
            Now::Cold | Now::Asked => None,
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the librarian says about the library.
pub(crate) struct ClipsChanged {
    /// Empty means anything may have changed.
    pub(crate) clips: Vec<ClipId>,
    /// Whether the host changed them, so the app must hear of it.
    pub(crate) is_ours: bool,
    /// The clip that is new: the recorder saved it, or it was made for an add-on.
    pub(crate) saved: Option<ClipId>,
    /// The recorder waits until everybody has heard of it.
    pub(crate) telling: Option<Arc<Telling>>,
}

enum Work {
    /// Somebody asks for the clips for the first time.
    Load,
    /// Reads these clips again; an empty list means all.
    Look(Vec<ClipId>),
    /// The recorder wrote this new clip to that file.
    Saved(Telling, PathBuf),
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
pub struct Librarian(Arc<Sender<Work>>);

impl Librarian {
    /// Starts the thread, which reads nothing yet and has the catalogue open later. `heard` runs on
    /// it after every change.
    pub(crate) fn start(
        (paths, programs): (AppPaths, PathBuf),
        library: Library,
        alive: Alive,
        heard: impl Fn(ClipsChanged) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (send, work) = channel();
        let send = Arc::new(send);
        let _first = library.0.desk.set(Arc::downgrade(&send));
        let desk = Desk::new(paths, programs, library, Box::new(heard));
        thread::Builder::new().name("bsp-host-library".into()).spawn(move || {
            let _last = alive;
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

    /// The recorder wrote a clip to `video`.
    pub(crate) fn saved(&self, telling: Telling, video: PathBuf) {
        self.send(Work::Saved(telling, video));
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
        for work in work {
            match work {
                Work::Load => self.load(),
                Work::Look(clips) => {
                    self.look(&clips);
                    self.tell(clips, false);
                }
                Work::Saved(telling, video) => {
                    let id = bsp_model::ids::ClipId::from_u128(telling.clip.0);
                    // Under the name it has now, or on a copy alone (module doc).
                    if let Some(clip) = Catalogue::now(&self.paths).find(id, &video) {
                        self.add(&clip.entry, Some(telling));
                    } else {
                        tracing::info!("A clip went before an add-on could hear of it.");
                    }
                }
                Work::After(it) => it(),
                Work::Made(video, done) => {
                    match library::read_entry(&video) {
                        Ok(entry) => self.add(&entry, None),
                        Err(error) => tracing::warn!("A new clip does not read: {error}"),
                    }
                    let _nobody_waits = done.send(());
                }
                Work::Touched(clip) => {
                    self.look(&[clip]);
                    self.tell(vec![clip], true);
                }
                Work::Speak(tag) => {
                    let own = Language::of_tag(&tag).unwrap_or(&bsp_i18n::LANGUAGES[0]);
                    if self.speak(own) && !self.is_cold() {
                        self.scan();
                        self.tell(Vec::new(), false);
                    }
                }
                Work::LearnGames => {
                    if !self.is_cold() && self.learn_games() {
                        self.scan();
                        self.tell(Vec::new(), false);
                    }
                }
                Work::Change { addon, op, done } => {
                    self.load();
                    let (changed, result) = self.change(&addon, &op);
                    if !changed.is_empty() {
                        self.tell(changed, true);
                    }
                    done(result.map(|()| Blob::default()));
                }
            }
        }
    }

    /// Whether nobody asked for a clip yet (module doc).
    fn is_cold(&self) -> bool {
        self.library.known().is_none()
    }

    /// Reads the clips for the first time. Nobody has to hear of it: who has seen a clip has asked
    /// for them before.
    fn load(&mut self) {
        if self.is_cold() {
            self.learn_games();
            self.scan();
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
        (self.heard)(ClipsChanged { clips, is_ours, saved: None, telling: None });
    }

    /// The folders as the settings have them now.
    fn paths(&self) -> AppPaths {
        self.paths.clone().with_storage(&settings_file::load(&self.paths).settings.storage)
    }

    pub(crate) fn scan(&mut self) {
        let found = library::scan(&self.paths());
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
        let Some(known) = self.library.known() else { return };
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

    /// Takes a new clip in: one the recorder waits for the word of, or one the host made.
    fn add(&mut self, entry: &ClipEntry, telling: Option<Telling>) {
        if !self.is_cold() {
            self.put(std::slice::from_ref(entry));
        }
        let id = ClipId(entry.id.as_u128());
        let (is_ours, telling) = (telling.is_none(), telling.map(Arc::new));
        (self.heard)(ClipsChanged { clips: vec![id], is_ours, saved: Some(id), telling });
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

#[cfg(test)]
mod tests {
    use bsp_model::clip::{ClipMarker, kinds};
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

    /// The library's thread over these clips, and what it says.
    fn librarian(scratch: &Scratch) -> (Librarian, Library, Receiver<ClipsChanged>) {
        let (library, (says, said)) = (Library::default(), channel());
        let heard = move |changed| says.send(changed).unwrap();
        (starts(scratch, &library, heard), library, said)
    }

    fn starts(
        scratch: &Scratch,
        library: &Library,
        heard: impl Fn(ClipsChanged) + Send + 'static,
    ) -> Librarian {
        let (alive, gone) = channel();
        scratch.goes_after(gone);
        let folders = (scratch.paths.clone(), PathBuf::new());
        Librarian::start(folders, library.clone(), alive, heard).unwrap()
    }

    /// The recorder's word of a clip, whose answer nobody waits for.
    fn word_of(clip: u128) -> Telling {
        Telling { clip: ClipId(clip), events: channel().0 }
    }

    /// Everything given to the librarian before is done.
    fn all_is_done(librarian: &Librarian) {
        let (done, is_done) = channel();
        librarian.after(move || done.send(()).unwrap());
        is_done.recv().unwrap();
    }

    /// Regression: every host read the whole library at its start, also one beside a game that no
    /// add-on ever asked for a clip.
    #[test]
    fn no_clip_is_read_until_somebody_asks_and_a_saved_one_is_told_all_the_same() {
        let scratch = Scratch::new("cold");
        drop(desk(&scratch, &[1, 2]));
        let (librarian, library, said) = librarian(&scratch);

        librarian.look(vec![ClipId(1)]);
        librarian.learn_games();
        librarian.touched(ClipId(1));
        librarian.saved(word_of(2), scratch.paths.clips_dir().join("cs2/2.mp4"));
        all_is_done(&librarian);
        assert!(library.known().is_none(), "nobody asked");
        let told: Vec<_> = said.try_iter().map(|own| (own.clips, own.is_ours, own.saved)).collect();
        let [one, two] = [ClipId(1), ClipId(2)];
        assert_eq!(
            told,
            [(vec![one], false, None), (vec![one], true, None), (vec![two], false, Some(two))]
        );

        assert_eq!(library.clips().list.len(), 2, "whoever hears of the clip finds it");
        assert!(library.known().is_some());
        all_is_done(&librarian);
        assert_eq!(said.try_iter().count(), 0, "reading them changed none");
    }

    /// A clip that is saved while the clips are read for the first time is in the list by the time
    /// anybody hears of it, and what was to wait for it comes after.
    #[test]
    fn a_clip_saved_during_the_first_reading_is_told_once_and_before_what_waits_for_it() {
        let scratch = Scratch::new("first-reading");
        drop(desk(&scratch, &[1, 2]));
        let (library, (says, said)) = (Library::default(), channel());
        let (own, saw) = (library.clone(), says.clone());
        let heard = move |changed: ClipsChanged| {
            let is_there = |id| own.known().is_some_and(|clips| clips.get(id).is_some());
            says.send(changed.saved.map(|id| (id, is_there(id)))).unwrap();
        };
        let librarian = starts(&scratch, &library, heard);
        // The reading finds the clip, and only then the recorder's word of it is read.
        librarian.send(Work::Load);
        librarian.saved(word_of(2), scratch.paths.clips_dir().join("cs2/2.mp4"));
        librarian.after(move || saw.send(None).unwrap());
        assert_eq!(said.recv().unwrap(), Some((ClipId(2), true)));
        assert_eq!(said.recv().unwrap(), None, "told once, and before its game is over");
        assert_eq!(library.clips().list.len(), 2);
    }

    /// Regression: the recorder's word waits for a host to start, and only the path said which clip
    /// it was. One that was renamed meanwhile was never told of, and when another clip had taken the
    /// name, that one was.
    #[test]
    fn a_saved_clip_is_the_one_that_was_saved_whatever_its_file_is_called_by_now() {
        let scratch = Scratch::new("saved-renamed");
        drop(desk(&scratch, &[1, 2]));
        let clips = scratch.paths.clips_dir().join("cs2");
        let video = clips.join("1.mp4");
        library::rename(&library::read_entry(&video).unwrap(), "ace").unwrap();
        library::rename(&library::read_entry(&clips.join("2.mp4")).unwrap(), "1").unwrap();
        assert!(video.exists(), "another clip has the name now");
        let (librarian, _library, said) = librarian(&scratch);

        librarian.saved(word_of(1), video.clone());
        librarian.saved(word_of(7), video);
        all_is_done(&librarian);

        let told: Vec<_> = said.try_iter().map(|own| own.saved).collect();
        assert_eq!(told, [Some(ClipId(1))], "and nobody hears of one that is gone");
    }

    #[test]
    fn a_change_of_an_add_on_reads_the_clips_first() {
        let scratch = Scratch::new("cold-change");
        drop(desk(&scratch, &[1]));
        let (librarian, library, _said) = librarian(&scratch);
        let (done, result) = channel();
        librarian.change("tags", tag(&[1]), move |own| done.send(own).unwrap());
        assert!(result.recv().unwrap().is_ok());
        assert_eq!(library.get(ClipId(1)).unwrap().clip.tags, ["best"]);
    }

    #[test]
    fn without_a_librarian_there_is_no_clip_and_nobody_waits() {
        let scratch = Scratch::new("no-librarian");
        let (librarian, library, _said) = librarian(&scratch);
        drop(librarian);
        assert_eq!(library.clips().list.len(), 0);
        assert_eq!(Library::default().clips().list.len(), 0);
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
