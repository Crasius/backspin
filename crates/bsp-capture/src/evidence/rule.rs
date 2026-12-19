//! The rule (pure): what one attempt saw of a candidate to a verdict with the gate that failed or
//! what it waits for (`crate::evidence` module doc, The rule). Every number here is our own.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use bsp_model::time::TimeSpan;

/// The counter scans after the first read (4 scans, 6 s).
pub(crate) const COUNTER_SCANS: usize = 4;
/// Of those, the scans whose 3D running time must advance (G1).
pub(crate) const DRAW_SCANS: usize = 3;
/// Of those, the most scans whose decode running time may advance (G2).
pub(crate) const DECODE_SCANS: usize = 1;
/// The buckets of the cadence probe (G3), each [`BUCKET_SPAN`] long.
pub(crate) const BUCKETS: usize = 6;
/// The length of one bucket of the probe.
pub(crate) const BUCKET_SPAN: TimeSpan = TimeSpan::from_millis(500);
/// The whole probe: six buckets.
pub(crate) const PROBE_SPAN: TimeSpan = TimeSpan::from_secs(3);
/// The fewest frame arrivals per bucket (20 fps).
pub(crate) const MIN_ARRIVALS: u32 = 10;
/// The scans G4 looks at, the newest last: input in [`INPUT_SCANS`] of the last eight.
pub(crate) const INPUT_WINDOW: u32 = 8;
/// Of those, the scans with input G4 asks for.
pub(crate) const INPUT_SCANS: u32 = 4;
/// The most scans an attempt waits for input once G1 to G3 passed (5 min).
pub(crate) const INPUT_WAIT: u32 = 200;
/// The scans after the first read of a remembered game's start check.
pub(crate) const START_SCANS: usize = 4;
/// Of those, the scans whose 3D running time must advance for it to record.
pub(crate) const START_DRAW_SCANS: usize = 2;

/// What the image path says of a candidate the rule judges, which decides the shape gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Prior {
    /// Nothing names it: it is judged only while its window holds full screen, and the shape
    /// gates apply.
    Unknown,
    /// Windows' own game list names its image: judged in any window in front.
    Hinted,
    /// Its image lies in a store's install folder: judged in any window in front.
    Store,
}

impl Prior {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Hinted => "hint",
            Self::Store => "store",
        }
    }
}

/// G0: what the scan knows of the candidate's window and process, and the window's style, menu
/// and the shell's window read once per attempt.
#[expect(clippy::struct_excessive_bools, reason = "six independent facts of one window")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowFacts {
    /// Its client area covers its monitor, held for two scans.
    pub full_screen: bool,
    /// It has `WS_MAXIMIZE`.
    pub maximized: bool,
    /// It has a menu bar.
    pub menu: bool,
    /// It is the shell's desktop window.
    pub shell: bool,
    /// Its program lies in our own install folder.
    pub own: bool,
    /// Its process owns a visible topmost, layered, click-through window.
    pub overlay: bool,
}

/// One counter read of the candidate's process against the read before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sample {
    /// How far its 3D engines' running time advanced since the read before, in 100 ns; `None`
    /// when the process had no `GPU Engine` instance in this read.
    pub three_d: Option<u64>,
    /// How far its video-decode engines' running time advanced, in 100 ns.
    pub decode: u64,
}

impl Sample {
    pub(crate) fn drew(self) -> bool {
        self.three_d.is_some_and(|advanced| advanced > 0)
    }

    pub(crate) fn decoded(self) -> bool {
        self.decode > 0
    }
}

/// Input per scan of one attempt, counted from its first counter read (G4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Inputs {
    /// The last eight scans, the newest in bit 0.
    bits: u8,
    /// The scans so far.
    scans: u32,
}

impl Inputs {
    pub(crate) const fn new() -> Self {
        Self { bits: 0, scans: 0 }
    }

    pub(crate) fn push(&mut self, input: bool) {
        self.bits = (self.bits << 1) | u8::from(input);
        self.scans = self.scans.saturating_add(1);
    }

