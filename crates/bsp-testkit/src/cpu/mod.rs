//! CPU load and the recorder's process placement, for the end-to-end check under load (rule
//! `pipeline`, PL-07).
//!
//! - **Load** ([`CpuLoad`]): one busy thread per processor of a [`ProcessorMask`], each pinned to
//!   its processor with a hard thread affinity, in a process held at normal priority class. It
//!   stands for software that saturates the processors the recorder runs on at normal priority:
//!   a service or the game's own threads on that CCD. A busy thread spins on a flag with the
//!   processor's pause hint and never blocks, so it competes for every time slice the scheduler
//!   hands out at its priority. A keeper thread checks the class every 100 ms and restores
//!   normal when a tool lowered it: Process Lasso's `ProBalance`, for one, lowers a background
//!   process that hogs the CPU within a second, which would turn
//!   the load into one at the recorder's own class. [`CpuLoad::class_resets`] counts the restores.
//!   Each busy thread also pins itself again every 100 ms ([`CpuLoad::pins_restored`]), see
//!   Placement.
//! - **Placement** ([`HeldPlacement`]): what the recorder does to its own process
//!   (`bsp-recorder`'s `process` module): below-normal priority class, and default CPU sets on
//!   the processors of its CPU-set choice. The test passes the choice's effect on the host as a
//!   mask; the choice itself has one home, the recorder (its ignored test
//!   `this_machine_gets_a_choice` prints it), so nothing here decides it a second time. On some
//!   hosts something resets a process's default CPU sets, its hard affinity and its
//!   threads' affinities to every processor within 2 to 4 s, so the placement and
//!   the load's pins are applied again whenever a keeper finds them gone: the run then measures
//!   the processors the recorder chose, for its whole length. The recorder itself sets its CPU
//!   sets once.
//! - **State** ([`this_process`]): the priority class and hard affinity a process runs with, for a
//!   run's log. Launchers may set both: a launcher may hand a test binary a hard affinity in some
//!   runs and none in others of the same hour, and the idle priority class; a hard affinity wins
//!   over CPU sets \[docs: CPU Sets\].
//! - **Meter** ([`check_in`], [`mark`], [`report`]; design in `meter`): the CPU per second of
//!   every thread that checks in and of the whole process between two marks, for the recorder's
//!   CPU cost in the end-to-end check (rule `pipeline`, PL-07).
//! - **Stages** ([`Stage`], [`time_stages`]; design in `stages`): the CPU of named stages of a
//!   thread's work, off unless a test switches them on; the meter's report lists them.
//!
//! Everything acts on processor group 0 only: a machine with more than 64 logical processors
//! would need group-aware masks.

mod meter;
mod platform;
mod stages;

pub use meter::{CpuReport, Mark, check_in, mark, report};
pub use stages::{Stage, StageTimer, time_stages};

use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// How often the load's keeper checks its priority class (module doc).
const KEEP_EVERY: Duration = Duration::from_millis(100);

/// The process creation flag (`CommandExt::creation_flags`) that starts a child at normal
/// priority class: without it a child of a below-normal process inherits below-normal \[docs:
/// Scheduling Priorities\].
pub const NORMAL_PRIORITY_CLASS: u32 = platform::NORMAL_PRIORITY_CLASS;

/// Logical processors of processor group 0 as a bit mask, the form of `GROUP_AFFINITY::Mask`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessorMask(pub usize);

impl ProcessorMask {
    /// A mask written in hex, with or without `0x` (`FFFF0000`); `None` for anything else or an
    /// empty mask.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.trim().trim_start_matches("0x").trim_start_matches("0X");
        usize::from_str_radix(digits, 16).ok().filter(|&mask| mask != 0).map(Self)
    }

    /// The processor numbers in the mask, lowest first.
    pub fn processors(self) -> impl Iterator<Item = u32> {
        (0..usize::BITS).filter(move |bit| self.0 & (1 << bit) != 0)
    }

    pub fn count(self) -> u32 {
        self.0.count_ones()
    }
}

