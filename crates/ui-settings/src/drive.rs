//! Whether the replay buffer may keep its blocks on the SSD, for the Replay buffer card's "Keep it
//! in" row, which shows only then.
//!
//! The check is the recorder's own (`bsp_store::AppPaths::check_replay_buffer_drive`: the drive of
//! the local folder seeks without a penalty and sits on no USB, SD or MMC bus), so the row shows
//! exactly when the recorder would use the SSD. It opens the drive, which can wait on a sleeping
//! one, so it runs once on a background worker from the page's first poll, long before Settings
//! shows (the shell polls the page every frame); the local folder does not change while the app
//! runs. Until it answers, and when the drive is no SSD or does not say, the row is hidden, and
//! the search does not find it; a stored SSD choice then runs in RAM, which the recorder logs.

use std::io;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use bsp_store::AppPaths;
use ui_base::runtime::Spawner;

/// Asks whether the replay buffer's drive is an SSD (module doc); `Ok` when it is.
pub(crate) type DriveCheck = fn(&AppPaths) -> io::Result<()>;

/// The check and its answer (module doc).
pub(crate) struct SsdCheck {
    check: DriveCheck,
    spawner: Spawner,
    state: State,
}

enum State {
    NotAsked,
    Asking(Receiver<bool>),
    Answered(bool),
}

impl SsdCheck {
    pub(crate) fn new(check: DriveCheck, spawner: Spawner) -> Self {
        Self { check, spawner, state: State::NotAsked }
    }

    /// Starts the check on the first call and takes its answer once it is in; the worker wakes
    /// the UI when it ends (`Spawner::spawn`).
    pub(crate) fn poll(&mut self, paths: &AppPaths) {
        match &self.state {
            State::NotAsked => {
                let (send, answer) = mpsc::channel();
                let (check, paths) = (self.check, paths.clone());
                self.spawner.spawn(move || {
                    // The page went away when nobody receives; nothing waits for the answer then.
                    let _gone = send.send(check(&paths).is_ok());
                });
                self.state = State::Asking(answer);
            }
            State::Asking(answer) => match answer.try_recv() {
                Ok(is_ssd) => self.state = State::Answered(is_ssd),
                // A worker that ended without an answer (the app exits): no SSD.
                Err(TryRecvError::Disconnected) => self.state = State::Answered(false),
                Err(TryRecvError::Empty) => {}
            },
            State::Answered(_) => {}
        }
    }

    /// The drive is an SSD: the row shows.
    pub(crate) const fn is_ssd(&self) -> bool {
        matches!(self.state, State::Answered(true))
    }

    /// The check runs (the shots wait for it).
    pub(crate) const fn is_checking(&self) -> bool {
        matches!(self.state, State::Asking(_))
    }

    /// The answer, set before the first poll, so no worker runs: the page tests' drive. A check on
    /// a worker answers in whichever frame the worker got its turn, and wakes the UI a moment
    /// after its job counts as ended (`ui_base::runtime::Background::wait_idle`), so a test that
    /// counts frames or asserts an idle one cannot have it running.
    #[cfg(test)]
    pub(crate) fn answered(&mut self, is_ssd: bool) {
        self.state = State::Answered(is_ssd);
    }

    /// Asks `check` instead, set before the first poll: a test's drive, on a worker as in the app.
    #[cfg(test)]
    pub(crate) const fn check_with(&mut self, check: DriveCheck) {
        self.check = check;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use ui_base::runtime::Background;

    use super::*;

    /// The hang guard: far above what the check's job takes.
    const LIMIT: Duration = Duration::from_secs(10);

    fn paths() -> AppPaths {
        // Never read or written: the tests' checks ignore the folders.
        let root = std::env::temp_dir().join("bsp-ui-settings-drive");
        AppPaths::new(root.join("config"), root.join("local"), root.join("clips"))
    }

    /// The check's state after its first poll, its worker's end and the poll that follows.
    fn asked(check: DriveCheck) -> SsdCheck {
        let background = Background::new(egui::Context::default());
        let mut ssd = SsdCheck::new(check, background.spawner());
        assert!(!ssd.is_ssd() && !ssd.is_checking(), "nothing runs before the first poll");
        ssd.poll(&paths());
        assert!(!ssd.is_ssd() && ssd.is_checking(), "the first poll starts the check");
        assert!(background.wait_idle(LIMIT), "the check ends");
        assert!(!ssd.is_ssd() && ssd.is_checking(), "the answer waits for the next poll");
        ssd.poll(&paths());
        ssd
    }

    #[test]
    fn the_check_runs_once_on_a_worker_and_the_next_poll_takes_its_answer() {
        let mut ssd = asked(|_| Ok(()));
        assert!(ssd.is_ssd() && !ssd.is_checking(), "an SSD: the row shows");
        ssd.poll(&paths());
        assert!(ssd.is_ssd() && !ssd.is_checking(), "the answer stays; nothing is asked again");
    }

    #[test]
    fn a_drive_that_is_no_ssd_or_does_not_answer_hides_the_row() {
        for kind in [io::ErrorKind::Unsupported, io::ErrorKind::NotFound] {
            let ssd = asked(if kind == io::ErrorKind::Unsupported {
                |_| Err(io::ErrorKind::Unsupported.into())
            } else {
                |_| Err(io::ErrorKind::NotFound.into())
            });
            assert!(!ssd.is_ssd() && !ssd.is_checking(), "{kind:?}: no row");
        }
    }

    #[test]
    fn a_check_whose_worker_is_gone_counts_as_no_ssd() {
        let background = Background::new(egui::Context::default());
        let mut ssd = SsdCheck::new(|_| panic!("the check fails"), background.spawner());
        ssd.poll(&paths());
        assert!(background.wait_idle(LIMIT), "the panicked job still counts out");
        ssd.poll(&paths());
        assert!(!ssd.is_ssd() && !ssd.is_checking(), "no answer came: no row");
    }
}