    /// G4: input in [`INPUT_SCANS`] of the last [`INPUT_WINDOW`] scans.
    pub(crate) const fn passes(self) -> bool {
        self.bits.count_ones() >= INPUT_SCANS
    }

    /// The last eight scans, oldest first, for the log.
    pub(crate) fn last(self) -> impl Iterator<Item = bool> {
        let kept = self.scans.min(INPUT_WINDOW);
        (0..kept).rev().map(move |back| self.bits & (1 << back) != 0)
    }
}

/// What the cadence probe (G3) saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cadence {
    /// Frame arrivals per bucket.
    Arrivals([u32; BUCKETS]),
    /// The window runs in exclusive full screen, where WGC delivers no frames: G3 passes.
    Exclusive,
    /// The probe could not run.
    Failed,
}

impl Cadence {
    fn presents(self) -> bool {
        match self {
            Self::Arrivals(buckets) => buckets.iter().all(|&n| n >= MIN_ARRIVALS),
            Self::Exclusive => true,
            Self::Failed => false,
        }
    }
}

/// Everything one attempt saw of a candidate.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Series<'a> {
    pub prior: Prior,
    pub facts: WindowFacts,
    /// The counters could be read; without them G1 and G2 are not judged.
    pub counters: bool,
    /// The first read (its deltas are zero) and the counter scans after it.
    pub samples: &'a [Sample],
    pub cadence: Option<Cadence>,
    pub inputs: Inputs,
    /// The scans waited for input since G3 passed.
    pub waited: u32,
}

/// A gate that failed for good: nothing waiting changes it, only an arming event
/// (`crate::evidence` module doc, Arming).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    Shell,
    Own,
    Overlay,
    Maximized,
    Menu,
    /// G1: the process never had a `GPU Engine` instance, after the retries.
    NoInstance,
    /// G1: its 3D running time advanced in too few scans, after the retries.
    Draws,
    /// G2: it decoded video in too many scans, after the retries.
    Decodes,
    /// G3: too few frame arrivals in a bucket, after the retries.
    Cadence,
    /// G4: nobody gave input while it waited.
    Input,
}

impl Gate {
    /// The gate's name in the decision log.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Shell => "G0 shell",
            Self::Own => "G0 own",
            Self::Overlay => "G0 overlay",
            Self::Maximized => "G0 maximized",
            Self::Menu => "G0 menu",
            Self::NoInstance => "G1 no instance",
            Self::Draws => "G1 draws",
            Self::Decodes => "G2 decodes",
            Self::Cadence => "G3 cadence",
            Self::Input => "G4 input",
        }
    }
}

/// Why a candidate cannot be judged now: it costs nothing and settles nothing
/// (`crate::evidence` module doc, Not yet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    /// No window of it is shown.
    Minimised,
    /// No window of it is in front.
    Behind,
    /// An unknown program's window in front does not hold full screen.
    Windowed,
    /// An unknown program while another game runs.
    BesideGame,
    /// G1: no `GPU Engine` instance yet.
    NoDevice,
    /// G1: its 3D running time did not advance.
    Idle,
    /// G2: it decodes video (an intro).
    Video,
    /// G3: too few frame arrivals (a still or loading screen).
    Still,
    /// The counters cannot be read at all.
    Unavailable,
}

impl Wait {
    /// The wait's name in the decision log.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Minimised => "minimised",
            Self::Behind => "behind",
            Self::Windowed => "windowed",
            Self::BesideGame => "beside_game",
            Self::NoDevice => "G1 no device",
            Self::Idle => "G1 idle",
            Self::Video => "G2 video",
            Self::Still => "G3 still",
            Self::Unavailable => "unavailable",
        }
    }

    /// The gate a wait of the retry ladder ends in (`crate::evidence` module doc, Ladder);
    /// `None` for a wait the ladder does not retry.
    pub(crate) const fn ladder_gate(self) -> Option<Gate> {
        match self {
            Self::NoDevice => Some(Gate::NoInstance),
            Self::Idle => Some(Gate::Draws),
            Self::Video => Some(Gate::Decodes),
            Self::Still => Some(Gate::Cadence),
            Self::Minimised
            | Self::Behind
            | Self::Windowed
            | Self::BesideGame
            | Self::Unavailable => None,
        }
    }
}

