//! An export worker as a process (`crate::export`): no window, its words and notices on its own
//! standard streams, nothing of its errors shown.

use std::io;
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

use bsp_ipc::EXPORT_ARG;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::export::Worker;

/// Starts `exe` as the export worker of `job`.
pub fn start(exe: &Path, job: &Path) -> io::Result<Worker> {
    let folder = exe.parent().ok_or(io::ErrorKind::NotFound)?;
    let mut worker = Command::new(exe)
        .arg(EXPORT_ARG)
        .arg(job)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    let (input, output) = (worker.stdin.take(), worker.stdout.take());
    let (input, output) = input.zip(output).ok_or(io::ErrorKind::BrokenPipe)?;
    Ok(Worker {
        input: Box::new(input),
        output: Box::new(output),
        ended: Box::new(move || worker.wait().map(|_status| ())),
    })
}
