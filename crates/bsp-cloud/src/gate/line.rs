//! The quiet-line rule (`docs/architecture.md`, Cloud, The gates, Quiet line): whether this
//! PC's other traffic leaves the line to an upload.
//!
//! # What it sees
//! [`Sample`]s of one network interface's byte counters, about once a second
//! (`crate::LineCounters` reads them). Two samples give the bytes received and sent in
//! between; the uploader's own bytes are taken off, and what is left is this PC's other
//! traffic. Each direction is held against the user's threshold by itself: a download fills
//! the line as an upload does. Other devices behind the same router are invisible to an
//! adapter's counters \[docs\]; the rate limit protects them.
//!
//! # The rule
//! - The line is [`Line::Quiet`] once the other traffic stayed under the threshold for
//!   [`OPEN_AFTER`] without a gap.
//! - Before an upload runs, one interval at or above the threshold ends that at once.
//! - While an upload runs, the other traffic must stay at or above the threshold for
//!   [`CLOSE_AFTER`] to close the gate, so one burst of a page load does not drop a part in
//!   flight; then [`OPEN_AFTER`] of quiet open it again.
//!
//! # Our own bytes
//! The uploader says how many bytes of files it handed to the target since the last sample.
//! The wire carries more than that: TCP, IP and frame headers and the TLS records on the way
//! out, and the acknowledgements on the way in. [`OWN_OVERHEAD`] of our bytes is taken off
//! each direction for it (our own number). Measured on a PC over 50 s of an upload
//! at 20 Mbit/s (`tests/fixtures/line_series/README.md`): the interface sent 2.0 %
//! more than the upload's bytes and received 1.8 % of them, and from one second to the next
//! the sent bytes ran up to 9.6 % ahead of what the uploader had counted (the socket's
//! buffer). A sixteenth, 6.25 %, kept every second of that recording under 1 Mbit/s of
//! apparent other traffic. Other traffic below that share of the upload's rate is therefore
//! not seen while an upload runs.
//!
//! # What a sample cannot tell
//! - **A counter that went back** (a 32-bit counter of an old driver that wrapped, an adapter
//!   that was reset): the interval tells nothing, neither quiet nor busy. The windows keep
//!   running from the samples around it, and the new value is the next base. One second
//!   without a verdict cannot hide the [`CLOSE_AFTER`] of traffic that close the gate.
//! - **Another interface** (the route moved from Wi-Fi to the cable), **a gap** longer than
//!   [`MAX_GAP`] (the PC slept) or time that ran backwards: what was measured is about
//!   another line or another time, so the rule starts over with [`Line::Measuring`].
//! - **The same instant** as the sample before (two rounds of a clock a test steps): an
//!   interval of no time tells nothing. The sample is passed over, and the uploader's bytes
//!   it brought count with the next interval.
//! - **No sample** (the counters cannot be read): [`Line::Unreadable`], closed, and the rule
//!   starts over with the next sample.
//!
//! One observation costs a few integer operations and allocates nothing (a test counts).

use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::Bitrate;

/// Quiet for this long opens the gate (`docs/architecture.md`: 30 s; our own).
pub const OPEN_AFTER: TimeSpan = TimeSpan::from_secs(30);
/// Busy for this long closes the gate under a running upload (10 s; our own).
pub const CLOSE_AFTER: TimeSpan = TimeSpan::from_secs(10);
/// Two samples further apart than this are not one measurement (our own).
pub const MAX_GAP: TimeSpan = TimeSpan::from_secs(5);
/// The share of our own bytes taken off each direction on top of them, as a divisor: a
/// sixteenth (module doc, Our own bytes).
pub const OWN_OVERHEAD: u64 = 16;

/// 100 ns units per second.
const HNS_PER_SEC: u128 = 10_000_000;

/// One reading of an interface's byte counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub at: Timestamp,
    /// Which interface the counters belong to (its LUID); a change starts the rule over.
    pub interface: u64,
    /// Bytes received since the interface came up.
    pub received: u64,
    /// Bytes sent since the interface came up.
    pub sent: u64,
}

/// What the rule says of the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// Not yet [`OPEN_AFTER`] of quiet; closed.
    Measuring,
    /// Open.
    Quiet,
    /// This PC's other traffic is at or above the threshold; closed.
    Busy,
    /// The counters could not be read; closed.
    Unreadable,
}

/// The quiet-line rule over a series of samples (module doc).
#[derive(Clone, Debug)]
pub struct QuietLine {
    /// Bits per second.
    threshold: u64,
    last: Option<Sample>,
    line: Line,
    /// The start of the quiet run that has not yet opened the gate.
    quiet_since: Option<Timestamp>,
    /// The start of the busy run under an upload that has not yet closed the gate.
    busy_since: Option<Timestamp>,
    /// The other traffic of the last interval, the busier direction, in bits per second.
    other: Option<u64>,
    /// The uploader's bytes of samples passed over at the same instant (module doc).
    carried: u64,
}

