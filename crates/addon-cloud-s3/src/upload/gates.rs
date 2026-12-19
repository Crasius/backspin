//! Gathering the gates' facts, cheapest first (`docs/architecture.md`, Cloud, The gates).
//!
//! Whether an upload may run is `bsp_cloud::gate::check`'s to say, and it is the only rule
//! here. What this module adds is the order in which the facts are looked up, because each
//! costs more than the one before, and a closed gate saves every later one:
//!
//! | Stage | Facts | Costs |
//! |---|---|---|
//! | [`Stage::Module`] | the settings, whether the keys are stored | nothing |
//! | [`Stage::Local`] | the pause, the hours, Windows' word on the connection | one `WinRT` call, at most once per [`CONNECTION_FOR`] |
//! | [`Stage::Game`] | the recorder's reports | a question on its pipe, which wakes the recorder |
//! | [`Stage::Line`] | the interface's counters | the target's name at the resolver, once; then a table read |
//!
//! [`staged`] hands `check` the facts of the stages reached and open ones for the stages
//! after. So the reason the user reads is the first closed gate in this order: a pause, the
//! hours and the connection come before the game, other than in `check`'s own order. A paused
//! uploader then asks the recorder nothing, and outside its hours it wakes twice a minute.
//!
//! **No recorder means no step past this PC by the add-on itself.** For an automatic upload the
//! target's name is resolved in the last stage only, after the recorder has reported no game
//! for a minute. Until then the uploader has opened no socket and asked no resolver, unless the
//! user started an upload by hand (below).
//!
//! **A measurement of the line stops before the last stage** ([`Asked::measuring`]): it
//! finds the quiet line's threshold, so it cannot wait for a line that is quiet by the
//! threshold of before. It still waits for every other gate, the game's first.
//!
//! **An upload the user started by hand stops after [`Stage::Local`]** ([`Asked::by_hand`];
//! `bsp_cloud::gate`, The user's hand): the game gate, the hours and the quiet line keep the
//! automatic uploads away from a match, out of the user's evening and off a busy line, and "Upload
//! now" says the user wants this clip now. So the recorder is not asked for it and the line not
//! watched; the module, the connection, the pause and the speed limit hold for it as for every
//! upload.
//!
//! [`look_again`] says when a closed gate is worth another look. A running game needs none:
//! its end arrives as the recorder's report.

use std::sync::Arc;

use bsp_cloud::gate::{self, Connection, Facts, Line, NO_GAME_FOR, Recorder, WaitReason};
use bsp_cloud::settings::{CloudSettings, HandSet, NetworkLimits};
use bsp_model::time::{Clock, TimeSpan, Timestamp, utc_offset_minutes};
use bsp_model::units::Bitrate;

use crate::mailbox::Post;
use crate::recorder::{RECONNECT, RecorderLink};
use crate::upload::line::LineWatch;
use crate::upload::target::Live;

/// The pace of the rounds while a gate's facts change by the second (our own; the gate
/// table's "once a second").
pub(crate) const TICK: TimeSpan = TimeSpan::from_secs(1);
/// Windows is asked for the connection at most this often (our own; a call takes about 5 ms).
pub(crate) const CONNECTION_FOR: TimeSpan = TimeSpan::from_secs(5);
/// Outside the upload hours the uploader looks at the clock this often (our own).
pub(crate) const HOURS_LOOK: TimeSpan = TimeSpan::from_secs(30);

/// How far the facts are gathered (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stage {
    Module,
    Local,
    Game,
    Line,
}

/// Limits that close nothing, for the stages before the user's are looked at.
static ALWAYS: NetworkLimits = NetworkLimits {
    rate_limit: None,
    quiet_line: Bitrate::from_mbps(1),
    line: None,
    metered: false,
    hours: Vec::new(),
    measured: None,
    by_hand: HandSet { rate_limit: false },
};
const ONLINE: Connection = Connection { internet: true, metered: false };

/// `facts` as far as `stage` has gathered them: the gates of later stages count as open.
pub(crate) fn staged<'a>(facts: &Facts<'a>, stage: Stage) -> Facts<'a> {
    let mut staged = *facts;
    if stage < Stage::Line {
        staged.line = Line::Quiet;
    }
    if stage < Stage::Game {
        staged.recorder = Recorder::NoGame { since: facts.now - NO_GAME_FOR };
    }
    if stage < Stage::Local {
        staged.limits = &ALWAYS;
        staged.connection = ONLINE;
        staged.paused = false;
    }
    staged
}

