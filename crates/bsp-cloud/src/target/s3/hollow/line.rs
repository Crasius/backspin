//! The line of a measurement: how long bytes take on it ([`Line`]).
//!
//! All connections of one direction share its rate, and one connection has a bound of its own: the same
//! for each, or one between two, as a real store gives them (20 to 90 Mbit/s \[measured: Backblaze B2\]). A
//! connection begins slowly, as TCP does: ten segments in the first round trip, twice as many in
//! each that follows, and from the start again after a rest \[docs: RFC 6928, RFC 5681 (4.1)\]. An
//! answer comes a round trip after its request, and the service thinks before it.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What goes in the first round trip of a connection.
const FIRST: u64 = 14_600;
/// What the system's timer wakes late is caught up with.
const LATE: Duration = Duration::from_millis(20);

/// So much for all, so much for one connection, a round trip and what the service needs for an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    all_mbps: u64,
    /// The slowest connection and the fastest.
    one_mbps: (u64, u64),
    round_trip_ms: u64,
    thinks_ms: u64,
}

impl Line {
    /// `<Mbit/s of all>,<of one connection>,<round trip in ms>,<thinks in ms>`; that of one connection
    /// may be `<slowest>-<fastest>`.
    pub fn read(text: &str) -> Option<Self> {
        let own: Vec<&str> = text.split(',').map(str::trim).collect();
        let [all, one, round_trip, thinks] = *own else { return None };
        let (slowest, fastest) = one.split_once('-').unwrap_or((one, one));
        Some(Self {
            all_mbps: all.parse().ok()?,
            one_mbps: (slowest.parse().ok()?, fastest.parse().ok()?),
            round_trip_ms: round_trip.parse().ok()?,
            thinks_ms: thinks.parse().ok()?,
        })
    }

    pub fn written(self) -> String {
        let (slowest, fastest) = self.one_mbps;
        format!("{},{slowest}-{fastest},{},{}", self.all_mbps, self.round_trip_ms, self.thinks_ms)
    }

    /// The Mbit/s of the connection `number`: the same in every run, and even over all of them.
    fn of(self, number: u64) -> u64 {
        let (slowest, fastest) = self.one_mbps;
        slowest + fastest.saturating_sub(slowest) * (number * 5 % 8) / 7
    }

    /// Bits a second of all connections together.
    pub const fn rate(self) -> u64 {
        self.all_mbps * 1_000_000
    }

    pub(super) const fn round_trip(self) -> Duration {
        Duration::from_millis(self.round_trip_ms)
    }

    /// The time until an answer is on its way.
    pub(super) const fn answers(self) -> Duration {
        Duration::from_millis(self.round_trip_ms + self.thinks_ms)
    }
}

/// How far one direction of one connection is.
pub(super) struct Flow {
    /// The connection it is of.
    number: u64,
    /// Bytes it may have on their way.
    window: u64,
    free_at: Option<Instant>,
}

impl Flow {
    pub(super) const fn of(number: u64) -> Self {
        Self { number, window: FIRST, free_at: None }
    }

    /// How long `bytes` take on this connection alone, which goes on faster after them.
    fn takes(&mut self, line: Line, mut bytes: u64) -> Duration {
        let round_trip = line.round_trip().max(Duration::from_micros(500));
        let round = u64::try_from(round_trip.as_micros()).unwrap_or(u64::MAX);
        let most = (line.of(self.number) * round / 8).max(1);
        let mut micros = 0;
        while bytes > 0 {
            let window = self.window.min(most);
            let goes = bytes.min(window);
            micros += round * goes / window;
            self.window = (window + goes).min(most);
            bytes -= goes;
        }
        Duration::from_micros(micros)
    }
}

/// One direction of the line.
#[derive(Default)]
pub(super) struct Way {
    free_at: Mutex<Option<Instant>>,
}

#[expect(clippy::disallowed_methods, reason = "the line of a measurement runs on real time")]
impl Way {
    /// Waits until `bytes` of `flow` have crossed the line.
    pub(super) fn crosses(&self, line: Line, flow: &mut Flow, bytes: usize) {
        let bytes = u64::try_from(bytes).unwrap_or(0);
        let now = Instant::now();
        let since = now.checked_sub(LATE).unwrap_or(now);
        let rest = line.round_trip().max(LATE) * 4;
        if flow.free_at.is_some_and(|at| at + rest < now) {
            flow.window = FIRST;
        }
        let own = flow.free_at.unwrap_or(since).max(since) + flow.takes(line, bytes);
        flow.free_at = Some(own);
        let all = {
            let mut free_at = self.free_at.lock().unwrap_or_else(PoisonError::into_inner);
            let nanos = bytes * 8 * 1000 / line.all_mbps.max(1);
            let end = free_at.unwrap_or(since).max(since) + Duration::from_nanos(nanos);
            *free_at = Some(end);
            end
        };
        // Shorter waits than the system's timer add up and are made up later.
        let end = own.max(all);
        if end.saturating_duration_since(now) > Duration::from_millis(2) {
            std::thread::sleep(end.saturating_duration_since(Instant::now()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_begins_slowly_and_then_has_its_own_rate() {
        let line = Line::read("2500,121,20,100").unwrap();
        assert_eq!(Line::read(&line.written()), Some(line));
        assert_eq!(Line::read("2500,121"), None);
        let mut flow = Flow::of(0);
        let megabyte = flow.takes(line, 1_000_000);
        // Six round trips until it has its rate; one megabyte at 121 Mbit/s alone is 66 ms.
        assert!((130..=150).contains(&megabyte.as_millis()), "{megabyte:?}");
        let next = flow.takes(line, 1_000_000);
        assert!((64..=68).contains(&next.as_millis()), "{next:?}");
        let line = Line::read("2500,20-90,20,100").unwrap();
        assert_eq!(Line::read(&line.written()), Some(line));
        let mut rates: Vec<u64> = (8..16).map(|number| line.of(number)).collect();
        rates.sort_unstable();
        assert_eq!(rates, [20, 30, 40, 50, 60, 70, 80, 90]);
    }
}