impl QuietLine {
    /// The rule with the user's threshold, before its first sample.
    pub fn new(threshold: Bitrate) -> Self {
        Self {
            threshold: u64::from(threshold.as_bps()),
            last: None,
            line: Line::Measuring,
            quiet_since: None,
            busy_since: None,
            other: None,
            carried: 0,
        }
    }

    /// The user changed the threshold; what was measured stays.
    pub fn set_threshold(&mut self, threshold: Bitrate) {
        self.threshold = u64::from(threshold.as_bps());
    }

    /// What the rule says now.
    pub const fn line(&self) -> Line {
        self.line
    }

    /// This PC's other traffic over the last interval, the busier direction; `None` before an
    /// interval was measured or after the rule started over. Shown with a busy line, so the
    /// user reads what holds the uploads back ("line busy (2.3 Mbit/s)").
    pub fn other(&self) -> Option<Bitrate> {
        self.other.map(|bps| Bitrate::from_bps(u32::try_from(bps).unwrap_or(u32::MAX)))
    }

    /// Takes the next sample (`None`: the counters could not be read) with the bytes of files
    /// the uploader sent since the sample before, and whether an upload runs.
    pub fn observe(&mut self, sample: Option<Sample>, own_sent: u64, uploading: bool) -> Line {
        let Some(sample) = sample else {
            self.start_over(None);
            self.line = Line::Unreadable;
            return self.line;
        };
        let Some(last) = self.last else {
            self.start_over(Some(sample));
            return self.line;
        };
        let span = sample.at.since(last.at);
        if last.interface == sample.interface && span.as_hns() == 0 {
            self.carried = self.carried.saturating_add(own_sent);
            return self.line;
        }
        if last.interface != sample.interface || span > MAX_GAP || span.as_hns() < 0 {
            self.start_over(Some(sample));
            return self.line;
        }
        let own_sent = own_sent.saturating_add(std::mem::take(&mut self.carried));
        self.last = Some(sample);
        let received = sample.received.checked_sub(last.received);
        let sent = sample.sent.checked_sub(last.sent);
        let (Some(received), Some(sent)) = (received, sent) else {
            return self.line;
        };
        let overhead = own_sent / OWN_OVERHEAD;
        let received = received.saturating_sub(overhead);
        let sent = sent.saturating_sub(own_sent.saturating_add(overhead));
        self.other = Some(rate(received.max(sent), span));
        let busy = self.reaches_threshold(received, span) || self.reaches_threshold(sent, span);
        if busy {
            self.busy_interval(last.at, sample.at, uploading);
        } else {
            self.quiet_interval(last.at, sample.at);
        }
        self.line
    }

    /// Whether `bytes` over `span` are the threshold's rate or more.
    fn reaches_threshold(&self, bytes: u64, span: TimeSpan) -> bool {
        let span = u128::try_from(span.as_hns()).unwrap_or(0);
        u128::from(bytes) * 8 * HNS_PER_SEC >= u128::from(self.threshold) * span
    }

    fn busy_interval(&mut self, from: Timestamp, to: Timestamp, uploading: bool) {
        self.quiet_since = None;
        if self.line == Line::Quiet && uploading {
            let since = *self.busy_since.get_or_insert(from);
            if to.since(since) < CLOSE_AFTER {
                return;
            }
        }
        self.busy_since = None;
        self.line = Line::Busy;
    }

    fn quiet_interval(&mut self, from: Timestamp, to: Timestamp) {
        self.busy_since = None;
        if self.line == Line::Quiet {
            return;
        }
        let since = *self.quiet_since.get_or_insert(from);
        if to.since(since) >= OPEN_AFTER {
            self.quiet_since = None;
            self.line = Line::Quiet;
        } else {
            self.line = Line::Measuring;
        }
    }

    fn start_over(&mut self, base: Option<Sample>) {
        self.last = base;
        self.carried = 0;
        self.other = None;
        self.quiet_since = None;
        self.busy_since = None;
        self.line = Line::Measuring;
    }
}

/// `bytes` over `span` in bits per second (zero for an empty span).
fn rate(bytes: u64, span: TimeSpan) -> u64 {
    let span = u128::try_from(span.as_hns()).unwrap_or(0);
    let bps = (u128::from(bytes) * 8 * HNS_PER_SEC).checked_div(span).unwrap_or(0);
    u64::try_from(bps).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[path = "line_tests.rs"]
mod tests;
