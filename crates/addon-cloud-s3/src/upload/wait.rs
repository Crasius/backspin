//! Why a clip waits, in the user's words, and the log of it: a card that only says "Waiting"
//! for minutes tells the user nothing.
//!
//! [`Wait`] is everything that holds an upload back: a closed gate (`bsp_cloud::gate`), a
//! measurement or the sweep that runs first, another clip that goes up, a clip that still
//! changes, a target that refused the keys. [`words`] turns each into the card's badge ("Waits:
//! game running", "Waits: line busy (2.3 Mbit/s)") and the sentence the tooltip and the
//! viewer show, which ends with what ends the wait. No wait falls back to a bare word.
//!
//! [`WaitLog`] writes a line when a clip starts waiting and when the reason changes, never per
//! round: a busy line and a line being checked count as one reason, since the quiet-line rule
//! flips between them every few seconds on a chatty line.

use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::TimeWindow;
use bsp_i18n::{Kept, Value, kept, t};
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_model::units::Bitrate;

const MINUTES_PER_DAY: i64 = 1440;
/// 1970-01-01 was a Thursday; Monday is day 0 of the settings' week (`bsp_cloud::gate`).
const EPOCH_WEEKDAY: i64 = 3;

/// What holds an upload back (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    /// A closed gate.
    Gate(WaitReason),
    /// The line is being measured; the clip goes after it.
    Measuring,
    /// Unfinished uploads are being cleared; the clip goes after it.
    Sweep,
    /// Another clip goes up; this one goes after it.
    Behind,
    /// The clip's video changed lately (`bsp_cloud::plan::SETTLE`).
    Settling,
    /// The target refused the keys or has no such bucket (`crate::upload`, Refused keys).
    Halted,
}

impl Wait {
    /// The reason as the log tells it apart (module doc).
    fn logged(self) -> Self {
        match self {
            Self::Gate(WaitReason::LineBusy) => Self::Gate(WaitReason::LineMeasuring),
            other => other,
        }
    }
}

/// What the words of a wait may name.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Detail<'a> {
    /// This PC's other traffic over the last second (`bsp_cloud::gate::QuietLine::other`).
    pub(crate) other: Option<Bitrate>,
    /// The quiet line's threshold.
    pub(crate) threshold: Bitrate,
    /// The user's upload hours.
    pub(crate) hours: &'a [TimeWindow],
    /// The wall clock shifted to local time (`WallTime::with_offset_minutes`).
    pub(crate) local: WallTime,
    /// The target's refusal, while it halts the uploads.
    pub(crate) problem: Option<&'a Kept>,
}

/// A wait for the card and for the sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Words {
    /// The card's pill: "Waits: game running".
    pub(crate) badge: String,
    /// The tooltip and the viewer: why, and what ends the wait.
    pub(crate) sentence: Kept,
}

/// The words of `wait` (module doc).
pub(crate) fn words(wait: Wait, detail: &Detail<'_>) -> Words {
    let (badge, sentence) = match wait {
        Wait::Gate(WaitReason::LineBusy) => match detail.other {
            Some(other) => (
                format!("{} ({})", WaitReason::LineBusy.badge(), rate(other).said()),
                kept!(
                    "wait.busy",
                    other = rate(other),
                    quiet = rate(detail.threshold),
                    until = WaitReason::LineBusy.until(),
                ),
            ),
            None => gate(WaitReason::LineBusy),
        },
        Wait::Gate(WaitReason::OutsideHours) => match next_window(detail.hours, detail.local) {
            Some(window) => (
                format!("{} {}", WaitReason::OutsideHours.badge(), short_window(window)),
                kept!(
                    "wait.hours",
                    start = clock(window.start),
                    end = clock(window.end),
                    until = WaitReason::OutsideHours.until(),
                ),
            ),
            None => gate(WaitReason::OutsideHours),
        },
        Wait::Gate(reason) => gate(reason),
        Wait::Measuring => (t!("wait.measuring_badge").to_owned(), kept!("wait.measuring")),
        Wait::Sweep => (t!("wait.sweep_badge").to_owned(), kept!("wait.sweep")),
        Wait::Behind => (t!("wait.behind_badge").to_owned(), kept!("wait.behind")),
        Wait::Settling => (t!("wait.settling_badge").to_owned(), kept!("wait.settling")),
        Wait::Halted => {
            let why = detail.problem.cloned().unwrap_or_else(|| kept!("wait.refused"));
            (t!("wait.halted_badge").to_owned(), kept!("wait.halted", why))
        }
    };
    Words { badge, sentence }
}

