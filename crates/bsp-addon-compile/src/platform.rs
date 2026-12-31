//! Bounds for the own process, by a job object that Windows keeps to.

#![expect(unsafe_code, reason = "job objects of the own process")]

use std::time::Duration;

use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOB_OBJECT_LIMIT_PROCESS_TIME, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::Threading::GetCurrentProcess;

/// Lets this process work for `work` of processor time and hold `memory` bytes, and no more: then
/// Windows ends it, or gives it no more memory.
pub fn bound(work: Duration, memory: usize) -> windows::core::Result<()> {
    let mut bounds = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    bounds.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_PROCESS_TIME | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    // In steps of 100 ns.
    bounds.BasicLimitInformation.PerProcessUserTimeLimit =
        i64::try_from(work.as_nanos() / 100).unwrap_or(i64::MAX);
    bounds.ProcessMemoryLimit = memory;
    let length = u32::try_from(size_of_val(&bounds)).unwrap_or_default();
    // SAFETY: no attributes and no name. The handle is never closed: the job lasts as long as the
    // process.
    let job = unsafe { CreateJobObjectW(None, None) }?;
    // SAFETY: the pointer and the length are those of a valid local of the type this class takes.
    unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const bounds).cast(),
            length,
        )
    }?;
    // SAFETY: a pseudo handle that needs no closing.
    let own = unsafe { GetCurrentProcess() };
    // SAFETY: both handles are valid.
    unsafe { AssignProcessToJobObject(job, own) }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    /// Says to the copy of this program which bound it runs into.
    const RUNS_INTO: &str = "BSP_COMPILER_RUNS_INTO";

    #[test]
    fn windows_ends_a_compiler_that_works_too_long_and_gives_it_no_more_memory() {
        match std::env::var(RUNS_INTO).as_deref() {
            Ok("work") => {
                bound(Duration::from_millis(100), 1 << 30).unwrap();
                loop {
                    std::hint::black_box(());
                }
            }
            Ok("memory") => {
                bound(Duration::from_secs(60), 256 << 20).unwrap();
                assert!(Vec::<u8>::new().try_reserve_exact(512 << 20).is_err());
                assert!(Vec::<u8>::new().try_reserve_exact(1 << 20).is_ok());
            }
            _ => {
                let own = "platform::tests::windows_ends_a_compiler_that_works_too_long_and_gives_it_no_more_memory";
                let ends = |bound: &str| {
                    let mut copy = Command::new(std::env::current_exe().unwrap());
                    copy.args(["--exact", own]).env(RUNS_INTO, bound);
                    copy.stdout(Stdio::null()).stderr(Stdio::null());
                    copy.spawn().unwrap().wait().unwrap().success()
                };
                assert!(!ends("work"));
                assert!(ends("memory"));
            }
        }
    }
}
