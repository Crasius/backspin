//! The recorder's word as the gates need it (`docs/architecture.md`, Cloud, The gates, Game):
//! the kit's link to the recorder's pipe (`crate::recorder`) and `bsp-cloud`'s
//! [`GameWatch`], which turns the reports into the game gate's one fact.
//!
//! The link's reader thread posts every report to the control thread's mailbox; the control
//! thread hands it to [`RecorderLink::report`]. A report older than the gate's five seconds is
//! no answer, so the control thread asks ([`RecorderLink::ask`]) only in the rounds in which the
//! answer decides something. No recorder means no move by the add-on itself; the link tries the
//! pipe again once per `crate::recorder::RECONNECT`.

use std::sync::Arc;

use bsp_cloud::gate::{GameWatch, Recorder};
use bsp_model::stats::RecorderState;
use bsp_model::time::Timestamp;

use super::mailbox::{Mail, Post};
use crate::export::InFront;
use crate::recorder::{self as link, Heard};

/// The pipe to the recorder and what it said (module doc).
pub(super) struct RecorderLink {
    link: link::RecorderLink,
    watch: GameWatch,
}

impl RecorderLink {
    /// The link to the recorder's pipe `pipe`; `in_front` hears which games run, on the reader's
    /// thread.
    pub(super) fn new<M: Send + 'static>(
        pipe: String,
        post: Post<M>,
        in_front: Arc<InFront>,
    ) -> Self {
        let on = Arc::new(move |heard| {
            post.send(match heard {
                Heard::State { state, running } => {
                    in_front.heard(&running);
                    Mail::Recorder(state)
                }
                Heard::Lost => {
                    in_front.heard(&[]);
                    Mail::RecorderLost
                }
            });
        });
        Self { link: link::RecorderLink::new(pipe, on), watch: GameWatch::new() }
    }

    pub(super) fn connected(&self) -> bool {
        self.link.connected()
    }

    /// Opens the pipe when it is not open (`crate::recorder::RecorderLink::connect`).
    pub(super) fn connect(&mut self, now: Timestamp) {
        self.link.connect(now);
    }

    /// Asks for the status when the last question is old enough.
    pub(super) fn ask(&mut self, now: Timestamp) {
        self.link.ask(now);
    }

    /// A status arrived at `now`.
    pub(super) fn report(&mut self, state: &RecorderState, now: Timestamp) {
        self.link.report(state);
        self.watch.report(state, now);
    }

    /// The pipe closed.
    pub(super) fn lost(&mut self) {
        self.link.lost();
        self.watch.lost();
    }

    /// What the game gate gets.
    pub(super) fn recorder(&self, now: Timestamp) -> Recorder {
        self.watch.recorder(now)
    }

    /// Whether the recorder is there and last said that no game runs. Not the gate's question
    /// (that one wants a fresh report, [`RecorderLink::recorder`]): the add-on reads the
    /// library and runs the user's actions on a clip only while this holds.
    pub(super) fn no_game(&self) -> bool {
        self.link.no_game()
    }
}
