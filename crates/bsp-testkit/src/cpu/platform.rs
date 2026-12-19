//! The Win32 calls of the CPU load, the placement and the CPU meter, each behind a safe function.
#![expect(unsafe_code, reason = "thread affinity, priority class, CPU set and CPU time calls")]

use std::io;
use std::os::windows::io::AsRawHandle;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::SystemInformation::{GROUP_AFFINITY, GetSystemTimePreciseAsFileTime};
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread,
    GetCurrentThreadId, GetPriorityClass, GetProcessAffinityMask, GetProcessDefaultCpuSets,
    GetProcessTimes, GetThreadTimes, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS,
    NORMAL_PRIORITY_CLASS as NORMAL, PROCESS_CREATION_FLAGS, REALTIME_PRIORITY_CLASS,
    SetPriorityClass, SetProcessAffinityMask, SetProcessDefaultCpuSetMasks, SetThreadAffinityMask,
};
use windows::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};

pub(super) const NORMAL_PRIORITY_CLASS: u32 = NORMAL.0;

/// The CPU time a thread or a process used so far: its processor cycles, and its kernel and user
/// time in 100 ns units; with its creation as a system time (100 ns since 1601).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CpuTimes {
    pub(super) cycles: u64,
    pub(super) kernel: u64,
    pub(super) user: u64,
    pub(super) created: u64,
}

fn hns(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// The calling thread's processor cycles so far.
pub(super) fn this_thread_cycles() -> io::Result<u64> {
    let mut cycles = 0_u64;
    let thread = current_thread();
    // SAFETY: the pseudo handle of the calling thread is always valid and carries
    // THREAD_QUERY_INFORMATION; `cycles` is a valid local the call writes.
    unsafe { QueryThreadCycleTime(thread, &raw mut cycles) }?;
    Ok(cycles)
}

/// The calling thread's CPU time so far.
pub(super) fn this_thread_cpu() -> io::Result<CpuTimes> {
    let cycles = this_thread_cycles()?;
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    let thread = current_thread();
    // SAFETY: as above; the four pointers are valid locals the call writes.
    unsafe {
        GetThreadTimes(thread, &raw mut created, &raw mut exited, &raw mut kernel, &raw mut user)
    }?;
    Ok(CpuTimes { cycles, kernel: hns(kernel), user: hns(user), created: hns(created) })
}

/// This process's CPU time so far, every thread it ever ran included.
pub(super) fn this_process_cpu() -> io::Result<CpuTimes> {
    let mut cycles = 0_u64;
    let process = current_process();
    // SAFETY: the pseudo handle of the current process is always valid and carries
    // PROCESS_QUERY_LIMITED_INFORMATION; `cycles` is a valid local the call writes.
    unsafe { QueryProcessCycleTime(process, &raw mut cycles) }?;
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: as above; the four pointers are valid locals the call writes.
    unsafe {
        GetProcessTimes(process, &raw mut created, &raw mut exited, &raw mut kernel, &raw mut user)
    }?;
    Ok(CpuTimes { cycles, kernel: hns(kernel), user: hns(user), created: hns(created) })
}

/// The calling thread's id.
pub(super) fn this_thread_id() -> u32 {
    // SAFETY: no arguments; the call cannot fail.
    unsafe { GetCurrentThreadId() }
}

/// The system time now, in 100 ns since 1601, the unit of a thread's creation time.
pub(super) fn system_time() -> u64 {
    // SAFETY: no arguments; the call cannot fail.
    hns(unsafe { GetSystemTimePreciseAsFileTime() })
}

/// The pseudo handle of this process; it needs no closing.
fn current_process() -> HANDLE {
    // SAFETY: no arguments; the call cannot fail.
    unsafe { GetCurrentProcess() }
}

/// Pins `thread` to logical processor `processor` of group 0 with a hard affinity; returns the
/// thread's affinity mask before the call.
pub(super) fn pin(thread: &JoinHandle<()>, processor: u32) -> io::Result<usize> {
    let mask =
        1_usize.checked_shl(processor).ok_or_else(|| io::Error::other("no such processor"))?;
    let handle = HANDLE(thread.as_raw_handle());
    // SAFETY: the handle belongs to the live `JoinHandle` borrowed for the call and carries
    // THREAD_ALL_ACCESS, which includes THREAD_SET_INFORMATION and THREAD_QUERY_INFORMATION.
    let previous = unsafe { SetThreadAffinityMask(handle, mask) };
    if previous == 0 {
        let error = io::Error::last_os_error();
        return Err(io::Error::new(error.kind(), format!("pinning to LP {processor}: {error}")));
    }
    Ok(previous)
}

/// Pins the calling thread to logical processor `processor` of group 0; returns its affinity
/// mask before the call.
pub(super) fn pin_current(processor: u32) -> io::Result<usize> {
    let mask =
        1_usize.checked_shl(processor).ok_or_else(|| io::Error::other("no such processor"))?;
    let thread = current_thread();
    // SAFETY: the pseudo handle of the calling thread is always valid and carries
    // THREAD_ALL_ACCESS.
    let previous = unsafe { SetThreadAffinityMask(thread, mask) };
    if previous == 0 { Err(io::Error::last_os_error()) } else { Ok(previous) }
}

/// The pseudo handle of the calling thread; it needs no closing.
fn current_thread() -> HANDLE {
    // SAFETY: no arguments; the call cannot fail.
    unsafe { GetCurrentThread() }
}

pub(super) fn set_below_normal_priority() -> io::Result<()> {
    set_priority_class(BELOW_NORMAL_PRIORITY_CLASS)
}

pub(super) fn set_normal_priority() -> io::Result<()> {
    set_priority_class(NORMAL)
}

fn set_priority_class(class: PROCESS_CREATION_FLAGS) -> io::Result<()> {
    let process = current_process();
    // SAFETY: the pseudo handle of the current process is always valid; no pointer is passed.
    unsafe { SetPriorityClass(process, class) }.map_err(io::Error::from)
}

/// This process's priority class; 0 when Windows cannot tell.
pub(super) fn priority_class() -> u32 {
    let process = current_process();
    // SAFETY: the pseudo handle of the current process is always valid; no pointer is passed.
    unsafe { GetPriorityClass(process) }
}

/// The name of a priority class.
pub(super) fn class_name(class: u32) -> &'static str {
    let names = [
        (IDLE_PRIORITY_CLASS, "idle"),
        (BELOW_NORMAL_PRIORITY_CLASS, "below normal"),
        (NORMAL, "normal"),
        (ABOVE_NORMAL_PRIORITY_CLASS, "above normal"),
        (HIGH_PRIORITY_CLASS, "high"),
        (REALTIME_PRIORITY_CLASS, "realtime"),
    ];
    let class = PROCESS_CREATION_FLAGS(class);
    names.into_iter().find(|(flag, _)| *flag == class).map_or("unknown", |(_, name)| name)
}

