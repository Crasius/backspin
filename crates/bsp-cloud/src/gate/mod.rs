//! Whether an upload may run now (`docs/architecture.md`, Cloud, The gates).
//!
//! [`check`] is pure: the [`Facts`] in, go or the first closed gate's [`WaitReason`] out. The
//! uploader gathers the facts (the settings, the key store, the recorder's pipe through
//! [`GameWatch`], Windows through `crate::connection` and `crate::LineCounters` with
//! [`QuietLine`], the clocks) and asks before a clip starts and once a second while it runs.
//!
//! # The gates, in the order they are asked
//! | Gate | Open when | Closed says |
//! |---|---|---|
//! | Module | the module is on, a target with an endpoint and a bucket is set up, its keys are in the store, its last connection test passed | [`WaitReason::ModuleOff`], [`WaitReason::NoTarget`], [`WaitReason::KeysMissing`], [`WaitReason::NotTested`] |
//! | Game | the recorder answers and has reported no game for [`NO_GAME_FOR`]; not asked for an upload by hand | [`WaitReason::NoRecorder`], [`WaitReason::Game`], [`WaitReason::AfterGame`] |
//! | Connection | Windows reports internet access; on a metered connection only when the user allowed it | [`WaitReason::Offline`], [`WaitReason::Metered`] |
//! | Hours | the local time lies in one of the user's windows, or there are none; not asked for an upload by hand | [`WaitReason::OutsideHours`] |
//! | Quiet line | [`Line::Quiet`]; not asked for an upload by hand | [`WaitReason::LineMeasuring`], [`WaitReason::LineBusy`], [`WaitReason::LineUnreadable`] |
//! | Rate | always: the limit slows an upload in `crate::pace` and never closes a gate | |
//! | Pause | the user did not pause | [`WaitReason::Paused`] |
//!
//! The first closed gate is the reason the settings show. A reason's text is fixed, without
//! a number that counts down, so the uploader's status changes when the reason does and not
//! once a second.
//!
//! # The user's hand
//! An upload the user started by hand ([`Facts::by_hand`]: "Upload now" on a clip, the upload that
//! ends a trim of a clip on its copy) waits for the module, the connection and the pause and for
//! nothing else. The game gate, the hours and the quiet line keep what the add-on does by itself
//! away from a match, the user's evening and a busy line; an upload the user asks for is the user's
//! own choice of the moment, so it also needs no recorder to say that no game runs.
//! [`WaitReason::automatic_only`] names the reasons such an upload never waits for.
//!
//! A Bring back the user started ("Bring back to this PC" on a clip or a selection) is the user's
//! hand in the same sense and passes the game gate as well. It is a job of the add-on's own and not
//! an upload, so it is not asked here: the add-on's action says which actions on a copy wait for
//! the game (`addon-cloud-s3`, `clip::actions`, While a game runs).
//!
//! # Not gates
//! Nothing due is not a closed gate (`crate::plan`), and a failure that is waited out is the
//! transfer's (`crate::transfer`, `retry`).

pub mod game;
pub mod line;

use crate::settings::{CloudTarget, NetworkLimits, TargetKind};
use bsp_model::time::{TimeSpan, Timestamp, WallTime};

pub use game::{GameWatch, Recorder};
pub use line::{Line, QuietLine, Sample};

/// The recorder must have reported no game for this long (`docs/architecture.md`: 60 s; our
/// own).
pub const NO_GAME_FOR: TimeSpan = TimeSpan::from_secs(60);

const MS_PER_DAY: i64 = 86_400_000;
/// 1970-01-01 was a Thursday; Monday is day 0 of the settings' week.
const EPOCH_WEEKDAY: i64 = 3;

/// What Windows says of the connection to the internet (`crate::connection`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connection {
    /// The connection reaches the internet.
    pub internet: bool,
    /// The connection costs by volume or has a data limit, or the PC is roaming.
    pub metered: bool,
}