/// A gate's own words, without a detail.
fn gate(reason: WaitReason) -> (String, Kept) {
    let sentence = kept!("wait.gate", why = reason.message(), until = reason.until());
    (reason.badge().to_owned(), sentence)
}

/// "2.3 Mbit/s", "850 kbit/s": a line's rate as it is sold, one decimal so it changes seldom.
pub(crate) fn rate(rate: Bitrate) -> Kept {
    let bps = rate.as_bps();
    if bps >= 1_000_000 {
        let tenths = (bps + 50_000) / 100_000;
        kept!("rate.mbit", rate = Value::decimal(f64::from(tenths) / 10.0, 1))
    } else {
        kept!("rate.kbit", rate = (bps + 500) / 1000)
    }
}

/// The window of `hours` that opens next after `local`; `None` without hours.
pub(crate) fn next_window(hours: &[TimeWindow], local: WallTime) -> Option<TimeWindow> {
    let ms = local.as_unix_millis();
    let day = ms.div_euclid(MINUTES_PER_DAY * 60_000);
    let weekday = (day + EPOCH_WEEKDAY).rem_euclid(7);
    let minute = ms.rem_euclid(MINUTES_PER_DAY * 60_000) / 60_000;
    let opens_in = |window: &TimeWindow| {
        (0..=7_i64)
            .filter(|ahead| {
                u8::try_from((weekday + ahead) % 7).is_ok_and(|day| window.days.contains(day))
            })
            .map(|ahead| ahead * MINUTES_PER_DAY + i64::from(window.start) - minute)
            .find(|minutes| *minutes > 0)
    };
    hours
        .iter()
        .filter_map(|window| Some((opens_in(window)?, *window)))
        .min_by_key(|(at, _)| *at)
        .map(|(_, window)| window)
}

/// "22–06", "22:30–06": whole hours alone.
fn short_window(window: TimeWindow) -> String {
    let at = |minute: u16| {
        if minute.is_multiple_of(60) { format!("{:02}", minute / 60) } else { clock(minute) }
    };
    format!("{}\u{2013}{}", at(window.start), at(window.end))
}

/// "22:00": a minute of the day.
fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// The waits the log has told (module doc).
#[derive(Debug, Default)]
pub(crate) struct WaitLog {
    told: Option<Wait>,
    clips: Vec<ClipId>,
}

impl WaitLog {
    /// What a round's `wait` adds to the log: `asked` are the clips the user asked for that
    /// wait, `due` whether anything else is due. A line when a clip starts waiting and when
    /// the reason changes; none while it stays.
    pub(crate) fn note(
        &mut self,
        wait: Option<Wait>,
        sentence: &str,
        asked: &[ClipId],
        due: bool,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        let Some(wait) = wait.filter(|_| due || !asked.is_empty()).map(Wait::logged) else {
            self.told = None;
            self.clips.clear();
            return lines;
        };
        if self.told == Some(wait) {
            let new = asked.iter().filter(|clip| !self.clips.contains(clip));
            lines.extend(new.map(|clip| format!("Clip {clip} waits: {sentence}")));
        } else {
            lines.push(match asked {
                [] => format!("The next upload waits: {sentence}"),
                [clip] => format!("Clip {clip} waits: {sentence}"),
                clips => format!("{} clips wait: {sentence}", clips.len()),
            });
        }
        self.told = Some(wait);
        self.clips.clear();
        self.clips.extend_from_slice(asked);
        lines
    }
}

#[cfg(test)]
mod tests {
    use bsp_cloud::gate::WaitReason;
    use bsp_cloud::settings::{TimeWindow, Weekdays};
    use bsp_i18n::Kept;
    use bsp_model::ids::ClipId;
    use bsp_model::time::WallTime;
    use bsp_model::units::Bitrate;

    use super::{Detail, Wait, WaitLog, next_window, rate, words};

    /// Thursday 1970-01-01, 12:00 local.
    const NOON: WallTime = WallTime::from_unix_millis(12 * 3_600_000);

    fn detail<'a>(hours: &'a [TimeWindow], problem: &'a Kept) -> Detail<'a> {
        Detail {
            other: Some(Bitrate::from_bps(2_340_000)),
            threshold: Bitrate::from_mbps(1),
            hours,
            local: NOON,
            problem: Some(problem),
        }
    }

