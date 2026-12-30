//! The clips as add-ons see them ([`Library`]), in memory, and the thread that keeps them true and
//! writes what add-ons change ([`Librarian`]).
//!
//! - **Held while somebody needs lists.** Many hosts never need a clip (one beside a game reads
//!   what the game says), so nothing is read at the start: the first call of [`Library::clips`] has
//!   them read and waits for it. Once no add-on is awake the list goes again
//!   ([`Librarian::rest`]), and the few clips somebody still asks for are read each by itself
//!   ([`Library::some`]).
//! - **Reading** is a look into a list that never changes ([`Clips`]): a change makes a new list
//!   that shares every clip with the old one. An add-on's question is answered on its own thread.
//! - **Writing** goes through the clip's own lock (`bsp_store::library`), one change after the
//!   other, so two changes of an add-on never pass each other.
//! - **What changed says the catalogue** (`bsp_store::library::catalogue`), whoever changed it: a
//!   thread waits at the host's bell, and the librarian reads on from its last reading. It does so
//!   while the list rests too, so an open view of a resting add-on still hears of its clips. Until
//!   somebody asked for a clip, nobody has seen one and nothing is followed.
//! - **A clip that was saved** is told by its id at any time ([`ClipsChanged::saved`]); it is
//!   looked for by its id, for the word of it may come long after the user gave it another name.
//!
//! **A clip has a version** ([`Held::version`]). An operation on many clips makes one new list.
//!
//! It holds what the contract says of a clip and where its video lies, nothing else of the
//! sidecar.
//!
//! **What a moment is called** and a title the app made are in the user's language, as everywhere
//! in the app; the file keeps them in English. So another language reads the list again. The
//! words of the games are read from their packages for the first language that is not English.

mod clips;
pub(crate) mod pictures;
mod said;

use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};
use std::thread;

use backspin_contract::Blob;
use backspin_contract::clip::{ClipId, Described};
use backspin_contract::op::{ClipOp, Fault, FaultKind};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_i18n::t;
use bsp_i18n::{Language, set_language};
use bsp_model::clip::Sidecar;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::{Bell, Catalogue, Listed, Mark, Reader, Reading};
use bsp_store::library::{self, ClipEntry};

