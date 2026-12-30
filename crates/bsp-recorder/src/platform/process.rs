//! The calling thread's own CPU time ([`thread_cpu`]) and the end of a process the recorder started
//! itself ([`process_end`]).

use std::io;
use std::os::windows::io::{AsHandle as _, AsRawHandle as _};
use std::process::Child;
use std::sync::OnceLock;
use std::time::Duration;

use bsp_model::time::{Clock, QpcClock, TimeSpan};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetCurrentThread, WaitForSingleObject};
use windows::Win32::System::WindowsProgramming::QueryThreadCycleTime;

/// The end of a child process, waited for apart from its [`Child`], which another thread may
/// kill meanwhile.
pub(crate) struct ProcessEnd(std::os::windows::io::OwnedHandle);

/// The end of `child`.
pub(crate) fn process_end(child: &Child) -> io::Result<ProcessEnd> {
    child.as_handle().try_clone_to_owned().map(ProcessEnd)
}

impl ProcessEnd {
    /// Blocks until the process ended, at most `limit`; whether it did.
    pub(crate) fn wait(&self, limit: Duration) -> bool {
        let limit = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: the handle is owned by `self` and open for the call; no pointer is passed.
        unsafe { WaitForSingleObject(HANDLE(self.0.as_raw_handle()), limit) == WAIT_OBJECT_0 }
    }
}

/// One spin of the cycle rate's measurement ([`thread_cpu`]).
const RATE_SPIN: TimeSpan = TimeSpan::from_millis(2);

/// The pseudo handle of the calling thread; it needs no closing.
fn current_thread() -> HANDLE {
    // SAFETY: no arguments; the call cannot fail.
    unsafe { GetCurrentThread() }
}

/// The cycles the calling thread has run for; 0 when Windows does not say.
fn thread_cycles() -> u64 {
    let mut cycles = 0_u64;
    let thread = current_thread();
    // SAFETY: the pseudo handle of the calling thread is always valid; `cycles` is a valid
    // local the call fills.
    let read = unsafe { QueryThreadCycleTime(thread, &raw mut cycles) };
    if read.is_ok() { cycles } else { 0 }
}

/// The CPU time the calling thread has used since it started.
///
/// From its cycle count (`QueryThreadCycleTime`), not from `GetThreadTimes`: that one charges
/// whole clock ticks of 15.6 ms and so misjudges a thread that runs in bursts of microseconds,
/// as the window thread does for every Raw Input report \[measured for the pipeline threads,
/// `bsp_testkit::cpu`\]. Microsoft warns against reading the cycles as time, because some
/// processors vary the counter's rate \[docs: `QueryThreadCycleTime`\]; they become time with a
/// rate measured on this host at the first call: the most cycles this thread counts per second
/// while it spins, best of three spins of 2 ms (6 ms of one core, once per process; a spin that
/// was preempted counts fewer cycles and loses). `Duration::ZERO` when the count cannot be read.
pub(crate) fn thread_cpu() -> Duration {
    static CYCLES_PER_SECOND: OnceLock<u128> = OnceLock::new();
    let rate = *CYCLES_PER_SECOND.get_or_init(|| {
        let spin = || {
            let (from, started) = (thread_cycles(), QpcClock.now());
            while QpcClock.now().since(started) < RATE_SPIN {
                std::hint::spin_loop();
            }
            let hns = u128::try_from(QpcClock.now().since(started).as_hns().max(1)).unwrap_or(1);
            u128::from(thread_cycles().saturating_sub(from)) * 10_000_000 / hns
        };
        (0..3).map(|_| spin()).max().unwrap_or(0)
    });
    if rate == 0 {
        return Duration::ZERO;
    }
    let nanos = u128::from(thread_cycles()) * 1_000_000_000 / rate;
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}
