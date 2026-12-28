//! Process priority, CPU sets and `EcoQoS` for the recorder's own process (PL-07). The pure
//! choice is [`crate::process::choose_cpu_sets`]; this file reads the topology and applies it.
//! It also reads the calling thread's own CPU time ([`thread_cpu`]) and waits for the end of a
//! process the recorder started itself ([`process_end`]).
//!
//! The two topology calls fill variable-length records. They are read into a `u64` buffer
//! (aligned for the records) and parsed from its bytes at offsets taken from the `windows`
//! struct definitions with `offset_of!`, so no record is dereferenced through a cast pointer.
#![warn(clippy::indexing_slicing)]

use std::io;
use std::mem::offset_of;
use std::os::windows::io::{AsHandle as _, AsRawHandle as _};
use std::process::Child;
use std::sync::OnceLock;
use std::time::Duration;

use bsp_model::time::{Clock, QpcClock, TimeSpan};

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::SystemInformation::{
    CACHE_RELATIONSHIP, CacheUnified, GROUP_AFFINITY, GetLogicalProcessorInformationEx,
    GetSystemCpuSetInformation, RelationCache, SYSTEM_CPU_SET_INFORMATION,
    SYSTEM_CPU_SET_INFORMATION_0_0, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetPriorityClass,
    SetProcessDefaultCpuSets, SetProcessInformation, WaitForSingleObject,
};
use windows::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use super::{size_u32, to_io};
use crate::process::{CpuSet, L3Cache, LogicalProcessor};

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

/// The pseudo handle of this process; it needs no closing.
fn current_process() -> HANDLE {
    // SAFETY: no arguments; the call cannot fail.
    unsafe { GetCurrentProcess() }
}

pub(crate) fn set_below_normal_priority() -> io::Result<()> {
    let process = current_process();
    // SAFETY: the pseudo handle of the current process is always valid; no pointer is passed.
    unsafe { SetPriorityClass(process, BELOW_NORMAL_PRIORITY_CLASS) }.map_err(|e| to_io(&e))
}

/// `EcoQoS` on (`on`) or explicitly off for the whole process.
pub(crate) fn set_eco_qos(on: bool) -> io::Result<()> {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
    };
    let process = current_process();
    // SAFETY: the pointer and size describe `state`, a live local of the documented type for
    // ProcessPowerThrottling; the call only reads it.
    unsafe {
        SetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_u32::<PROCESS_POWER_THROTTLING_STATE>(),
        )
    }
    .map_err(|e| to_io(&e))
}

pub(crate) fn set_default_cpu_sets(ids: &[u32]) -> io::Result<()> {
    let process = current_process();
    // SAFETY: the slice is valid for the call; the pseudo handle is always valid.
    let set = unsafe { SetProcessDefaultCpuSets(process, Some(ids)) };
    if set.as_bool() { Ok(()) } else { Err(io::Error::last_os_error()) }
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

/// The level-3 caches and the processors that share each.
pub(crate) fn l3_caches() -> io::Result<Vec<L3Cache>> {
    let mut len = 0_u32;
    // SAFETY: a size query: no buffer, `len` is a valid local the call writes.
    let probe = unsafe { GetLogicalProcessorInformationEx(RelationCache, None, &raw mut len) };
    if let Err(e) = probe
        && e.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()
    {
        return Err(to_io(&e));
    }
    let mut buffer = vec![0_u64; usize::try_from(len).unwrap_or(0).div_ceil(8)];
    let start = buffer.as_mut_ptr().cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    // SAFETY: `buffer` holds at least `len` bytes, aligned to 8 like the records; the call
    // writes at most `len` bytes and updates `len`.
    unsafe { GetLogicalProcessorInformationEx(RelationCache, Some(start), &raw mut len) }
        .map_err(|e| to_io(&e))?;
    Ok(parse_caches(&bytes_of(&buffer, len)))
}

/// Every CPU set of the system.
pub(crate) fn cpu_sets() -> io::Result<Vec<CpuSet>> {
    let mut len = 0_u32;
    // SAFETY: a size query: no buffer, `len` is a valid local the call writes.
    let probe = unsafe { GetSystemCpuSetInformation(None, 0, &raw mut len, None, None) };
    // SAFETY: reads this thread's last error, set by the call above.
    if !probe.as_bool() && unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
        return Err(io::Error::last_os_error());
    }
    let mut buffer = vec![0_u64; usize::try_from(len).unwrap_or(0).div_ceil(8)];
    let start = buffer.as_mut_ptr().cast::<SYSTEM_CPU_SET_INFORMATION>();
    // SAFETY: `buffer` holds at least `len` bytes, aligned to 8 like the records; the call
    // writes at most `len` bytes and updates `len`.
    let filled = unsafe { GetSystemCpuSetInformation(Some(start), len, &raw mut len, None, None) };
    if !filled.as_bool() {
        return Err(io::Error::last_os_error());
    }
    Ok(parse_cpu_sets(&bytes_of(&buffer, len)))
}