pub use self::clips::{Clips, Held, Library};
pub(crate) use self::said::clip_of;
use self::said::{described, held};
use crate::core::Telling;
use crate::{Alive, collections};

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
    /// Somebody asks for the list.
    Load,
    /// Nobody needs it any more.
    Rest,
    /// Somebody rang: there may be a step in the catalogue.
    News,
    /// Another program says that it changed these clips; an empty list means all.
    Look(Vec<ClipId>),
    /// The recorder wrote this new clip to that file.
    Saved(Telling, PathBuf),
    /// Somebody made a clip for an add-on: it is new for the app too. The answer is that the
    /// library has it.
    Made(PathBuf, Sender<()>),
    /// Runs when everything before it is done.
    After(Box<dyn FnOnce() + Send>),
    /// The host itself changed these.
    Touched(Vec<ClipId>),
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
        library.is_read_by(Arc::downgrade(&send), paths.clone());
        let mut desk = Desk::new(paths, Some(programs), library, Box::new(heard));
        desk.rings = Some(Arc::downgrade(&send));
        thread::Builder::new().name("bsp-host-library".into()).spawn(move || {
            // Dropped after the desk, which has the catalogue open.
            let _last = alive;
            let mut desk = desk;
            desk.run(&work);
        })?;
        Ok(Self(send))
    }

    pub(crate) fn look(&self, clips: Vec<ClipId>) {
        self.send(Work::Look(clips));
    }

    /// Nobody needs the list of all clips now (module doc).
    pub(crate) fn rest(&self) {
        self.send(Work::Rest);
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

    /// The host changed something of these clips: the app hears of it.
    pub(crate) fn touched(&self, clips: Vec<ClipId>) {
        self.send(Work::Touched(clips));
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
    /// Where the shipped packages lie; `None` in a process that knows its games by
    /// itself (`crate::testing::Clips`).
    programs: Option<PathBuf>,
    library: Library,
    heard: Box<dyn Fn(ClipsChanged) + Send>,
    /// What the clips of the list say of their moments, each once.
    described: HashSet<Arc<Described>>,
    /// Whom the bell of the catalogue wakes; a desk that is only asked needs none.
    rings: Option<Weak<Sender<Work>>>,
    /// The folders were looked at once: what somebody did to them while no program of ours ran.
    has_looked: bool,
    followed: Option<Followed>,
}

/// The catalogue the desk follows, since somebody asked for a clip first.
struct Followed {
    library: Arc<Catalogue>,
    /// Where the last reading ended.
    mark: Option<Mark>,
    bell: Option<Arc<Bell>>,
}

impl Drop for Followed {
    fn drop(&mut self) {
        if let Some(bell) = &self.bell {
            bell.silence();
        }
    }
}

impl Desk {
    pub(crate) fn new(
        paths: AppPaths,
        programs: Option<PathBuf>,
        library: Library,
        heard: Box<dyn Fn(ClipsChanged) + Send>,
    ) -> Self {
        Self {
            paths,
            programs,
            library,
            heard,
            described: HashSet::new(),
            rings: None,
            has_looked: false,
            followed: None,
        }
    }

    fn run(&mut self, work: &Receiver<Work>) {
        for work in work {
            match work {
                Work::Load => self.load(),
                Work::Rest => self.rest(),
                Work::News => self.tell_news(&[]),
                Work::Look(clips) => {
                    self.look(&clips);
                    self.tell_news(&clips);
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
                Work::Touched(clips) => {
                    self.tell_news(&clips);
                    self.tell(clips, true);
                }
                Work::Speak(tag) => {
                    let own = Language::of_tag(&tag).unwrap_or(&bsp_i18n::LANGUAGES[0]);
                    if self.speak(own) && self.followed.is_some() {
                        self.read_anew();
                        self.tell(Vec::new(), false);
                    }
                }
                Work::LearnGames => {
                    if self.followed.is_some() && self.learn_games() {
                        self.read_anew();
                        self.tell(Vec::new(), false);
                    }
                }
                Work::Change { addon, op, done } => {
                    let (changed, result) = self.change(&addon, &op);
                    self.tell_news(&changed);
                    if !changed.is_empty() {
                        self.tell(changed, true);
                    }
                    done(result.map(|()| Blob::default()));
                }
            }
        }
    }

    /// Whether the list is not held (module doc).
    fn is_let_go(&self) -> bool {
        self.library.known().is_none()
    }

    /// Reads the list when it is not held. Nobody has to hear of it: who has seen a clip was told of
    /// every change since.
    pub(crate) fn load(&mut self) {
        if self.followed.is_none() {
            self.learn_games();
        }
        self.load_clips();
    }

    /// The same where the games are this process's own already.
    pub(crate) fn load_clips(&mut self) {
        if !self.is_let_go() {
            return;
        }
        if self.followed.is_none() {
            let library = self.looked_at();
            self.follow(library);
        }
        let reading = self.read(true);
        self.put(&Clips::default(), &reading);
    }

    /// The catalogue as it is now, after the first look.
    fn looked_at(&mut self) -> Arc<Catalogue> {
        let library = Catalogue::now(&self.paths);
        if !std::mem::replace(&mut self.has_looked, true) {
            library.look();
        }
        library
    }

    fn rest(&mut self) {
        self.library.rest();
        self.described = HashSet::new();
        if let Some(followed) = &self.followed {
            followed.library.rest();
        }
    }

    /// Follows `library` from its next reading on.
    fn follow(&mut self, library: Arc<Catalogue>) {
        // Before that reading, so no step falls between the two.
        let bell = self.rings.clone().and_then(|desk| {
            hear(&library, desk)
                .inspect_err(|error| {
                    tracing::warn!("The library's news come with the next question: {error}");
                })
                .ok()
        });
        self.followed = Some(Followed { library, mark: None, bell });
    }

    /// What the followed catalogue says since the last reading, or anew; none before somebody asked
    /// for a clip. The user may have put the clips into another folder since.
    fn read(&mut self, is_anew: bool) -> Reading {
        let library = Catalogue::now(&self.paths);
        match &self.followed {
            None => return Reading::default(),
            Some(own) if Arc::ptr_eq(&own.library, &library) => {}
            Some(_) => self.follow(library),
        }
        let Some(own) = &mut self.followed else { return Reading::default() };
        let reading = own.library.read(own.mark.filter(|_| !is_anew));
        own.mark = reading.mark;
        reading
    }

    /// Another program changed these clips and may not have said so in the catalogue: their files are
    /// read again. For one that is not where it was, or none named, the folders are looked at.
    pub(crate) fn look(&self, clips: &[ClipId]) {
        let Some(own) = &self.followed else { return };
        let video = |id: &ClipId| {
            let clip = own.library.clip(bsp_model::ids::ClipId::from_u128(id.0))?;
            Some(clip.entry.video_path)
        };
        let videos: Option<Vec<PathBuf>> = clips.iter().map(video).collect();
        let videos = videos.filter(|videos| !videos.is_empty());
        if !videos.is_some_and(|videos| own.library.written(&videos)) {
            own.library.look();
        }
    }

    /// Reads the list again where it is held: everything in it may be said otherwise now.
    fn read_anew(&mut self) {
        if !self.is_let_go() {
            self.described.clear();
            let reading = self.read(true);
            self.take(&reading);
        }
    }

    /// Takes what changed since the last reading and tells of it, without the clips `but`, of which
    /// the caller tells.
    pub(crate) fn tell_news(&mut self, but: &[ClipId]) {
        let reading = self.read(false);
        if reading.is_empty() {
            return;
        }
        let mut changed = self.take(&reading);
        if reading.is_whole && !changed.is_empty() {
            return self.tell(Vec::new(), false);
        }
        changed.retain(|clip| !but.contains(clip));
        if !changed.is_empty() {
            self.tell(changed, false);
        }
    }

    /// Takes a reading into the list, where it is held; the clips that are others now, or gone.
    fn take(&mut self, reading: &Reading) -> Vec<ClipId> {
        let own = |id: &bsp_model::ids::ClipId| ClipId(id.as_u128());
        if let Some(known) = self.library.known() {
            return self.put(&known, reading);
        }
        let named = reading.clips.iter().map(|clip| &clip.entry.id).chain(&reading.gone);
        named.map(own).collect()
    }

    /// Makes the list of `known` and a reading; the clips that are others now, or gone.
    fn put(&mut self, known: &Clips, reading: &Reading) -> Vec<ClipId> {
        let new: Vec<Arc<Held>> = reading.clips.iter().map(|clip| self.held(known, clip)).collect();
        let is_known =
            |own: &Arc<Held>| known.get(own.clip.id).is_some_and(|before| Arc::ptr_eq(before, own));
        let mut changed: Vec<ClipId> =
            new.iter().filter(|own| !is_known(own)).map(|own| own.clip.id).collect();
        let mut named: HashSet<ClipId> = new.iter().map(|own| own.clip.id).collect();
        let gone = reading.gone.iter().map(|id| ClipId(id.as_u128()));
        let gone: Vec<ClipId> = gone.filter(|id| known.get(*id).is_some()).collect();
        named.extend(&gone);
        changed.extend(gone);
        let others = known.list.iter().filter(|own| !named.contains(&own.clip.id));
        let list = if reading.is_whole {
            changed.extend(others.map(|own| own.clip.id));
            new
        } else {
            others.cloned().chain(new).collect()
        };
        if self.is_let_go() || !changed.is_empty() {
            tracing::debug!("The library has {} clips.", list.len());
            self.library.set(Clips::new(list));
        }
        changed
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
        let Some(programs) = &self.programs else { return false };
        if bsp_i18n::language().tag == bsp_i18n::LANGUAGES[0].tag {
            return false;
        }
        let before = bsp_games::generation();
        let (_, problems) = bsp_games::load_installed(&self.paths, programs, None);
        for problem in problems {
            tracing::warn!("A game does not read: {problem}");
        }
        bsp_games::generation() != before
    }

    fn tell(&self, clips: Vec<ClipId>, is_ours: bool) {
        (self.heard)(ClipsChanged { clips, is_ours, saved: None, telling: None });
    }

    /// The clip as it is now; the very same one when nothing of it changed.
    fn held(&mut self, known: &Clips, clip: &Listed) -> Arc<Held> {
        let described = self.described(&clip.entry.sidecar);
        let new = held(&clip.entry, clip.is_here, described);
        match known.get(new.clip.id) {
            Some(own) if own.version == new.version => Arc::clone(own),
            _ => Arc::new(new),
        }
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

    /// Tells of a new clip: one the recorder waits for the word of, or one the host made.
    fn add(&mut self, entry: &ClipEntry, telling: Option<Telling>) {
        let (id, library) = (ClipId(entry.id.as_u128()), Catalogue::now(&self.paths));
        if library.clip(entry.id).is_none() {
            // Its writer could not say so in the catalogue.
            library.written(std::slice::from_ref(&entry.video_path));
        }
        self.tell_news(&[id]);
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
        let library = self.looked_at();
        let mut changed = Vec::new();
        let mut result = Ok(());
        let mut left = 0;
        for id in &clips {
            match change_one(&library, addon, op, *id) {
                Ok(is_changed) => changed.extend(is_changed.then_some(*id)),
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
        (changed, result)
    }
}

/// Sends the desk news each time the host's bell of `library` rings, until the bell is silenced.
fn hear(library: &Catalogue, desk: Weak<Sender<Work>>) -> io::Result<Arc<Bell>> {
    let bell = Arc::new(library.bell(Reader::Host)?);
    let own = Arc::clone(&bell);
    thread::Builder::new().name("bsp-host-bell".into()).spawn(move || {
        while own.wait().is_ok_and(|has_rung| has_rung) {
            if desk.upgrade().is_none_or(|desk| desk.send(Work::News).is_err()) {
                return;
            }
        }
    })?;
    Ok(bell)
}

/// Changes one clip; whether it was not so already.
fn change_one(library: &Catalogue, addon: &str, op: &ClipOp, id: ClipId) -> Result<bool, Fault> {
    let gone = || fault(FaultKind::Missing, t!("why.gone"));
    let known = library.clip(bsp_model::ids::ClipId::from_u128(id.0)).ok_or_else(gone)?;
    let entry = library::read_listed(&known.entry.video_path).map_err(|_| gone())?;
    let before = entry.sidecar.clone();
    let entry = match op {
        ClipOp::SetTitle { title, .. } => library::rename(&entry, title),
        _ => library::update_sidecar(&entry, |sidecar| apply(sidecar, addon, op, id)),
    };
    let entry = entry.map_err(|error| not_written(&error))?;
    Ok(entry.sidecar != before)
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
mod measure_tests;
#[cfg(test)]
mod tests {
    use bsp_model::clip::{ClipMarker, kinds};
    use bsp_model::collection::CollectionId;
    use bsp_model::event::{Confidence, EventSource, Mark};
    use bsp_model::time::TimeSpan;

    use super::*;
    use crate::scratch::Scratch;

    /// A library of these clips.
    pub(super) fn desk(scratch: &Scratch, clips: &[u128]) -> Desk {
        let folder = scratch.paths.clips_dir().join("cs2");
        std::fs::create_dir_all(&folder).unwrap();
        for id in clips {
            let json = include_str!("../../tests/clip.json");
            let json = json.replace("0a1b2c3d4e5f4a6b8c7d9e0f1a2b3c4d", &format!("{id:032x}"));
            std::fs::write(folder.join(format!("{id}.json")), json).unwrap();
            std::fs::write(folder.join(format!("{id}.mp4")), [7]).unwrap();
        }
        let (paths, library) = (scratch.paths.clone(), Library::default());
        let mut desk = Desk::new(paths, None, library, Box::new(|_| {}));
        desk.load();
        desk
    }

    /// Reads what somebody wrote into the folders by hand.
    fn look(desk: &mut Desk) {
        Catalogue::now(&desk.paths).look();
        desk.tell_news(&[]);
    }

    fn change(desk: &mut Desk, addon: &str, op: &ClipOp) -> (Vec<ClipId>, Result<(), Fault>) {
        let done = desk.change(addon, op);
        desk.tell_news(&[]);
        done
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

        let (changed, result) = change(&mut desk, "tags", &tag(&[1, 2, 3]));

        assert_eq!(changed, [ClipId(1), ClipId(3)]);
        let gone = "Its files were moved or deleted outside Backspin.";
        let fault = result.unwrap_err();
        assert_eq!(fault.kind, FaultKind::Missing);
        assert_eq!(fault.text, format!("2 of 3 clips are done. {gone}"));
        assert_eq!(desk.library.get(ClipId(3)).unwrap().clip.tags, ["best"]);
        let alone = change(&mut desk, "tags", &tag(&[2])).1.unwrap_err();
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
            change(&mut desk, "organise", &op).1.unwrap();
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
        look(&mut desk);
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
        look(&mut desk);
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
    pub(super) fn librarian(scratch: &Scratch) -> (Librarian, Library, Receiver<ClipsChanged>) {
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
    pub(super) fn all_is_done(librarian: &Librarian) {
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
        librarian.touched(vec![ClipId(1)]);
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

    /// Regression: from the first question on a host held every clip until its end, some 20 MB for
    /// 5,000 of them, also with no add-on awake.
    #[test]
    fn the_list_goes_when_nobody_needs_it_and_its_clips_are_told_and_read_all_the_same() {
        let scratch = Scratch::new("rest");
        drop(desk(&scratch, &[1, 2]));
        let (librarian, library, said) = librarian(&scratch);
        assert_eq!(library.clips().list.len(), 2);
        let before = library.get(ClipId(1)).unwrap();

        librarian.rest();
        all_is_done(&librarian);
        assert!(library.known().is_none(), "it went");
        assert_eq!(library.get(ClipId(1)), Some(before.clone()), "and the clip is the same one");
        assert!(library.known().is_none(), "one clip needs no list");

        let entry = library::read_entry(&before.video).unwrap();
        library::update_sidecar(&entry, |own| own.favourite = !own.favourite).unwrap();
        assert_eq!(said.recv().unwrap().clips, [ClipId(1)]);
        assert!(library.known().is_none(), "nor does the word of a change");
        assert_ne!(library.get(ClipId(1)).unwrap().version, before.version);
        assert_eq!(library.clips().list.len(), 2, "who needs the list has it again");
    }

    #[test]
    fn what_another_program_does_to_a_clip_is_told_by_itself_and_in_the_list_by_then() {
        let scratch = Scratch::new("elsewhere");
        drop(desk(&scratch, &[1, 2]));
        let (_librarian, library, said) = librarian(&scratch);
        let video = library.get(ClipId(1)).unwrap().video.clone();
        let renamed = library::rename(&library::read_entry(&video).unwrap(), "ace").unwrap();
        assert_eq!(said.recv().unwrap().clips, [ClipId(1)]);
        assert_eq!(library.get(ClipId(1)).unwrap().video, renamed.video_path);
        let gone = library::delete_clips(std::slice::from_ref(&renamed), library::Trigger::Owner);
        assert_eq!(gone.deleted, [renamed.id]);
        assert_eq!(said.recv().unwrap().clips, [ClipId(1)]);
        assert_eq!(library.get(ClipId(1)), None);
    }

    #[test]
    fn a_change_of_an_add_on_is_there_for_whoever_asks_next() {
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
        look(&mut desk);
        desk.read_anew();
        assert_eq!(versions(&desk), before);

        change(&mut desk, "tags", &tag(&[2])).1.unwrap();

        let after = versions(&desk);
        let is_same: Vec<bool> = before.iter().zip(&after).map(|(a, b)| a == b).collect();
        assert_eq!(is_same, [true, false, true]);
    }
}
