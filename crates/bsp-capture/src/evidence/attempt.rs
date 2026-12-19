//! One attempt on one process (`crate::evidence` module doc): what it judges with, what it read
//! so far, and the series the rule gets from it. Kept without an allocation per scan.

use bsp_model::time::Timestamp;

use super::EngineTimes;
use super::process::Event;
use super::rule::{
    COUNTER_SCANS, Cadence, Inputs, Prior, START_SCANS, Sample, Series, WindowFacts,
};

/// The most counter reads an attempt keeps: the first read and the scans after it.
const READS: usize = COUNTER_SCANS + 1;
const _: () = assert!(START_SCANS <= COUNTER_SCANS, "a start check keeps its reads too");

/// What an attempt checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A remembered found game's start check.
    Start,
    /// The whole rule.
    Rule(Prior),
}

impl Kind {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Rule(prior) => prior.name(),
        }
    }
}

/// Up to [`READS`] samples.
#[derive(Clone, Copy, Debug)]
pub(super) struct Samples {
    kept: [Sample; READS],
    len: usize,
}

impl Samples {
    const fn new() -> Self {
        Self { kept: [Sample { three_d: None, decode: 0 }; READS], len: 0 }
    }

    fn push(&mut self, sample: Sample) {
        if let Some(slot) = self.kept.get_mut(self.len) {
            *slot = sample;
            self.len += 1;
        }
    }

    pub(super) fn all(&self) -> &[Sample] {
        self.kept.get(..self.len).unwrap_or_default()
    }
}

/// One counter read against the read before: the deltas of a [`Sample`].
fn sample(before: Option<EngineTimes>, now: Option<EngineTimes>) -> Sample {
    let Some(now) = now else { return Sample { three_d: None, decode: 0 } };
    let (three_d, decode) = before.map_or((0, 0), |before| {
        (now.three_d.saturating_sub(before.three_d), now.decode.saturating_sub(before.decode))
    });
    Sample { three_d: Some(three_d), decode }
}

/// One running attempt.
#[derive(Debug)]
pub(super) struct Attempt {
    pub(super) kind: Kind,
    /// The window it judges: the process's window in front at its start (none for a start
    /// check).
    pub(super) hwnd: Option<isize>,
    pub(super) event: Event,
    pub(super) number: u8,
    pub(super) facts: WindowFacts,
    pub(super) samples: Samples,
    last: Option<EngineTimes>,
    /// False once a read found the counters unavailable.
    pub(super) counters: bool,
    pub(super) cadence: Option<Cadence>,
    /// When the probe of this attempt started, while it runs.
    pub(super) probing: Option<Timestamp>,
    /// The counters are done and the probe waits for another process's probe to end.
    pub(super) queued: bool,
    pub(super) inputs: Inputs,
    /// Scans waited for input since G3 passed.
    pub(super) waited: u32,
}

impl Attempt {
    pub(super) fn new(kind: Kind, hwnd: Option<isize>, event: Event, number: u8) -> Self {
        Self {
            kind,
            hwnd,
            event,
            number,
            facts: WindowFacts::default(),
            samples: Samples::new(),
            last: None,
            counters: true,
            cadence: None,
            probing: None,
            queued: false,
            inputs: Inputs::new(),
            waited: 0,
        }
    }

    /// Takes one counter read.
    pub(super) fn read(&mut self, read: Option<EngineTimes>) {
        self.samples.push(sample(self.last, read));
        self.last = read.or(self.last);
    }

    /// The counter phase is over: the probe waits, started, ran or was not needed.
    pub(super) const fn past_counters(&self) -> bool {
        self.queued || self.probing.is_some() || self.cadence.is_some()
    }

    /// The series the rule judges.
    pub(super) fn series(&self) -> Series<'_> {
        let prior = match self.kind {
            Kind::Rule(prior) => prior,
            Kind::Start => Prior::Store,
        };
        Series {
            prior,
            facts: self.facts,
            counters: self.counters,
            samples: self.samples.all(),
            cadence: self.cadence,
            inputs: self.inputs,
            waited: self.waited,
        }
    }
}
