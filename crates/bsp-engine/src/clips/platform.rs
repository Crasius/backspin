//! Win32 for the threads that write the user's files: background processing mode.
#![expect(unsafe_code, reason = "Win32 calls behind safe functions (RS-DONT-03)")]

use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
};

/// Puts the calling thread into background processing mode for the rest of its life.
pub(crate) fn begin_background_mode() -> windows::core::Result<()> {
    // SAFETY: no preconditions; the result is the calling thread's pseudo handle.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: the pseudo handle names the calling thread, the only thread background mode takes.
    unsafe { SetThreadPriority(thread, THREAD_MODE_BACKGROUND_BEGIN) }
}

/// What the measurements read about a thread and the process (`save_measure_tests`,
/// `ring::spill_measure_tests`, `e2e_tests`).
#[cfg(test)]
pub(crate) mod probes {
    use bsp_model::time::TimeSpan;
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, GetProcessIoCounters, GetThreadInformation,
        GetThreadPriority, GetThreadTimes, IO_COUNTERS, MEMORY_PRIORITY_INFORMATION,
        SetThreadPriority, THREAD_MODE_BACKGROUND_END, ThreadMemoryPriority,
    };

    /// The kernel and user time the calling thread ran.
    pub(crate) fn thread_cpu() -> TimeSpan {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: no preconditions; the result is the calling thread's pseudo handle.
        let thread = unsafe { GetCurrentThread() };
        // SAFETY: four valid FILETIME out-pointers for the calling thread's pseudo handle.
        unsafe { GetThreadTimes(thread, created, exited, kernel, user) }.unwrap();
        let hns = |t: &FILETIME| (i64::from(t.dwHighDateTime) << 32) | i64::from(t.dwLowDateTime);
        TimeSpan::from_hns(hns(kernel) + hns(user))
    }

    /// The calling thread's `GetThreadPriority` value and its memory priority (1 to 5).
    pub(crate) fn thread_priorities() -> (i32, u32) {
        // SAFETY: no preconditions; the result is the calling thread's pseudo handle.
        let thread = unsafe { GetCurrentThread() };
        // SAFETY: the pseudo handle has THREAD_QUERY_INFORMATION.
        let cpu = unsafe { GetThreadPriority(thread) };
        let mut memory = MEMORY_PRIORITY_INFORMATION::default();
        let size = u32::try_from(size_of::<MEMORY_PRIORITY_INFORMATION>()).unwrap();
        let out = (&raw mut memory).cast();
        // SAFETY: `out` points at a MEMORY_PRIORITY_INFORMATION of `size` bytes.
        unsafe { GetThreadInformation(thread, ThreadMemoryPriority, out, size) }.unwrap();
        (cpu, memory.MemoryPriority.0)
    }

    /// Leaves background processing mode (the measurement's own threads only).
    pub(crate) fn end_background_mode() {
        // SAFETY: no preconditions; the result is the calling thread's pseudo handle.
        let thread = unsafe { GetCurrentThread() };
        // SAFETY: the pseudo handle names the calling thread.
        unsafe { SetThreadPriority(thread, THREAD_MODE_BACKGROUND_END) }.unwrap();
    }

    /// Raises the calling thread to `THREAD_PRIORITY_HIGHEST`.
    pub(crate) fn raise_two() {
        // SAFETY: no preconditions; the result is the calling thread's pseudo handle.
        let thread = unsafe { GetCurrentThread() };
        let highest = windows::Win32::System::Threading::THREAD_PRIORITY_HIGHEST;
        // SAFETY: the pseudo handle names the calling thread.
        unsafe { SetThreadPriority(thread, highest) }.unwrap();
    }

    /// Moves the process to the recorder's priority class, below normal.
    pub(crate) fn below_normal_class() {
        use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, SetPriorityClass};
        // SAFETY: no preconditions; the result is the current process's pseudo handle.
        let process = unsafe { GetCurrentProcess() };
        // SAFETY: the pseudo handle has PROCESS_SET_INFORMATION.
        unsafe { SetPriorityClass(process, BELOW_NORMAL_PRIORITY_CLASS) }.unwrap();
    }

    /// The calling thread's id.
    pub(crate) fn thread_id() -> u32 {
        // SAFETY: no preconditions.
        unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
    }

    /// The process's private bytes (its commit charge) and working set, in bytes.
    pub(crate) fn process_memory() -> (u64, u64) {
        use windows::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        };
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).unwrap();
        let out = (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>();
        // SAFETY: no preconditions; the result is the current process's pseudo handle.
        let process = unsafe { GetCurrentProcess() };
        // SAFETY: `out` points at a PROCESS_MEMORY_COUNTERS_EX of `size` bytes, which the call
        // fills as the extended structure its size names.
        unsafe { GetProcessMemoryInfo(process, out, size) }.unwrap();
        let bytes = |n: usize| u64::try_from(n).unwrap();
        (bytes(counters.PrivateUsage), bytes(counters.WorkingSetSize))
    }

    /// The process's I/O operations and bytes so far.
    pub(crate) fn process_io() -> IO_COUNTERS {
        let mut counters = IO_COUNTERS::default();
        // SAFETY: no preconditions; the result is the current process's pseudo handle.
        let process = unsafe { GetCurrentProcess() };
        // SAFETY: a valid IO_COUNTERS out-pointer for the current process's pseudo handle.
        unsafe { GetProcessIoCounters(process, &raw mut counters) }.unwrap();
        counters
    }
}
