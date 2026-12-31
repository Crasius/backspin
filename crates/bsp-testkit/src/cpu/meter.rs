//! CPU time per thread and for the whole process between two marks of a run (`super` module
//! doc, Meter).
//!
//! - **Check-in.** A thread is measured once it calls [`check_in`] from code it runs anyway: the
//!   end-to-end check hands the engine a clock that checks in on every reading, and a callback
//!   that never reads the clock checks in itself. The first check-in registers the thread with
//!   its name; every later one costs a thread-local read and an atomic load until a mark comes.
//! - **Mark.** [`mark`] starts a new epoch and samples the process at once. Each checked-in
//!   thread samples itself at its first check-in after that: its cycles
//!   (`QueryThreadCycleTime`) and its kernel and user time (`GetThreadTimes`). A thread reads
//!   its own counters through its pseudo handle because a handle to another thread needs
//!   `OpenThread`, which rule `anticheat` bans in every crate (repo-lint RL016). The sample is
//!   late by the CPU the thread spends between the mark and that check-in: one round of a
//!   pipeline thread's loop.
//! - **Report.** [`report`] gives, per thread and for the process (`QueryProcessCycleTime`, every
//!   thread it ever ran), the CPU between two marks in milliseconds per second of the span. A
//!   thread created after the first mark counts from zero; one registered after it but created
//!   before counts from its registration and is flagged; one without a sample after the second
//!   mark is listed apart. What the checked-in threads do not cover is the rest of the process:
//!   driver threads, the system's pools, the test harness.
//! - **Cycles to time.** The cycles count the processor's time-stamp counter while the thread
//!   runs. Microsoft warns against reading them as time, because some processors vary the
//!   counter's rate \[docs: `QueryThreadCycleTime`\]; the meter converts them with a rate it
//!   measures on the host: the most cycles a busy thread counts per second of the QPC clock, best
//!   of three 30 ms spins at the first mark. The kernel and user times come in clock ticks and
//!   are printed next to the cycles for comparison only: over the same 10 s span the process's
//!   ticks gave 12.5 to 65.6 ms per second in runs whose cycles gave 32.3 to 33.8.
//!   Threads that run in bursts of tens of
//!   microseconds, as the pipeline's do, are charged by whole ticks of 15.6 ms \[untested\].

use std::cell::Cell;
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};

use super::platform::{self, CpuTimes};
use super::stages::{self, StageTotal};

/// Samples a slot keeps, by epoch: the marks of one measured span and a few more.
const SAMPLES: usize = 4;
/// One calibration spin (module doc, Cycles to time).
const SPIN: TimeSpan = TimeSpan::from_millis(30);

static EPOCH: AtomicU32 = AtomicU32::new(0);
static SLOTS: Mutex<Vec<Slot>> = Mutex::new(Vec::new());

thread_local! {
    /// The calling thread's slot and the epoch of its last sample.
    static SEEN: Cell<Option<(usize, u32)>> = const { Cell::new(None) };
}

fn slots() -> MutexGuard<'static, Vec<Slot>> {
    SLOTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A checked-in thread and its samples.
struct Slot {
    name: String,
    tid: u32,
    created: u64,
    /// The epoch at registration.
    joined: u32,
    samples: [Option<(u32, CpuTimes)>; SAMPLES],
}

impl Slot {
    fn sample(&self, epoch: u32) -> Option<CpuTimes> {
        let (at, times) = self.samples.get(epoch as usize % SAMPLES).copied().flatten()?;
        (at == epoch).then_some(times)
    }

    /// The first sample, taken at registration.
    fn first(&self) -> Option<CpuTimes> {
        self.sample(self.joined)
    }
}

