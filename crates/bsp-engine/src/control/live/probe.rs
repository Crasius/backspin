//! What the control thread tells of each hand-over of the capture while a test listens
//! (`control::effects`, Holder): the switch gap's numbers of rule `pipeline`, PL-07, which the
//! end-to-end check of two games reads (`crate::e2e_multi_tests`), and of the buffers' capture
//! sessions (`control::live::capture`) how many started and how many frames each had out at most.
//! Test builds only; nothing but that count is kept until a test calls [`listen`].

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use bsp_capture::{CaptureStats, CaptureTarget};
use bsp_model::game::GameId;
use bsp_model::time::{TimeSpan, Timestamp};

use crate::clips::timeline::SessionSpecs;
use crate::ring::SharedRing;

static LISTENING: AtomicBool = AtomicBool::new(false);
static SWITCHES: Mutex<Vec<Switch>> = Mutex::new(Vec::new());
static BEGUN: Mutex<Vec<Begun>> = Mutex::new(Vec::new());
static CAPTURE_STARTS: AtomicU32 = AtomicU32::new(0);
static MOST_OUT: Mutex<Vec<(CaptureTarget, usize)>> = Mutex::new(Vec::new());

/// One hand-over: when the control thread decided it and how long it blocked for it (the
/// park and the resume or start).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Switch {
    pub(crate) decided: Timestamp,
    pub(crate) blocked: TimeSpan,
}

/// The stages of a buffer that began running (a start or a resume): its game, its ring and
/// specs and how long the begin took.
#[derive(Clone, Debug)]
pub(crate) struct Begun {
    pub(crate) game: GameId,
    pub(crate) ring: Weak<SharedRing>,
    pub(crate) specs: Weak<SessionSpecs>,
    pub(crate) took: TimeSpan,
}

/// Starts keeping what the control thread tells, from nothing.
pub(crate) fn listen() {
    lock(&SWITCHES).clear();
    lock(&BEGUN).clear();
    lock(&MOST_OUT).clear();
    LISTENING.store(true, Ordering::Release);
}

fn lock<T>(slot: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The control thread decided a hand-over at `decided` and was busy with it for `blocked`.
pub(crate) fn switched(decided: Timestamp, blocked: TimeSpan) {
    if LISTENING.load(Ordering::Acquire) {
        lock(&SWITCHES).push(Switch { decided, blocked });
    }
}

/// The stages of `game`'s buffer on `ring` and `specs` began running; the begin took `took`.
pub(crate) fn begun(
    game: &GameId,
    ring: &Arc<SharedRing>,
    specs: &Arc<SessionSpecs>,
    took: TimeSpan,
) {
    if LISTENING.load(Ordering::Acquire) {
        let (ring, specs) = (Arc::downgrade(ring), Arc::downgrade(specs));
        lock(&BEGUN).push(Begun { game: game.clone(), ring, specs, took });
    }
}

/// The hand-overs and begins told so far.
pub(crate) fn told() -> (Vec<Switch>, Vec<Begun>) {
    (lock(&SWITCHES).clone(), lock(&BEGUN).clone())
}

/// The session on `target` parks or stops with `stats`.
pub(crate) fn rests(target: CaptureTarget, stats: &CaptureStats) {
    if LISTENING.load(Ordering::Acquire) {
        let most = stats.lent.iter().rposition(|frames| *frames > 0).map_or(0, |others| others + 1);
        let mut sessions = lock(&MOST_OUT);
        sessions.retain(|(of, _)| *of != target);
        sessions.push((target, most));
    }
}

/// The most frames each session had out at once by its last park or its stop, added up.
pub(crate) fn most_out() -> usize {
    lock(&MOST_OUT).iter().map(|(_, most)| most).sum()
}

/// A buffer started a capture session.
pub(crate) fn capture_started() {
    CAPTURE_STARTS.fetch_add(1, Ordering::Relaxed);
}

/// The capture sessions the buffers of this process started so far.
pub(crate) fn capture_starts() -> u32 {
    CAPTURE_STARTS.load(Ordering::Relaxed)
}