    /// Every wait the add-on has reads as its own reason on the card and as a sentence that
    /// says what ends it; none is a bare word.
    #[test]
    fn every_wait_has_its_badge_and_its_sentence() {
        let night = [TimeWindow { days: Weekdays::ALL, start: 22 * 60, end: 6 * 60 }];
        let problem = Kept::from("The bucket does not exist.");
        let detail = detail(&night, &problem);
        let waits = WaitReason::ALL.map(Wait::Gate).into_iter().chain([
            Wait::Measuring,
            Wait::Sweep,
            Wait::Behind,
            Wait::Settling,
            Wait::Halted,
        ]);
        let mut badges = Vec::new();
        for wait in waits {
            let said = words(wait, &detail);
            assert!(said.badge.starts_with("Waits: ") && said.badge.len() > 9, "{wait:?}");
            let sentence = said.sentence.said();
            assert!(sentence.ends_with('.') && sentence.len() > 30, "{wait:?}");
            assert!(!badges.contains(&said.badge), "{wait:?} reads as another wait");
            badges.push(said.badge);
        }
        let table = [
            (Wait::Gate(WaitReason::LineBusy), "Waits: line busy (2.3 Mbit/s)"),
            (Wait::Gate(WaitReason::OutsideHours), "Waits: upload hours 22\u{2013}06"),
        ];
        for (wait, badge) in table {
            assert_eq!(words(wait, &detail).badge, badge);
        }
        let busy = words(Wait::Gate(WaitReason::LineBusy), &detail).sentence.said();
        assert!(busy.contains("2.3 Mbit/s besides the uploads") && busy.contains("1.0 Mbit/s"));
        let hours = words(Wait::Gate(WaitReason::OutsideHours), &detail).sentence.said();
        assert!(hours.contains("22:00 (until 06:00)"), "{hours}");
        let halted = words(Wait::Halted, &detail).sentence.said();
        assert!(halted.starts_with("The bucket does not exist."), "{halted}");
        let unknown = Detail { other: None, hours: &[], ..detail };
        let busy = words(Wait::Gate(WaitReason::LineBusy), &unknown).badge;
        assert_eq!(busy, "Waits: line busy", "before the first interval: no number");
    }

    #[test]
    fn rates_read_as_a_line_is_sold_and_the_next_window_is_the_one_that_opens_first() {
        assert_eq!(rate(Bitrate::from_bps(2_340_000)).said(), "2.3 Mbit/s");
        assert_eq!(rate(Bitrate::from_bps(999_400)).said(), "999 kbit/s");
        assert_eq!(rate(Bitrate::from_mbps(12)).said(), "12.0 Mbit/s");
        let weekend = TimeWindow { days: Weekdays::of(&[5, 6]), start: 9 * 60, end: 18 * 60 };
        let night = TimeWindow { days: Weekdays::WORKDAYS, start: 22 * 60, end: 6 * 60 };
        assert_eq!(next_window(&[weekend, night], NOON), Some(night), "Thursday 22:00 first");
        assert_eq!(next_window(&[weekend], NOON), Some(weekend), "Saturday");
        assert_eq!(next_window(&[], NOON), None);
    }

    /// One line when a clip starts waiting and one when the reason changes; none per round,
    /// and a line that flips between busy and being checked is one reason.
    #[test]
    fn the_log_tells_each_wait_once() {
        let (a, b) = (ClipId::from_u128(1), ClipId::from_u128(2));
        let game = Some(Wait::Gate(WaitReason::Game));
        let mut log = WaitLog::default();
        let first = log.note(game, "A game is running.", &[a], true);
        assert_eq!(first, [format!("Clip {a} waits: A game is running.")]);
        assert!(log.note(game, "A game is running.", &[a], true).is_empty(), "same reason");
        let joined = log.note(game, "A game is running.", &[a, b], true);
        assert_eq!(joined, [format!("Clip {b} waits: A game is running.")], "a new clip");
        let after = log.note(Some(Wait::Gate(WaitReason::AfterGame)), "Ended.", &[a, b], true);
        assert_eq!(after, ["2 clips wait: Ended.".to_owned()], "the reason changed");
        let busy = Some(Wait::Gate(WaitReason::LineBusy));
        let checking = Some(Wait::Gate(WaitReason::LineMeasuring));
        assert_eq!(log.note(busy, "Busy.", &[], true).len(), 1);
        assert!(log.note(checking, "Checking.", &[], true).is_empty(), "one reason to the log");
        assert!(log.note(busy, "Busy.", &[], true).is_empty(), "and back");
        assert!(log.note(None, "", &[], true).is_empty(), "the wait ended");
        assert_eq!(log.note(game, "Game.", &[], true).len(), 1, "a new wait is told again");
        assert!(log.note(game, "Game.", &[], false).is_empty(), "nothing due: nothing waits");
    }
}