/// `FFFF0000 (LP 16-31)`: the hex mask and its processors.
impl fmt::Display for ProcessorMask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:X} (LP", self.0)?;
        let mut processors = self.processors().peekable();
        let mut first = true;
        while let Some(start) = processors.next() {
            let mut end = start;
            while processors.next_if_eq(&(end + 1)).is_some() {
                end += 1;
            }
            let separator = if first { " " } else { "," };
            first = false;
            if end == start {
                write!(f, "{separator}{start}")?;
            } else {
                write!(f, "{separator}{start}-{end}")?;
            }
        }
        f.write_str(")")
    }
}

/// Busy threads, one per processor of the mask, in a process held at normal priority class;
/// they stop and are joined on drop.
pub struct CpuLoad {
    stop: Arc<AtomicBool>,
    resets: Arc<AtomicU32>,
    /// The keeper's round, which tells the busy threads to check their pins.
    round: Arc<AtomicU32>,
    repins: Arc<AtomicU32>,
    /// The busy threads, then the keeper.
    threads: Vec<JoinHandle<()>>,
}

impl CpuLoad {
    /// Sets this process to normal priority class, starts one busy thread per processor in
    /// `mask`, each pinned to its processor, and the keeper (module doc).
    pub fn start(mask: ProcessorMask) -> io::Result<Self> {
        platform::set_normal_priority()?;
        let mut load = Self {
            stop: Arc::new(AtomicBool::new(false)),
            resets: Arc::new(AtomicU32::new(0)),
            round: Arc::new(AtomicU32::new(0)),
            repins: Arc::new(AtomicU32::new(0)),
            threads: Vec::new(),
        };
        for processor in mask.processors() {
            let stop = Arc::clone(&load.stop);
            let (round, repins) = (Arc::clone(&load.round), Arc::clone(&load.repins));
            let thread = thread::Builder::new()
                .name(format!("cpu load {processor}"))
                .spawn(move || spin(&stop, processor, &round, &repins))?;
            // On an error `load` drops here and stops the threads started so far.
            let _before = platform::pin(&thread, processor)?;
            load.threads.push(thread);
        }
        let (stop, resets) = (Arc::clone(&load.stop), Arc::clone(&load.resets));
        let round = Arc::clone(&load.round);
        let keeper =
            thread::Builder::new().name("cpu load keeper".to_owned()).spawn(move || {
                keep_normal_priority(&stop, &resets, &round);
            })?;
        load.threads.push(keeper);
        Ok(load)
    }

    /// How often the keeper restored normal priority class.
    pub fn class_resets(&self) -> u32 {
        self.resets.load(Ordering::Relaxed)
    }

    /// How often a busy thread found itself moved off its processor and pinned itself again
    /// (module doc, Load).
    pub fn pins_restored(&self) -> u32 {
        self.repins.load(Ordering::Relaxed)
    }
}

/// Spins until `stop`; at each new keeper round the thread pins itself to `processor` again and
/// counts the times it had been moved.
fn spin(stop: &AtomicBool, processor: u32, round: &AtomicU32, repins: &AtomicU32) {
    let alone = 1_usize << processor;
    let mut seen = round.load(Ordering::Relaxed);
    while !stop.load(Ordering::Relaxed) {
        std::hint::spin_loop();
        let now = round.load(Ordering::Relaxed);
        if now != seen {
            seen = now;
            if platform::pin_current(processor).is_ok_and(|before| before != alone) {
                repins.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// Every [`KEEP_EVERY`]: normal priority class again when a tool lowered it, and a new round for
/// the busy threads' pins.
fn keep_normal_priority(stop: &AtomicBool, resets: &AtomicU32, round: &AtomicU32) {
    while !stop.load(Ordering::Relaxed) {
        if platform::priority_class() != NORMAL_PRIORITY_CLASS
            && platform::set_normal_priority().is_ok()
        {
            resets.fetch_add(1, Ordering::Relaxed);
        }
        round.fetch_add(1, Ordering::Relaxed);
        thread::park_timeout(KEEP_EVERY);
    }
}

impl Drop for CpuLoad {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            // A busy thread only spins and the keeper only polls; neither can panic, and a test
            // that ends has no use for the report.
            let _ended = thread.join();
        }
    }
}

/// A process's priority class and hard affinity (module doc, State).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessState {
    pub priority_class: u32,
    pub affinity: ProcessorMask,
}

/// `below normal, affinity FFFFFFFF (LP 0-31)`.
impl fmt::Display for ProcessState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, affinity {}", platform::class_name(self.priority_class), self.affinity)
    }
}

