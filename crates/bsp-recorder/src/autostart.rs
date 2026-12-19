//! Start with Windows (rule `desktop`, Processes and rights): the per-user `Run` value
//! `BackspinRecorder` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, pointing at
//! the running executable with [`AUTOSTART_ARG`]. Off by default; it follows
//! `GeneralSettings::start_with_windows`, which only the settings page sets, at start and after
//! every settings reload. The value is written only when it differs from what it should be, so
//! a moved or renamed executable gets its path repaired and an unchanged setting writes nothing.
//!
//! A process started with [`AUTOSTART_ARG`] behaves like any other start: the recorder shows no
//! window and takes no focus in either case (rule `ui`, UI-11); the flag only marks the log.

use std::io;
use std::path::Path;

use crate::platform;

/// The name of the `Run` value.
pub const RUN_VALUE: &str = "BackspinRecorder";
/// The argument the `Run` value passes.
pub const AUTOSTART_ARG: &str = "--autostart";

/// The `Run` value's command line for `exe`: the quoted path and [`AUTOSTART_ARG`].
pub fn command_line(exe: &Path) -> io::Result<String> {
    let path = exe.to_str().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "the executable path is not valid Unicode")
    })?;
    Ok(format!("\"{path}\" {AUTOSTART_ARG}"))
}

/// What the `Run` value needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutostartChange {
    Write(String),
    Remove,
    Keep,
}

/// The change from the `current` value to the `wanted` state for `command`.
pub fn change(wanted: bool, current: Option<&str>, command: &str) -> AutostartChange {
    match (wanted, current) {
        (true, Some(value)) if value == command => AutostartChange::Keep,
        (true, _) => AutostartChange::Write(command.to_owned()),
        (false, Some(_)) => AutostartChange::Remove,
        (false, None) => AutostartChange::Keep,
    }
}

/// Brings the `Run` value in line with `wanted` and says what it changed.
pub fn apply(wanted: bool) -> io::Result<AutostartChange> {
    let command = command_line(&std::env::current_exe()?)?;
    let current = platform::run_value(RUN_VALUE)?;
    let needed = change(wanted, current.as_deref(), &command);
    match &needed {
        AutostartChange::Write(value) => platform::set_run_value(RUN_VALUE, value)?,
        AutostartChange::Remove => platform::delete_run_value(RUN_VALUE)?,
        AutostartChange::Keep => {}
    }
    Ok(needed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_value_is_written_only_when_it_differs() {
        let exe = Path::new(r"C:\Program Files\Backspin\Backspin Recorder.exe");
        let command = command_line(exe).unwrap();
        assert_eq!(command, r#""C:\Program Files\Backspin\Backspin Recorder.exe" --autostart"#);
        let moved = r#""D:\old\Backspin Recorder.exe" --autostart"#;
        assert_eq!(change(true, Some(&command), &command), AutostartChange::Keep);
        assert_eq!(change(true, Some(moved), &command), AutostartChange::Write(command.clone()));
        assert_eq!(change(true, None, &command), AutostartChange::Write(command.clone()));
        assert_eq!(change(false, Some(moved), &command), AutostartChange::Remove);
        assert_eq!(change(false, None, &command), AutostartChange::Keep);
    }
}