/// Everything the gates depend on, at one moment.
#[derive(Clone, Copy, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "four independent facts of one moment")]
pub struct Facts<'a> {
    /// The module's switch (`CloudSettings::enabled`).
    pub enabled: bool,
    /// The target the uploads go to.
    pub target: Option<&'a CloudTarget>,
    /// The target's keys are in the Credential Manager.
    pub keys_stored: bool,
    pub limits: &'a NetworkLimits,
    pub recorder: Recorder,
    pub connection: Connection,
    pub line: Line,
    /// The user paused the uploads.
    pub paused: bool,
    /// The upload asked about is one the user started by hand (module doc, The user's hand).
    pub by_hand: bool,
    /// Now on the timeline [`Recorder::NoGame`] is stamped on.
    pub now: Timestamp,
    /// The wall clock shifted to local time (`WallTime::with_offset_minutes`), for the hours.
    pub local: WallTime,
}

/// Why no upload runs: the first closed gate (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WaitReason {
    ModuleOff,
    NoTarget,
    KeysMissing,
    NotTested,
    NoRecorder,
    Game,
    AfterGame,
    Offline,
    Metered,
    OutsideHours,
    LineMeasuring,
    LineBusy,
    LineUnreadable,
    Paused,
}

impl WaitReason {
    pub const ALL: [Self; 14] = [
        Self::ModuleOff,
        Self::NoTarget,
        Self::KeysMissing,
        Self::NotTested,
        Self::NoRecorder,
        Self::Game,
        Self::AfterGame,
        Self::Offline,
        Self::Metered,
        Self::OutsideHours,
        Self::LineMeasuring,
        Self::LineBusy,
        Self::LineUnreadable,
        Self::Paused,
    ];

    /// Whether only the uploads the add-on starts by itself wait for this reason: the game
    /// gate's, the hours' and the quiet line's (module doc, The user's hand).
    pub const fn automatic_only(self) -> bool {
        matches!(
            self,
            Self::NoRecorder
                | Self::Game
                | Self::AfterGame
                | Self::OutsideHours
                | Self::LineMeasuring
                | Self::LineBusy
                | Self::LineUnreadable
        )
    }

    /// The reason in the user's words, for `UploadStatus::waits_for`.
    pub const fn text(self) -> &'static str {
        match self {
            Self::ModuleOff => "Cloud uploads are switched off.",
            Self::NoTarget => "No cloud target is set up.",
            Self::KeysMissing => "The target's keys are missing.",
            Self::NotTested => "The connection test has not passed yet.",
            Self::NoRecorder => "The recorder is not running.",
            Self::Game => "A game is running.",
            Self::AfterGame => "Waiting for a minute without a game.",
            Self::Offline => "No internet connection.",
            Self::Metered => "The connection is metered.",
            Self::OutsideHours => "Outside the upload hours.",
            Self::LineMeasuring => "Checking that the connection is quiet.",
            Self::LineBusy => "This PC is using the connection.",
            Self::LineUnreadable => "The network adapter's counters cannot be read.",
            Self::Paused => "Uploads are paused.",
        }
    }

    /// The reason on a waiting clip's card: "Waits: " and a few words. An add-on may add the
    /// detail it knows ("Waits: line busy (2.3 Mbit/s)").
    pub const fn badge(self) -> &'static str {
        match self {
            Self::ModuleOff => "Waits: uploads off",
            Self::NoTarget => "Waits: no target",
            Self::KeysMissing => "Waits: keys missing",
            Self::NotTested => "Waits: connection test",
            Self::NoRecorder => "Waits: recorder",
            Self::Game => "Waits: game running",
            Self::AfterGame => "Waits: game just ended",
            Self::Offline => "Waits: offline",
            Self::Metered => "Waits: metered connection",
            Self::OutsideHours => "Waits: upload hours",
            Self::LineMeasuring => "Waits: checking line",
            Self::LineBusy => "Waits: line busy",
            Self::LineUnreadable => "Waits: line unreadable",
            Self::Paused => "Waits: paused",
        }
    }

    /// What ends the wait, the sentence after [`Self::text`].
    pub const fn until(self) -> &'static str {
        match self {
            Self::ModuleOff => "Switch cloud uploads on to upload.",
            Self::NoTarget => "Set up a cloud target to upload.",
            Self::KeysMissing => "Enter the target's keys in its settings to upload.",
            Self::NotTested => {
                "The upload starts once the test passes; the test runs while no game runs."
            }
            Self::NoRecorder => {
                "Automatic uploads need the recorder to tell that no game runs; start Backspin \
                 Recorder. Upload now does not wait for it."
            }
            Self::Game => {
                "Automatic uploads start a minute after the game ends; Upload now does not wait \
                 for it."
            }
            Self::AfterGame => {
                "Automatic uploads start once a minute has passed without a game; Upload now \
                 does not wait for it."
            }
            Self::Offline => "The upload starts when the connection is back.",
            Self::Metered => {
                "The upload starts on an unmetered connection, or once metered ones are allowed."
            }
            Self::OutsideHours => {
                "Automatic uploads start when the hours begin; Upload now does not wait for them."
            }
            Self::LineMeasuring | Self::LineBusy => {
                "Automatic uploads start after 30 s of a quiet line; Upload now does not wait for it."
            }
            Self::LineUnreadable => {
                "Automatic uploads start once the counters read again; Upload now does not wait."
            }
            Self::Paused => "Resume the uploads to start it.",
        }
    }
}