/// The priority class and hard affinity of this process.
pub fn this_process() -> io::Result<ProcessState> {
    let affinity = ProcessorMask(platform::affinity()?);
    Ok(ProcessState { priority_class: platform::priority_class(), affinity })
}

/// The recorder's placement on this process, held for the whole run (module doc, Placement):
/// below-normal priority class and default CPU sets on the processors of a mask, with a hard
/// affinity on them too when pinned. A keeper thread applies the CPU sets and the affinity again
/// within 100 ms (`KEEP_EVERY`) when a tool reset them; it stops on drop.
pub struct HeldPlacement {
    stop: Arc<AtomicBool>,
    restores: Arc<AtomicU32>,
    keeper: Option<JoinHandle<()>>,
    ids: Vec<u32>,
}

impl HeldPlacement {
    /// Lowers this process to `BELOW_NORMAL_PRIORITY_CLASS` and sets its default CPU sets to the
    /// processors of `mask`, as the recorder does to itself; `pinned` adds the hard affinity,
    /// which wins over CPU sets \[docs: CPU Sets\] and which the recorder never sets. Every
    /// thread of the process without CPU sets of its own takes them, the ones running already
    /// included \[docs: `SetProcessDefaultCpuSetMasks`\].
    pub fn start(mask: ProcessorMask, pinned: bool) -> io::Result<Self> {
        platform::set_below_normal_priority()?;
        apply(mask, pinned)?;
        let ids = platform::default_cpu_set_ids()?;
        let stop = Arc::new(AtomicBool::new(false));
        let restores = Arc::new(AtomicU32::new(0));
        let (keeper_stop, keeper_restores) = (Arc::clone(&stop), Arc::clone(&restores));
        let keeper = thread::Builder::new()
            .name("cpu placement keeper".to_owned())
            .spawn(move || keep_placement(mask, pinned, &keeper_stop, &keeper_restores))?;
        Ok(Self { stop, restores, keeper: Some(keeper), ids })
    }

    /// The default CPU set ids Windows reported after the first placement, the form in which
    /// the recorder's choice names them.
    pub fn ids(&self) -> &[u32] {
        &self.ids
    }

    /// How often the keeper found the placement reset and applied it again.
    pub fn restores(&self) -> u32 {
        self.restores.load(Ordering::Relaxed)
    }
}

fn apply(mask: ProcessorMask, pinned: bool) -> io::Result<()> {
    platform::set_default_cpu_set_mask(mask.0)?;
    if pinned {
        platform::set_affinity(mask.0)?;
    }
    Ok(())
}

fn keep_placement(mask: ProcessorMask, pinned: bool, stop: &AtomicBool, restores: &AtomicU32) {
    while !stop.load(Ordering::Relaxed) {
        let sets_gone = platform::default_cpu_set_ids().is_ok_and(|ids| ids.is_empty());
        let pin_gone = pinned && platform::affinity().is_ok_and(|affinity| affinity != mask.0);
        if (sets_gone || pin_gone) && apply(mask, pinned).is_ok() {
            restores.fetch_add(1, Ordering::Relaxed);
        }
        thread::park_timeout(KEEP_EVERY);
    }
}

impl Drop for HeldPlacement {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(keeper) = self.keeper.take() {
            keeper.thread().unpark();
            // The keeper only polls; it cannot panic.
            let _ended = keeper.join();
        }
    }
}

/// The ids of this process's default CPU sets; empty when it has none.
pub fn default_cpu_sets() -> io::Result<Vec<u32>> {
    platform::default_cpu_set_ids()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_read_as_hex_and_name_their_processors() {
        let game_mode = ProcessorMask::parse("3FFF0000").unwrap();
        assert_eq!(game_mode.count(), 14);
        assert_eq!(game_mode.to_string(), "3FFF0000 (LP 16-29)");
        let ccd2 = ProcessorMask::parse("0xFFFF0000").unwrap();
        assert_eq!(ccd2.processors().collect::<Vec<_>>(), (16..32).collect::<Vec<_>>());
        assert_eq!(ProcessorMask(0b1011).to_string(), "B (LP 0-1,3)");
        assert_eq!(ProcessorMask::parse("0"), None);
        assert_eq!(ProcessorMask::parse("LP 16-31"), None);
    }
}