/// The verdict on a series, or what it still needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Game,
    NoGame(Gate),
    NotYet(Wait),
    /// Another counter scan.
    NeedsSample,
    /// The cadence probe.
    NeedsProbe,
    /// G1 to G3 passed; another scan for input.
    NeedsInput,
}

/// The verdict on `series` (module doc). Decides as early as the samples allow: a gate that can
/// no longer pass fails at once, so a failing candidate costs fewer reads.
pub(crate) fn judge(series: &Series<'_>) -> Verdict {
    if let Some(gate) = stage_zero(series.prior, series.facts) {
        return Verdict::NoGame(gate);
    }
    if series.counters
        && let Some(verdict) = counters(series.samples)
    {
        return verdict;
    }
    let Some(cadence) = series.cadence else { return Verdict::NeedsProbe };
    if !cadence.presents() {
        return Verdict::NotYet(Wait::Still);
    }
    if series.inputs.passes() {
        Verdict::Game
    } else if series.waited >= INPUT_WAIT {
        Verdict::NoGame(Gate::Input)
    } else {
        Verdict::NeedsInput
    }
}

/// G1 and G2 on the counter reads: `None` once both passed.
fn counters(samples: &[Sample]) -> Option<Verdict> {
    let Some((first, scans)) = samples.split_first() else {
        return Some(Verdict::NeedsSample);
    };
    if first.three_d.is_none() {
        return Some(Verdict::NotYet(Wait::NoDevice));
    }
    let scans = scans.get(..COUNTER_SCANS).unwrap_or(scans);
    let drew = scans.iter().filter(|s| s.drew()).count();
    let decoded = scans.iter().filter(|s| s.decoded()).count();
    if scans.len() - drew > COUNTER_SCANS - DRAW_SCANS {
        return Some(Verdict::NotYet(Wait::Idle));
    }
    if decoded > DECODE_SCANS {
        return Some(Verdict::NotYet(Wait::Video));
    }
    (scans.len() < COUNTER_SCANS).then_some(Verdict::NeedsSample)
}

/// The G0 gate the facts fail for `prior`: shell, own and overlay always, maximised and menu only
/// for an unknown program.
fn stage_zero(prior: Prior, facts: WindowFacts) -> Option<Gate> {
    let shape = prior == Prior::Unknown;
    let failed = [
        (facts.shell, Gate::Shell),
        (facts.own, Gate::Own),
        (facts.overlay, Gate::Overlay),
        (shape && facts.maximized, Gate::Maximized),
        (shape && facts.menu, Gate::Menu),
    ];
    failed.into_iter().find_map(|(fails, gate)| fails.then_some(gate))
}

/// The verdict of a remembered game's start check on `samples`, the first read and the scans
/// after it: `Some(true)` once its 3D running time advanced in [`START_DRAW_SCANS`] scans,
/// `Some(false)` once it can no longer within [`START_SCANS`], `None` while it still can. A read
/// without an instance counts as a scan without drawing, so a game whose device comes up a
/// moment after its window still passes.
pub(crate) fn start_check(samples: &[Sample]) -> Option<bool> {
    let scans = samples.get(1..).unwrap_or_default();
    let scans = scans.get(..START_SCANS).unwrap_or(scans);
    let drew = scans.iter().filter(|s| s.drew()).count();
    let missed = scans.len() - drew;
    if drew >= START_DRAW_SCANS {
        Some(true)
    } else if missed > START_SCANS - START_DRAW_SCANS {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
#[path = "rule_tests.rs"]
mod tests;
