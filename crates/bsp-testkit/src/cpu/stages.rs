//! Stage timers: the CPU a named stage of a thread's work costs (`super` module doc, Stages).
//!
//! A [`Stage`] is a static at the code it times; [`Stage::time`] returns a guard that adds the
//! calling thread's cycles between its creation and its drop (`QueryThreadCycleTime`), so time a
//! thread spends waiting is not counted. Stages nest, and an outer stage includes its inner ones.
//! They are off until [`time_stages`] switches them on; off, a timing is one atomic load. On, a
//! timing reads the thread's cycles twice; [`super::CpuReport`] prints what that costs, measured
//! at the first mark.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use super::platform;

/// Timings the cost measurement averages.
const COST_ROUNDS: u64 = 1_000;

static TIMING: AtomicBool = AtomicBool::new(false);
static LISTED: Mutex<Vec<&'static Stage>> = Mutex::new(Vec::new());

fn listed() -> MutexGuard<'static, Vec<&'static Stage>> {
    LISTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Switches the stage timers on or off for the whole process.
pub fn time_stages(on: bool) {
    TIMING.store(on, Ordering::Release);
}

/// A named stage and its totals so far.
pub struct Stage {
    name: &'static str,
    cycles: AtomicU64,
    calls: AtomicU64,
    listed: AtomicBool,
}

impl Stage {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            cycles: AtomicU64::new(0),
            calls: AtomicU64::new(0),
            listed: AtomicBool::new(false),
        }
    }

    /// Times the stage until the guard drops, while the timers are on (module doc).
    pub fn time(&'static self) -> StageTimer {
        if !TIMING.load(Ordering::Relaxed) {
            return StageTimer(None);
        }
        if !self.listed.swap(true, Ordering::AcqRel) {
            listed().push(self);
        }
        StageTimer(platform::this_thread_cycles().ok().map(|start| (self, start)))
    }
}

/// Adds the calling thread's cycles since its creation to its stage when it drops.
pub struct StageTimer(Option<(&'static Stage, u64)>);

impl Drop for StageTimer {
    fn drop(&mut self) {
        let Some((stage, start)) = self.0 else { return };
        let Ok(now) = platform::this_thread_cycles() else { return };
        stage.cycles.fetch_add(now.saturating_sub(start), Ordering::Relaxed);
        stage.calls.fetch_add(1, Ordering::Relaxed);
    }
}

/// A stage's totals at one point.
#[derive(Clone, Debug)]
pub(super) struct StageTotal {
    pub(super) name: &'static str,
    pub(super) cycles: u64,
    pub(super) calls: u64,
}

/// Every stage timed so far, with its totals.
pub(super) fn totals() -> Vec<StageTotal> {
    listed()
        .iter()
        .map(|stage| StageTotal {
            name: stage.name,
            cycles: stage.cycles.load(Ordering::Relaxed),
            calls: stage.calls.load(Ordering::Relaxed),
        })
        .collect()
}

/// What each stage called between two totals added, most cycles first; a stage first timed
/// after `from` counts from zero, and one not called between them is left out.
pub(super) fn between(from: &[StageTotal], to: &[StageTotal]) -> Vec<StageTotal> {
    let mut spans: Vec<StageTotal> = to
        .iter()
        .map(|end| {
            let start = from.iter().find(|start| start.name == end.name);
            StageTotal {
                name: end.name,
                cycles: end.cycles.saturating_sub(start.map_or(0, |s| s.cycles)),
                calls: end.calls.saturating_sub(start.map_or(0, |s| s.calls)),
            }
        })
        .filter(|span| span.calls > 0)
        .collect();
    spans.sort_by_key(|span| std::cmp::Reverse(span.cycles));
    spans
}

/// The cycles one timing costs on the calling thread: two cycle reads, the mean of
/// [`COST_ROUNDS`], measured once.
pub(super) fn timing_cost() -> f64 {
    static COST: OnceLock<f64> = OnceLock::new();
    *COST.get_or_init(|| {
        let reads = || platform::this_thread_cycles().unwrap_or(0);
        let start = reads();
        for _ in 0..COST_ROUNDS {
            let begin = reads();
            std::hint::black_box(reads().saturating_sub(begin));
        }
        let spent = reads().saturating_sub(start);
        #[expect(clippy::cast_precision_loss, reason = "a few million cycles")]
        let cost = spent as f64 / COST_ROUNDS as f64;
        cost
    })
}