/// When a gate closed for `reason` is looked at again; `None` waits for mail (module doc).
pub(crate) const fn look_again(reason: WaitReason, recorder_connected: bool) -> Option<TimeSpan> {
    match reason {
        // The user changes these in the app, which then tells the uploader.
        WaitReason::ModuleOff
        | WaitReason::NoTarget
        | WaitReason::KeysMissing
        | WaitReason::NotTested
        | WaitReason::Paused
        | WaitReason::Game => None,
        WaitReason::NoRecorder if !recorder_connected => Some(RECONNECT),
        WaitReason::Offline | WaitReason::Metered => Some(CONNECTION_FOR),
        WaitReason::OutsideHours => Some(HOURS_LOOK),
        WaitReason::NoRecorder
        | WaitReason::AfterGame
        | WaitReason::LineMeasuring
        | WaitReason::LineBusy
        | WaitReason::LineUnreadable => Some(TICK),
    }
}

/// What a round asks the gates with.
#[expect(clippy::struct_excessive_bools, reason = "four independent facts of one round")]
pub(crate) struct Asked<'a> {
    /// The add-on's switch in the base's settings (`bsp_model::addon`).
    pub(crate) enabled: bool,
    pub(crate) cloud: &'a CloudSettings,
    pub(crate) live: Option<&'a Live>,
    pub(crate) paused: bool,
    /// A clip is going up.
    pub(crate) uploading: bool,
    /// All bytes the uploader handed to the target so far.
    pub(crate) own_sent: u64,
    /// The job that runs or would start measures the line (module doc).
    pub(crate) measuring: bool,
    /// The clip that goes up or would start is one the user asked for (module doc).
    pub(crate) by_hand: bool,
}

/// The facts' sources and the stages over them (module doc).
pub(crate) struct Gates {
    clock: Arc<dyn Clock>,
    post: Post,
    pub(crate) recorder: RecorderLink,
    pub(crate) line: LineWatch,
    connection: Option<(Connection, Timestamp)>,
}

impl Gates {
    pub(crate) fn new(clock: Arc<dyn Clock>, post: Post, recorder: RecorderLink) -> Self {
        let line = LineWatch::new(ALWAYS.quiet_line);
        Self { clock, post, recorder, line, connection: None }
    }

    /// The module gate alone: it costs nothing and decides whether the uploader runs at all.
    pub(crate) fn module(&self, asked: &Asked<'_>) -> Result<(), WaitReason> {
        gate::check(&staged(&self.facts(asked), Stage::Module))
    }

    /// Every gate, stage by stage; the first closed one (module doc).
    pub(crate) fn check(&mut self, asked: &Asked<'_>) -> Result<(), WaitReason> {
        let now = self.clock.now();
        let mut facts = self.facts(asked);
        gate::check(&staged(&facts, Stage::Module))?;
        facts.connection = self.connection(now);
        gate::check(&staged(&facts, Stage::Local))?;
        if asked.by_hand {
            // The later stages hold only the automatic uploads (module doc).
            return Ok(());
        }
        // A game's reports come by themselves, once a second; everything else needs asking.
        if self.recorder.recorder(now) != Recorder::Game {
            self.recorder.ask(now);
        }
        facts.recorder = self.recorder.recorder(now);
        gate::check(&staged(&facts, Stage::Game))?;
        if asked.measuring {
            return Ok(());
        }
        facts.line = match asked.live.map(|live| &live.s3) {
            Some(Ok(target)) => {
                self.line.observe(target, &self.post, now, asked.own_sent, asked.uploading)
            }
            _ => Line::Measuring,
        };
        gate::check(&facts)
    }

    /// The facts that cost nothing, with the rest as far as it is known.
    fn facts<'a>(&self, asked: &Asked<'a>) -> Facts<'a> {
        let now = self.clock.now();
        Facts {
            enabled: asked.enabled,
            target: asked.live.map(|live| &live.config),
            keys_stored: asked.live.is_some_and(|live| live.keys_stored),
            limits: &asked.cloud.network,
            recorder: self.recorder.recorder(now),
            connection: ONLINE,
            line: Line::Measuring,
            paused: asked.paused,
            by_hand: asked.by_hand,
            now,
            local: self.clock.wall_now().with_offset_minutes(utc_offset_minutes()),
        }
    }

    /// Windows' word on the connection, asked at most once per [`CONNECTION_FOR`]. An answer
    /// that fails counts as no connection.
    fn connection(&mut self, now: Timestamp) -> Connection {
        if let Some((connection, at)) = self.connection
            && now.since(at) < CONNECTION_FOR
            && now >= at
        {
            return connection;
        }
        let connection = bsp_cloud::connection().unwrap_or_else(|error| {
            tracing::debug!("Windows did not tell the connection: {error}");
            Connection { internet: false, metered: false }
        });
        self.connection = Some((connection, now));
        connection
    }
}

#[cfg(test)]
#[path = "gates_tests.rs"]
mod tests;
