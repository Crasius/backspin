//! The recorder's word as the gates need it (`docs/architecture.md`, Cloud, The gates, Game):
//! the link to the recorder's pipe (`crate::recorder`) and `bsp-cloud`'s
//! [`GameWatch`], which turns the reports into the game gate's one fact.
//!
//! The link's reader thread hands every report to the control thread's mailbox; the control
//! thread gives it to [`GameLink::report`]. A report older than the gate's five seconds is
//! no answer, so the control thread asks ([`GameLink::ask`]) only in the rounds in which the
//! answer decides something. No recorder means no upload by the storage itself; the
//! link tries the pipe again once per `crate::recorder::RECONNECT`.

use bsp_cloud::gate::{GameWatch, Recorder};
use bsp_model::stats::RecorderState;
use bsp_model::time::Timestamp;

use crate::recorder::{OnHeard, RecorderLink};

/// The pipe to the recorder and what it said (module doc).
pub struct GameLink {
    link: RecorderLink,
    watch: GameWatch,
}

impl GameLink {
    /// The link to the recorder's pipe `pipe`; `on` takes what it says, on the reader's thread.
    pub fn new(pipe: String, on: OnHeard) -> Self {
        Self { link: RecorderLink::new(pipe, on), watch: GameWatch::new() }
    }

    pub fn connected(&self) -> bool {
        self.link.connected()
    }

    /// Opens the pipe when it is not open (`RecorderLink::connect`).
    pub fn connect(&mut self, now: Timestamp) {
        self.link.connect(now);
    }

    /// Asks for the status when the last question is old enough.
    pub fn ask(&mut self, now: Timestamp) {
        self.link.ask(now);
    }

    /// A status arrived at `now`.
    pub fn report(&mut self, state: &RecorderState, now: Timestamp) {
        self.link.report(state);
        self.watch.report(state, now);
    }

    /// The pipe closed.
    pub fn lost(&mut self) {
        self.link.lost();
        self.watch.lost();
    }

    /// What the game gate gets.
    pub fn recorder(&self, now: Timestamp) -> Recorder {
        self.watch.recorder(now)
    }

    /// Whether the recorder is there and last said that no game runs. Not the gate's question
    /// (that one wants a fresh report, [`GameLink::recorder`]): the storage reads the
    /// library and runs the user's actions on a clip only while this holds.
    pub fn no_game(&self) -> bool {
        self.link.no_game()
    }
}
