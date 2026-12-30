//! The pictures nobody looks at yet: clips saved before the recorder wrote pictures, or whose
//! picture went stale, get theirs here, once.
//!
//! The library's catalogue knows which clips these are ([`Catalogue::without_picture`]), newest
//! first, so nobody looks for them in the files: a library whose pictures are all there costs one
//! question on a worker, at the start and after each news.
//!
//! **One clip a turn.** A turn is a job on the app's workers, and its last act puts the next turn
//! behind whatever waits there by then. So a card's picture, a scan or a write waits behind one of
//! these pictures at most. A picture made here shows nowhere, so no turn wakes the UI.
//!
//! **It stands still** ([`Fill::set`]) while the page does not show, while a game may run and while
//! a card waits for its picture, and asks the catalogue again when it goes on. That way it makes no
//! picture a card's own job makes at the same time.
//!
//! **A clip that stays without a picture beside it**, because its video does not decode or its
//! folder takes no file, is tried once in the life of the page.
//!
//! In memory are [`AT_ONCE`] paths at most, and the ids of the clips tried in vain.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::picture::Stamp;
use ui_base::runtime::Spawner;

use super::job::{self, DiskTier, Maker, Request};
use super::key::ThumbKey;

/// How many clips the catalogue is asked for at a time (our own number).
const AT_ONCE: usize = 64;

/// The pictures left to make (module doc).
pub(super) struct Fill(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    library: Arc<Catalogue>,
    tier: Arc<Mutex<DiskTier>>,
    maker: Maker,
}

#[derive(Default)]
struct State {
    may_run: bool,
    /// A turn runs or waits for its worker.
    runs: bool,
    left: Left,
    /// The clips that stay without a picture beside them, as they were when they were tried.
    in_vain: HashSet<(ClipId, Stamp)>,
}

/// The clips the catalogue was not asked for yet.
#[derive(Default)]
enum Left {
    #[default]
    Nothing,
    All,
    Behind(Box<ClipEntry>),
}

impl Fill {
    pub fn new(library: Arc<Catalogue>, tier: Arc<Mutex<DiskTier>>, maker: Maker) -> Self {
        Self(Arc::new(Shared { state: Mutex::default(), library, tier, maker }))
    }

    /// There may be clips without a picture now.
    pub fn look(&self) {
        self.0.state().left = Left::All;
    }

    /// Whether pictures may be made now (module doc, It stands still).
    pub fn set(&self, may_run: bool, spawner: &Spawner) {
        let mut state = self.0.state();
        state.may_run = may_run;
        if may_run && !state.runs && !matches!(state.left, Left::Nothing) {
            state.runs = true;
            drop(state);
            next_turn(Run(self.0.clone()), VecDeque::new(), spawner);
        }
    }
}

/// The turns from a start to their end; one that panics ends them.
struct Run(Arc<Shared>);

impl Drop for Run {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let mut state = self.0.state();
            (state.runs, state.left) = (false, Left::All);
        }
    }
}

fn next_turn(run: Run, clips: VecDeque<Request>, spawner: &Spawner) {
    let behind = spawner.clone();
    spawner.spawn_quiet(move || {
        if let Some(clips) = run.0.turn(clips) {
            next_turn(run, clips, &behind);
        }
    });
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes the picture of the first of `clips`; what is left for the next turn, `None` after the
    /// last.
    fn turn(&self, mut clips: VecDeque<Request>) -> Option<VecDeque<Request>> {
        if clips.is_empty() {
            clips = self.ask();
        }
        let mut state = self.state();
        if !state.may_run {
            if !clips.is_empty() {
                state.left = Left::All;
            }
            state.runs = false;
            return None;
        }
        let Some(request) = clips.pop_front() else {
            state.runs = !matches!(state.left, Left::Nothing);
            return state.runs.then_some(clips);
        };
        let own = (request.key.id, request.key.stamp());
        state.in_vain.insert(own);
        drop(state);
        if job::keep(&request, &self.tier, &self.maker) {
            self.state().in_vain.remove(&own);
        }
        Some(clips)
    }

    /// The next clips without a picture that were not tried in vain.
    fn ask(&self) -> VecDeque<Request> {
        let last = match std::mem::take(&mut self.state().left) {
            Left::Nothing => return VecDeque::new(),
            Left::All => None,
            Left::Behind(last) => Some(last),
        };
        let mut found = self.library.without_picture(last.as_deref(), AT_ONCE);
        let mut state = self.state();
        let is_new = |own: &ClipEntry| !state.in_vain.contains(&(own.id, Stamp::of(own)));
        let clips = found
            .iter()
            .filter(|own| is_new(own))
            .map(|own| Request::of(ThumbKey::of(own, true, 0.0), own))
            .collect();
        // News that came meanwhile ask for all of them again.
        if found.len() == AT_ONCE
            && matches!(state.left, Left::Nothing)
            && let Some(last) = found.pop()
        {
            state.left = Left::Behind(Box::new(last));
        }
        clips
    }
}
