//! The recorder's word as the gates need it (`docs/architecture.md`, Cloud, The gates, Game):
//! the kit's link to the recorder's pipe (`bsp_addon_kit::recorder`) and `bsp-cloud`'s
//! [`GameWatch`], which turns the reports into the game gate's one fact.
//!
//! The link's reader thread posts every report to the control thread's mailbox; the control
//! thread hands it to [`RecorderLink::report`]. A report older than the gate's five seconds is
//! no answer, so the control thread asks ([`RecorderLink::ask`]) only in the rounds in which the
//! answer decides something. No recorder means no upload; the link tries the pipe again once
//! per [`RECONNECT`].

use std::sync::Arc;

use bsp_addon_kit::recorder::{self as link, Heard};
use bsp_cloud::gate::{GameWatch, Recorder};
use bsp_model::stats::RecorderState;
use bsp_model::time::{TimeSpan, Timestamp};

use crate::mailbox::{Mail, Post};

/// A missing recorder is looked for this often (the kit's own).
pub(crate) const RECONNECT: TimeSpan = link::RECONNECT;

/// The pipe to the recorder and what it said (module doc).
pub(crate) struct RecorderLink {
    link: link::RecorderLink,
    watch: GameWatch,
}

impl RecorderLink {
    pub(crate) fn new(pipe: String, post: Post) -> Self {
        let on = Arc::new(move |heard| {
            post.send(match heard {
                Heard::State { state, .. } => Mail::Recorder(state),
                Heard::Lost => Mail::RecorderLost,
            });
        });
        Self { link: link::RecorderLink::new(pipe, on), watch: GameWatch::new() }
    }

    pub(crate) fn connected(&self) -> bool {
        self.link.connected()
    }

    /// Opens the pipe when it is not open (`bsp_addon_kit::recorder::RecorderLink::connect`).
    pub(crate) fn connect(&mut self, now: Timestamp) {
        self.link.connect(now);
    }

    /// Asks for the status when the last question is old enough.
    pub(crate) fn ask(&mut self, now: Timestamp) {
        self.link.ask(now);
    }

    /// A status arrived at `now`.
    pub(crate) fn report(&mut self, state: &RecorderState, now: Timestamp) {
        self.link.report(state);
        self.watch.report(state, now);
    }

    /// The pipe closed.
    pub(crate) fn lost(&mut self) {
        self.link.lost();
        self.watch.lost();
    }

    /// What the game gate gets.
    pub(crate) fn recorder(&self, now: Timestamp) -> Recorder {
        self.watch.recorder(now)
    }

    /// Whether the recorder is there and last said that no game runs. Not the gate's question
    /// (that one wants a fresh report, [`RecorderLink::recorder`]): the add-on reads the
    /// library and runs the user's actions on a clip only while this holds.
    pub(crate) fn no_game(&self) -> bool {
        self.link.no_game()
    }
}
