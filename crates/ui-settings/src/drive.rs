//! The replay buffer's drive: whether the buffer may keep its blocks on the SSD, for the Replay buffer
//! card's "Keep it in" row, which shows only then, and its kind and size for the setup.
//!
//! The shell passes the check ([`DriveCheck`], a fixed answer in tests). The app's is the
//! recorder's own (`bsp_store::AppPaths::replay_buffer_disk`: the drive of
//! the local folder seeks without a penalty and sits on no USB, SD or MMC bus), so the row shows
//! exactly when the recorder would use the SSD. It opens the drive, which can wait on a sleeping
//! one, so it runs once on a background worker from the page's first poll, long before Settings
//! shows (the shell polls the page every frame); the local folder does not change while the app
//! runs. Until it answers, and when the drive is no SSD or does not say, the row is hidden, and
//! the search does not find it; a stored SSD choice then runs in RAM, which the recorder logs.

use std::io;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use bsp_store::{AppPaths, Disk, DiskKind};
use ui_base::runtime::Spawner;

/// Asks what the replay buffer's drive is (module doc).
pub type DriveCheck = fn(&AppPaths) -> io::Result<Disk>;

/// The check and its answer (module doc).
pub(crate) struct SsdCheck {
    check: DriveCheck,
    spawner: Spawner,
    state: State,
}

enum State {
    NotAsked,
    Asking(Receiver<Option<Disk>>),
    /// `None` when the drive did not say.
    Answered(Option<Disk>),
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
                    let _gone = send.send(check(&paths).ok());
                });
                self.state = State::Asking(answer);
            }
            State::Asking(answer) => match answer.try_recv() {
                Ok(disk) => self.state = State::Answered(disk),
                // A worker that ended without an answer (the app exits): no SSD.
                Err(TryRecvError::Disconnected) => self.state = State::Answered(None),
                Err(TryRecvError::Empty) => {}
            },
            State::Answered(_) => {}
        }
    }

    /// The drive is an SSD: the row shows.
    pub(crate) const fn is_ssd(&self) -> bool {
        matches!(self.disk(), Some(Disk { kind: Some(DiskKind::Ssd), .. }))
    }

    /// The drive's kind and size, once it answered.
    pub(crate) const fn disk(&self) -> Option<Disk> {
        if let State::Answered(disk) = self.state { disk } else { None }
    }

    /// The check is over.
    pub(crate) const fn is_known(&self) -> bool {
        matches!(self.state, State::Answered(_))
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
    pub(crate) fn answered(&mut self, disk: Option<Disk>) {
        self.state = State::Answered(disk);
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::units::ByteSize;
    use ui_base::runtime::Background;

    use super::*;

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
        background.wait_idle();
        assert!(!ssd.is_ssd() && ssd.is_checking(), "the answer waits for the next poll");
        ssd.poll(&paths());
        ssd
    }

    #[test]
    fn the_check_runs_once_on_a_worker_and_the_next_poll_takes_its_answer() {
        let mut ssd =
            asked(|_| Ok(Disk { kind: Some(DiskKind::Ssd), size: ByteSize::from_gib(931) }));
        assert!(ssd.is_ssd() && !ssd.is_checking(), "an SSD: the row shows");
        ssd.poll(&paths());
        assert!(ssd.is_ssd() && !ssd.is_checking(), "the answer stays; nothing is asked again");
    }

    #[test]
    fn a_drive_that_is_no_ssd_hides_the_row() {
        let ssd = asked(|_| Err(io::ErrorKind::Unsupported.into()));
        assert!(!ssd.is_ssd() && !ssd.is_checking(), "no row");
    }

    #[test]
    fn a_check_whose_worker_is_gone_counts_as_no_ssd() {
        let background = Background::new(egui::Context::default());
        let mut ssd = SsdCheck::new(|_| panic!("the check fails"), background.spawner());
        ssd.poll(&paths());
        background.wait_idle();
        ssd.poll(&paths());
        assert!(!ssd.is_ssd() && !ssd.is_checking(), "no answer came: no row");
    }
}