/// Whether an upload may run: `Ok`, or the first closed gate (module doc).
pub fn check(facts: &Facts<'_>) -> Result<(), WaitReason> {
    module(facts)?;
    if !facts.by_hand {
        game(facts)?;
    }
    connection(facts)?;
    if !facts.by_hand {
        if !in_hours(facts.limits, facts.local) {
            return Err(WaitReason::OutsideHours);
        }
        match facts.line {
            Line::Quiet => {}
            Line::Measuring => return Err(WaitReason::LineMeasuring),
            Line::Busy => return Err(WaitReason::LineBusy),
            Line::Unreadable => return Err(WaitReason::LineUnreadable),
        }
    }
    if facts.paused {
        return Err(WaitReason::Paused);
    }
    Ok(())
}

fn module(facts: &Facts<'_>) -> Result<(), WaitReason> {
    if !facts.enabled {
        return Err(WaitReason::ModuleOff);
    }
    let Some(target) = facts.target else {
        return Err(WaitReason::NoTarget);
    };
    let TargetKind::S3(s3) = &target.kind;
    if s3.endpoint.trim().is_empty() || s3.bucket.trim().is_empty() {
        return Err(WaitReason::NoTarget);
    }
    if !facts.keys_stored {
        return Err(WaitReason::KeysMissing);
    }
    if target.last_check.is_none() {
        return Err(WaitReason::NotTested);
    }
    Ok(())
}

fn game(facts: &Facts<'_>) -> Result<(), WaitReason> {
    game_gate(facts.recorder, facts.now)
}

/// The game gate alone (module doc, The gates): the rule every add-on that uploads shares, so
/// one whose module gate is not S3's (the share add-on's) holds back exactly as this one. An
/// upload the user started by hand is not asked (module doc, The user's hand).
pub fn game_gate(recorder: Recorder, now: Timestamp) -> Result<(), WaitReason> {
    match recorder {
        Recorder::NoAnswer => Err(WaitReason::NoRecorder),
        Recorder::Game => Err(WaitReason::Game),
        Recorder::NoGame { since } if now.since(since) < NO_GAME_FOR => Err(WaitReason::AfterGame),
        Recorder::NoGame { .. } => Ok(()),
    }
}

fn connection(facts: &Facts<'_>) -> Result<(), WaitReason> {
    connection_gate(facts.connection, facts.limits.metered)
}

/// The connection gate alone: `metered_allowed` is the user's word on a metered connection.
pub fn connection_gate(connection: Connection, metered_allowed: bool) -> Result<(), WaitReason> {
    if !connection.internet {
        return Err(WaitReason::Offline);
    }
    if connection.metered && !metered_allowed {
        return Err(WaitReason::Metered);
    }
    Ok(())
}

/// Whether the user's hours allow an upload at the local time `local`.
pub fn in_hours(limits: &NetworkLimits, local: WallTime) -> bool {
    let ms = local.as_unix_millis();
    let weekday = (ms.div_euclid(MS_PER_DAY) + EPOCH_WEEKDAY).rem_euclid(7);
    let minute = ms.rem_euclid(MS_PER_DAY) / 60_000;
    match (u8::try_from(weekday), u16::try_from(minute)) {
        (Ok(weekday), Ok(minute)) => limits.open_at(weekday, minute),
        _ => false,
    }
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