/// A hard affinity for this process and every thread in it.
pub(super) fn set_affinity(mask: usize) -> io::Result<()> {
    let process = current_process();
    // SAFETY: the pseudo handle of the current process is always valid; no pointer is passed.
    unsafe { SetProcessAffinityMask(process, mask) }.map_err(io::Error::from)
}

/// This process's hard affinity mask.
pub(super) fn affinity() -> io::Result<usize> {
    let (mut process_mask, mut system_mask) = (0_usize, 0_usize);
    let process = current_process();
    // SAFETY: both pointers are valid locals the call writes; the pseudo handle is always valid.
    unsafe { GetProcessAffinityMask(process, &raw mut process_mask, &raw mut system_mask) }?;
    Ok(process_mask)
}

/// The process default CPU sets: every CPU set whose home processor is in `mask` (group 0).
pub(super) fn set_default_cpu_set_mask(mask: usize) -> io::Result<()> {
    let masks = [GROUP_AFFINITY { Mask: mask, Group: 0, Reserved: [0; 3] }];
    let process = current_process();
    // SAFETY: the slice is a live local for the call; the pseudo handle is always valid.
    let set = unsafe { SetProcessDefaultCpuSetMasks(process, Some(&masks)) };
    if set.as_bool() { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// The ids of this process's default CPU sets; group 0 has at most 64 processors, so 64 slots
/// hold them all.
pub(super) fn default_cpu_set_ids() -> io::Result<Vec<u32>> {
    let mut ids = vec![0_u32; 64];
    let mut count = 0_u32;
    let process = current_process();
    // SAFETY: `ids` is a live buffer the call fills up to its length; `count` is a valid local
    // it writes; the pseudo handle is always valid.
    let read = unsafe { GetProcessDefaultCpuSets(process, Some(&mut ids), &raw mut count) };
    if !read.as_bool() {
        return Err(io::Error::last_os_error());
    }
    ids.truncate(usize::try_from(count).unwrap_or(0));
    Ok(ids)
}
