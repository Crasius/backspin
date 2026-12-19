//! Child processes the way rule `desktop` (Processes and rights) wants them: started without a
//! console window, put into a job object that kills them when this process exits for any reason
//! (the handle closes with the process), and killed by a watchdog when they run past a deadline.
#![expect(unsafe_code, reason = "job objects are Win32 calls with raw handles")]

use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::PCWSTR;

/// A job object that kills its processes when its last handle closes.
struct Job(HANDLE);

// SAFETY: a job handle is a kernel object handle; the calls on it (terminate, close) are thread
// safe, and the handle is closed exactly once, in `Drop`.
unsafe impl Send for Job {}
// SAFETY: as above; `terminate` takes `&self` and the kernel serialises calls on the object.
unsafe impl Sync for Job {}

impl Job {
    fn new() -> io::Result<Self> {
        // SAFETY: no security attributes and no name; the returned handle is owned by `Job`.
        let handle = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(io::Error::other)?;
        let job = Self(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(io::Error::other)?;
        // SAFETY: `limits` is a live JOBOBJECT_EXTENDED_LIMIT_INFORMATION of `size` bytes, the
        // structure this information class reads; the handle is valid.
        unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            )
        }
        .map_err(io::Error::other)?;
        Ok(job)
    }

    fn assign(&self, child: &Child) -> io::Result<()> {
        let process = HANDLE(child.as_raw_handle());
        // SAFETY: both handles are valid for the call; `child` owns its process handle and
        // outlives the call.
        unsafe { AssignProcessToJobObject(self.0, process) }.map_err(io::Error::other)
    }

    fn terminate(&self) {
        // SAFETY: the handle is valid until `Drop`; terminating an empty or finished job is a
        // no-op. A failure leaves the child to the kill-on-close limit, so it is not reported.
        let _ended_anyway = unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateJobObjectW and is closed only here. Closing the last
        // handle kills what is still in the job (KILL_ON_JOB_CLOSE).
        let _closed = unsafe { CloseHandle(self.0) };
    }
}

/// A child process in its own job with a deadline.
pub struct Guarded {
    child: Child,
    job: Arc<Job>,
    stop: Option<Sender<()>>,
    watchdog: Option<JoinHandle<()>>,
}

impl Guarded {
    /// Spawns `command` without a console window, in a kill-on-close job, and kills it when it
    /// runs longer than `deadline`.
    pub fn spawn(command: &mut Command, deadline: Duration) -> io::Result<Self> {
        let job = Arc::new(Job::new()?);
        let mut child = command.creation_flags(CREATE_NO_WINDOW.0).spawn()?;
        if let Err(e) = job.assign(&child) {
            child.kill()?;
            return Err(e);
        }
        let (stop, wait) = mpsc::channel::<()>();
        let watched = Arc::clone(&job);
        let watchdog = std::thread::spawn(move || {
            if let Err(RecvTimeoutError::Timeout) = wait.recv_timeout(deadline) {
                watched.terminate();
            }
        });
        Ok(Self { child, job, stop: Some(stop), watchdog: Some(watchdog) })
    }

    pub const fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Waits for the child and returns whether it exited with success.
    pub fn finish(mut self) -> io::Result<bool> {
        let status = self.child.wait()?;
        Ok(status.success())
    }
}

impl Drop for Guarded {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            // The watchdog has ended already when the send fails; nothing to stop then.
            let _stopped = stop.send(());
        }
        if let Some(watchdog) = self.watchdog.take() {
            // A watchdog thread cannot panic (it only receives and terminates), so the join
            // result carries nothing.
            let _joined = watchdog.join();
        }
        self.job.terminate();
    }
}
