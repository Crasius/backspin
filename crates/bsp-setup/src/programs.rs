//! Stopping the programs of an install before its files change, and starting the recorder again
//! afterwards, the way `scripts/ship.ps1 -Stop` does it (rule `rust`, Ship): the app and
//! the recorder close gracefully, as from the window's close box and the tray's Quit, the app
//! within 65 s (it holds a close up to 60 s while the editor saves), the recorder within
//! 15 s (it finishes a running long recording); only then are they ended. The add-on host and the
//! add-ons' programs from before Backspin 2 have no window and are ended at once, which their
//! journals make safe.
//!
//! The processes are found by the files they hold, through the Restart Manager, and ended
//! through it: no handle to another process is ever opened (rule `anticheat`, RL016).

use std::io;
use std::path::{Path, PathBuf};

use bsp_i18n::t;

use crate::host::Host;

/// One polling interval while a program closes, in ms (our own number).
pub const POLL_MS: u64 = 200;
/// How long the app may take to close, in polling intervals: 65 s.
const APP_ROUNDS: u32 = 325;
/// How long the recorder may take to close: 15 s.
const RECORDER_ROUNDS: u32 = 75;

/// What was running before the stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stopped {
    pub recorder_ran: bool,
}

/// Stops the programs of the install in `dir`, and `old`, the add-ons' from before Backspin 2.
pub fn stop(host: &dyn Host, dir: &Path, old: &[PathBuf]) -> io::Result<Stopped> {
    let app = dir.join(bsp_model::exe::APP);
    let recorder = dir.join(bsp_model::exe::RECORDER);
    close(host, &app, APP_ROUNDS)?;
    let recorder_ran = close(host, &recorder, RECORDER_ROUNDS)?;
    // The recorder and the app start the host, so it goes after them.
    let own = [bsp_model::exe::HOST, bsp_model::exe::ADDON_COMPILER].map(|name| dir.join(name));
    let others = || own.iter().chain(old).map(PathBuf::as_path);
    let running: Vec<&Path> = others()
        .filter(|program| host.holders(program).is_ok_and(|pids| !pids.is_empty()))
        .collect();
    if !running.is_empty() {
        host.end(&running)?;
    }
    for program in [app.as_path(), recorder.as_path()].into_iter().chain(others()) {
        if !host.holders(program)?.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::ResourceBusy,
                t!("failed.still_running", program = program.display().to_string()),
            ));
        }
    }
    Ok(Stopped { recorder_ran })
}

/// Closes the program `program` gracefully within `rounds`, then ends it; whether it ran.
fn close(host: &dyn Host, program: &Path, rounds: u32) -> io::Result<bool> {
    let pids = host.holders(program)?;
    if pids.is_empty() {
        return Ok(false);
    }
    for pid in &pids {
        host.ask_to_close(*pid)?;
    }
    for _ in 0..rounds {
        if host.holders(program)?.is_empty() {
            return Ok(true);
        }
        host.pause();
    }
    host.end(&[program])?;
    Ok(true)
}

/// Starts the recorder of `dir` again when it ran before the stop and is still installed.
pub fn restart(host: &dyn Host, dir: &Path, stopped: Stopped) -> io::Result<()> {
    let recorder = dir.join(bsp_model::exe::RECORDER);
    if stopped.recorder_ran && recorder.is_file() { host.start(&recorder, &[]) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use super::*;
    use crate::registry::{Memory, Registry};

    fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex.lock().unwrap()
    }

    /// A fake program: its pid, the polls it takes to close once asked, and whether it was.
    type Holder = (u32, Option<u32>, bool);

    /// Programs that close after a number of polls, or never.
    #[derive(Default)]
    struct Fake {
        registry: Memory,
        /// Holder pid, the polls it takes to close after a close request (`None`: never), and
        /// whether it was asked.
        running: Mutex<BTreeMap<PathBuf, Holder>>,
        log: Mutex<Vec<String>>,
    }

    impl Host for Fake {
        fn registry(&self) -> &dyn Registry {
            &self.registry
        }
        fn holders(&self, file: &Path) -> io::Result<Vec<u32>> {
            Ok(lock(&self.running).get(file).map(|(pid, _, _)| vec![*pid]).unwrap_or_default())
        }
        fn ask_to_close(&self, pid: u32) -> io::Result<()> {
            lock(&self.log).push(format!("close {pid}"));
            for (holder, _, asked) in lock(&self.running).values_mut() {
                *asked |= *holder == pid;
            }
            Ok(())
        }
        fn end(&self, files: &[&Path]) -> io::Result<()> {
            let mut running = lock(&self.running);
            for file in files {
                running.remove(*file);
                lock(&self.log).push(format!("end {}", file.display()));
            }
            Ok(())
        }
        fn pause(&self) {
            let mut running = lock(&self.running);
            running.retain(|_, (_, polls, asked)| match polls {
                Some(0) if *asked => false,
                Some(left) if *asked => {
                    *left -= 1;
                    true
                }
                _ => true,
            });
        }
        fn start(&self, program: &Path, _args: &[std::ffi::OsString]) -> io::Result<()> {
            lock(&self.log).push(format!("start {}", program.display()));
            Ok(())
        }
        fn write_shortcut(&self, _link: &Path, _target: &Path) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_recorder_closes_gracefully_a_stuck_app_is_ended_and_add_ons_are_ended_at_once() {
        let dir = Path::new(r"C:\bsp");
        let host = dir.join(bsp_model::exe::HOST);
        let addon = dir.join(r"addons\x\Backspin X.exe");
        let fake = Fake::default();
        {
            let mut running = fake.running.lock().unwrap();
            running.insert(dir.join(bsp_model::exe::APP), (1, None, false));
            running.insert(dir.join(bsp_model::exe::RECORDER), (2, Some(3), false));
            running.insert(addon.clone(), (3, None, false));
            running.insert(host.clone(), (4, None, false));
        }
        let stopped = stop(&fake, dir, std::slice::from_ref(&addon)).unwrap();
        assert!(stopped.recorder_ran);
        let log = fake.log.lock().unwrap().clone();
        assert_eq!(
            log,
            vec![
                "close 1".to_owned(),
                format!("end {}", dir.join(bsp_model::exe::APP).display()),
                "close 2".to_owned(),
                format!("end {}", host.display()),
                format!("end {}", addon.display()),
            ]
        );
        assert!(fake.running.lock().unwrap().is_empty());
    }

    #[test]
    fn nothing_running_is_no_stop() {
        let fake = Fake::default();
        let stopped = stop(&fake, Path::new(r"C:\bsp"), &[]).unwrap();
        assert_eq!(stopped, Stopped::default());
        assert!(fake.log.lock().unwrap().is_empty());
    }
}