/// Registers the calling thread at its first call, under `role` or else its thread name, and
/// samples its CPU time at its first call after each [`mark`] (module doc, Check-in).
pub fn check_in(role: Option<&'static str>) {
    let epoch = EPOCH.load(Ordering::Acquire);
    let seen = SEEN.get();
    if seen.is_some_and(|(_, sampled)| sampled == epoch) {
        return;
    }
    // A thread whose counters cannot be read is left out; the report shows it as not measured.
    let Ok(times) = platform::this_thread_cpu() else { return };
    let mut slots = slots();
    let index = seen.map_or_else(|| register(&mut slots, role, times.created, epoch), |s| s.0);
    if let Some(slot) = slots.get_mut(index)
        && let Some(sample) = slot.samples.get_mut(epoch as usize % SAMPLES)
    {
        *sample = Some((epoch, times));
    }
    SEEN.set(Some((index, epoch)));
}

/// A slot for the calling thread, named `role` or else its thread name; returns its index.
fn register(slots: &mut Vec<Slot>, role: Option<&str>, created: u64, epoch: u32) -> usize {
    let tid = platform::this_thread_id();
    let name = role.map(str::to_owned).or_else(|| std::thread::current().name().map(str::to_owned));
    let name = name.unwrap_or_else(|| format!("thread {tid}"));
    slots.push(Slot { name, tid, created, joined: epoch, samples: [None; SAMPLES] });
    slots.len() - 1
}

/// A point of the run: the epoch every checked-in thread samples at, and the process's CPU,
/// the clock and the stage totals at it.
pub struct Mark {
    epoch: u32,
    at: Timestamp,
    system: u64,
    process: CpuTimes,
    stages: Vec<StageTotal>,
}

/// Starts an epoch (module doc, Mark); the calling thread checks in at once. The first mark
/// measures the cycle rate first, so its spins fall before the span.
pub fn mark() -> io::Result<Mark> {
    cycles_per_second();
    stages::timing_cost();
    let epoch = EPOCH.fetch_add(1, Ordering::AcqRel) + 1;
    let (at, system) = (QpcClock.now(), platform::system_time());
    let process = platform::this_process_cpu()?;
    let stages = stages::totals();
    check_in(None);
    Ok(Mark { epoch, at, system, process, stages })
}

/// The most cycles a busy thread counts per second (module doc, Cycles to time).
fn cycles_per_second() -> f64 {
    static RATE: OnceLock<f64> = OnceLock::new();
    *RATE.get_or_init(|| (0..3).filter_map(|_| spin_rate().ok()).fold(0.0, f64::max))
}

fn spin_rate() -> io::Result<f64> {
    let (start, cycles) = (QpcClock.now(), platform::this_thread_cycles()?);
    while QpcClock.now().since(start) < SPIN {
        std::hint::spin_loop();
    }
    let spun = platform::this_thread_cycles()? - cycles;
    Ok(per_second(spun, QpcClock.now().since(start).as_secs_f64()))
}

#[expect(clippy::cast_precision_loss, reason = "cycle counts far below 2^52 per span")]
fn per_second(count: u64, seconds: f64) -> f64 {
    count as f64 / seconds
}

/// CPU used between two marks: cycles and kernel and user time.
#[derive(Clone, Copy, Debug, Default)]
struct Used {
    cycles: u64,
    kernel: u64,
    user: u64,
}

impl Used {
    fn between(from: CpuTimes, to: CpuTimes) -> Self {
        Self {
            cycles: to.cycles.saturating_sub(from.cycles),
            kernel: to.kernel.saturating_sub(from.kernel),
            user: to.user.saturating_sub(from.user),
        }
    }
}

/// One checked-in thread over the span.
struct ThreadUse {
    name: String,
    tid: u32,
    used: Used,
    /// Registered after the first mark although created before it (module doc, Report).
    late: bool,
}

/// The CPU of a span between two marks (module doc, Report); `Display` prints it.
pub struct CpuReport {
    seconds: f64,
    rate: f64,
    process: Used,
    threads: Vec<ThreadUse>,
    /// Threads without a sample after the second mark.
    unsampled: Vec<String>,
    stages: Vec<StageTotal>,
    timing_cost: f64,
}

