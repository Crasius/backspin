//! The clips as the threads of the host read them ([`Library`]): a list that never changes once it is
//! made ([`Clips`]), while somebody needs lists, and else each clip by itself (`super`).

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use backspin_contract::clip::{Clip, ClipId, Described};
use backspin_contract::encode;
use backspin_contract::op::Query;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;

use super::{Work, said};

/// The most clips that are read each by itself while the list is let go: what a menu, a page or the
/// cards in view ask for. Reading one takes some 0.1 ms, the list of 5,000 clips some 50.
const FEW: usize = 64;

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
    /// What all of this is, as a number: the same as long as nothing of it changed, however often it
    /// was read. Whoever knows a clip knows by it whether that is still the same.
    pub version: u64,
}

impl Held {
    /// `own` with its version.
    pub(super) fn known_by(own: Self) -> Self {
        let mut hasher = DefaultHasher::new();
        encode(&own.clip).hash(&mut hasher);
        (&own.video, own.has_input, &own.described).hash(&mut hasher);
        Self { version: hasher.finish(), ..own }
    }
}

/// The clips at one time, the newest first.
#[derive(Default)]
pub struct Clips {
    pub(super) list: Vec<Arc<Held>>,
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
    source: OnceLock<Source>,
}

/// Where the clips come from.
struct Source {
    /// Who reads the list.
    desk: Weak<Sender<Work>>,
    paths: AppPaths,
}

#[derive(Default)]
enum Now {
    /// Nobody asked for a clip yet.
    #[default]
    Cold,
    /// Somebody waits for the list.
    Asked,
    Known(Arc<Clips>),
    /// Nobody needed the list any more.
    Resting,
}

impl Library {
    /// The clips now; the first call, and the first after a rest, has them read and waits for it
    /// (`super`). There are none without a librarian, as while the host ends.
    pub fn clips(&self) -> Arc<Clips> {
        let mut now = self.now();
        loop {
            match &*now {
                Now::Known(clips) => return Arc::clone(clips),
                Now::Asked => {}
                Now::Cold | Now::Resting => {
                    let desk = self.0.source.get().and_then(|source| source.desk.upgrade());
                    if desk.is_none_or(|desk| desk.send(Work::Load).is_err()) {
                        return Arc::default();
                    }
                    *now = Now::Asked;
                }
            }
            now = self.0.loaded.wait(now).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The clips `ids`, in a list that may hold others too: a few are read each by itself while the
    /// list rests.
    pub fn some(&self, ids: &[ClipId]) -> Arc<Clips> {
        let is_resting = matches!(&*self.now(), Now::Resting);
        match self.0.source.get().filter(|_| is_resting && ids.len() <= FEW) {
            Some(source) => source.read(ids),
            None => self.clips(),
        }
    }

    pub fn get(&self, id: ClipId) -> Option<Arc<Held>> {
        self.some(&[id]).get(id).cloned()
    }

    /// Who reads the clips at `paths` from now on.
    pub(super) fn is_read_by(&self, desk: Weak<Sender<Work>>, paths: AppPaths) {
        let _the_first_one_stays = self.0.source.set(Source { desk, paths });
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

    pub(super) fn set(&self, clips: Clips) {
        *self.now() = Now::Known(Arc::new(clips));
        self.0.loaded.notify_all();
    }

    /// Lets go of the list until somebody needs it again.
    pub(super) fn rest(&self) {
        let mut now = self.now();
        if matches!(&*now, Now::Known(_)) {
            *now = Now::Resting;
        }
    }

    /// The list, while it is held; never waits.
    pub(crate) fn known(&self) -> Option<Arc<Clips>> {
        match &*self.now() {
            Now::Known(clips) => Some(Arc::clone(clips)),
            Now::Cold | Now::Asked | Now::Resting => None,
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Source {
    fn read(&self, ids: &[ClipId]) -> Arc<Clips> {
        let library = Catalogue::now(&self.paths);
        let read = |id: &ClipId| {
            let own = library.clip(bsp_model::ids::ClipId::from_u128(id.0))?;
            let described = Arc::new(said::described(&own.entry.sidecar));
            Some(Arc::new(said::held(&own.entry, own.is_here, described)))
        };
        let clips = Clips::new(ids.iter().filter_map(read).collect());
        library.rest();
        Arc::new(clips)
    }
}