fn bytes_of(buffer: &[u64], len: u32) -> Vec<u8> {
    let len = usize::try_from(len).unwrap_or(0);
    buffer.iter().flat_map(|word| word.to_ne_bytes()).take(len).collect()
}

fn read<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    read(bytes, at).map(u16::from_ne_bytes)
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    read(bytes, at).map(u32::from_ne_bytes)
}

/// Walks records that start with their own size at `size_at`.
fn records(bytes: &[u8], size_at: usize) -> impl Iterator<Item = &[u8]> {
    let mut rest = bytes;
    std::iter::from_fn(move || {
        let size = usize::try_from(read_u32(rest, size_at)?).ok().filter(|&s| s > 0)?;
        let record = rest.get(..size)?;
        rest = rest.get(size..)?;
        Some(record)
    })
}

fn parse_caches(bytes: &[u8]) -> Vec<L3Cache> {
    let base = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
    let size_at = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size);
    let level_at = base + offset_of!(CACHE_RELATIONSHIP, Level);
    let type_at = base + offset_of!(CACHE_RELATIONSHIP, Type);
    let bytes_at = base + offset_of!(CACHE_RELATIONSHIP, CacheSize);
    let groups_at = base + offset_of!(CACHE_RELATIONSHIP, GroupCount);
    let masks_at = base + offset_of!(CACHE_RELATIONSHIP, Anonymous);
    let mask_size = size_of::<GROUP_AFFINITY>();
    let unified = CacheUnified.0.cast_unsigned();
    records(bytes, size_at)
        .filter(|r| r.get(level_at) == Some(&3) && read_u32(r, type_at) == Some(unified))
        .filter_map(|r| {
            // Windows before 20H2 leaves GroupCount at 0 and fills one mask.
            let groups = usize::from(read_u16(r, groups_at)?.max(1));
            let processors = (0..groups)
                .filter_map(|g| group_processors(r, masks_at + g * mask_size))
                .flatten()
                .collect();
            Some(L3Cache { bytes: read_u32(r, bytes_at)?, processors })
        })
        .collect()
}

/// The processors of one `GROUP_AFFINITY` at `at`.
fn group_processors(record: &[u8], at: usize) -> Option<Vec<LogicalProcessor>> {
    let mask = usize::from_ne_bytes(read(record, at + offset_of!(GROUP_AFFINITY, Mask))?);
    let group = read_u16(record, at + offset_of!(GROUP_AFFINITY, Group))?;
    let bits = u8::try_from(usize::BITS).unwrap_or(u8::MAX);
    Some(
        (0..bits)
            .filter(|bit| mask & (1 << bit) != 0)
            .map(|number| LogicalProcessor { group, number })
            .collect(),
    )
}

fn parse_cpu_sets(bytes: &[u8]) -> Vec<CpuSet> {
    let base = offset_of!(SYSTEM_CPU_SET_INFORMATION, Anonymous);
    let size_at = offset_of!(SYSTEM_CPU_SET_INFORMATION, Size);
    let id_at = base + offset_of!(SYSTEM_CPU_SET_INFORMATION_0_0, Id);
    let group_at = base + offset_of!(SYSTEM_CPU_SET_INFORMATION_0_0, Group);
    let number_at = base + offset_of!(SYSTEM_CPU_SET_INFORMATION_0_0, LogicalProcessorIndex);
    records(bytes, size_at)
        .filter_map(|r| {
            let processor =
                LogicalProcessor { group: read_u16(r, group_at)?, number: *r.get(number_at)? };
            Some(CpuSet { id: read_u32(r, id_at)?, processor })
        })
        .collect()
}