/// The CPU between `from` and `to` (module doc, Report). Call it once the threads had time to
/// check in after `to`.
pub fn report(from: &Mark, to: &Mark) -> CpuReport {
    let mut threads = Vec::new();
    let mut unsampled = Vec::new();
    for slot in slots().iter() {
        let Some(end) = slot.sample(to.epoch) else {
            if slot.joined <= to.epoch {
                unsampled.push(format!("{} (tid {})", slot.name, slot.tid));
            }
            continue;
        };
        let born_inside = slot.created >= from.system;
        let (start, late) = match slot.sample(from.epoch) {
            Some(start) => (start, false),
            None if born_inside => (CpuTimes::default(), false),
            None => (slot.first().unwrap_or(end), true),
        };
        let used = Used::between(start, end);
        threads.push(ThreadUse { name: slot.name.clone(), tid: slot.tid, used, late });
    }
    threads.sort_by_key(|thread| std::cmp::Reverse(thread.used.cycles));
    CpuReport {
        seconds: to.at.since(from.at).as_secs_f64(),
        rate: cycles_per_second(),
        process: Used::between(from.process, to.process),
        threads,
        unsampled,
        stages: stages::between(&from.stages, &to.stages),
        timing_cost: stages::timing_cost(),
    }
}

impl CpuReport {
    /// How long the span was, in seconds.
    pub const fn span_seconds(&self) -> f64 {
        self.seconds
    }

    /// The CPU time the whole process used in the span, in seconds, from cycles.
    pub fn process_seconds(&self) -> f64 {
        per_second(self.process.cycles, self.rate)
    }

    /// Milliseconds of CPU per second of the span, from cycles.
    fn ms(&self, cycles: u64) -> f64 {
        per_second(cycles, self.rate * self.seconds) * 1_000.0
    }

    /// Milliseconds per second of the span, from 100 ns units.
    fn ms_of_hns(&self, hns: u64) -> f64 {
        per_second(hns, self.seconds) / 10_000.0
    }
}

impl fmt::Display for CpuReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let process = self.process;
        writeln!(
            f,
            "cpu over {:.2} s ({:.3} G cycles per busy second): process {:.2} ms/s by cycles, \
             {:.2} ms/s by ticks (user {:.2}, kernel {:.2})",
            self.seconds,
            self.rate / 1e9,
            self.ms(process.cycles),
            self.ms_of_hns(process.user + process.kernel),
            self.ms_of_hns(process.user),
            self.ms_of_hns(process.kernel),
        )?;
        let mut covered = 0;
        for thread in &self.threads {
            covered += thread.used.cycles;
            let late = if thread.late { ", checked in late" } else { "" };
            writeln!(
                f,
                "  cpu thread {} (tid {}): {:.3} ms/s (ticks: user {:.2}, kernel {:.2}){late}",
                thread.name,
                thread.tid,
                self.ms(thread.used.cycles),
                self.ms_of_hns(thread.used.user),
                self.ms_of_hns(thread.used.kernel),
            )?;
        }
        let rest = process.cycles.saturating_sub(covered);
        writeln!(f, "  cpu threads not checked in: {:.3} ms/s", self.ms(rest))?;
        if !self.unsampled.is_empty() {
            writeln!(f, "  cpu no sample after the end: {}", self.unsampled.join(", "))?;
        }
        if self.stages.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "  stages (CPU of the calling thread, inner stages included; one timing costs {:.2} \
             us):",
            self.timing_cost / self.rate * 1e6
        )?;
        for stage in &self.stages {
            let per_call = per_second(stage.cycles, self.rate) * 1e6 / per_second(stage.calls, 1.0);
            writeln!(
                f,
                "  stage {}: {:.3} ms/s, {per_call:.2} us per call, {:.1} calls/s",
                stage.name,
                self.ms(stage.cycles),
                per_second(stage.calls, self.seconds),
            )?;
        }
        Ok(())
    }
}
