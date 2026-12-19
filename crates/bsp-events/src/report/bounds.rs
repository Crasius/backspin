//! The bounds on what a game's fetch hands back (`super`, The result; every number our own).
//! A report is made by a game's parser from a publisher's answer, so the machinery holds it to
//! bounds of its own before anything computes with it: at most [`MAX_EVENTS`] events and
//! [`MAX_ANCHORS`] anchors (the first ones stay), every time within zero to [`MAX_TIME`] (so
//! the alignment's arithmetic cannot overflow), and every kind one the game declares (the
//! trigger policy knows no other). What is cut is counted, for the recorder's log.
#![warn(clippy::indexing_slicing)]

use bsp_integration::MatchReport;
use bsp_model::event::EventDef;
use bsp_model::time::TimeSpan;

/// The most events of one report.
pub const MAX_EVENTS: usize = 512;
/// The most anchors of one report.
pub const MAX_ANCHORS: usize = 64;
/// The longest time since a report's zero.
pub const MAX_TIME: TimeSpan = TimeSpan::from_secs(6 * 3600);

/// What [`bound`] cut from a report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cut {
    /// Events and anchors beyond [`MAX_EVENTS`] and [`MAX_ANCHORS`].
    pub beyond: usize,
    /// Events and anchors with a time outside zero to [`MAX_TIME`].
    pub times: usize,
    /// Events of a kind the game does not declare.
    pub kinds: usize,
}

impl Cut {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// `report` within the bounds (module doc), for a game that declares the kinds `declared`.
pub fn bound(mut report: MatchReport, declared: &[&'static EventDef]) -> (MatchReport, Cut) {
    let mut cut = Cut::default();
    let in_time = |at: TimeSpan| !at.is_negative() && at <= MAX_TIME;
    report.events.retain(|event| {
        let known = declared.contains(&event.kind);
        let timed = event.at.is_none_or(in_time);
        cut.kinds += usize::from(!known);
        cut.times += usize::from(known && !timed);
        known && timed
    });
    let anchors = report.anchors.len();
    report.anchors.retain(|anchor| in_time(anchor.at));
    cut.times += anchors - report.anchors.len();
    cut.beyond += report.events.len().saturating_sub(MAX_EVENTS);
    cut.beyond += report.anchors.len().saturating_sub(MAX_ANCHORS);
    report.events.truncate(MAX_EVENTS);
    report.anchors.truncate(MAX_ANCHORS);
    (report, cut)
}

#[cfg(test)]
mod tests {
    use bsp_integration::{MatchMoment, ReportAnchor, ReportEvent};
    use bsp_model::event::BOOKMARK;

    use super::*;

    static KILL: EventDef = EventDef { id: "kill", ..BOOKMARK };
    static OTHER: EventDef = EventDef { id: "other", ..BOOKMARK };

    fn kill(secs: i64) -> ReportEvent {
        ReportEvent { kind: &KILL, at: Some(TimeSpan::from_secs(secs)), round: None, value: 0 }
    }

    fn end_of(round: u32, secs: i64) -> ReportAnchor {
        ReportAnchor { moment: MatchMoment::RoundEnd(round), at: TimeSpan::from_secs(secs) }
    }

    #[test]
    fn a_report_is_cut_to_its_bounds_and_what_is_cut_is_counted() {
        let mut events: Vec<ReportEvent> = (0..600).map(kill).collect();
        events.push(kill(-1));
        events.push(kill(6 * 3600 + 1));
        events.push(ReportEvent { kind: &OTHER, ..kill(5) });
        events.push(ReportEvent { at: None, ..kill(0) });
        let mut anchors: Vec<ReportAnchor> = (0..70).map(|n| end_of(n, i64::from(n))).collect();
        anchors.push(end_of(70, 7 * 3600));
        let report = MatchReport { events, anchors, ..MatchReport::default() };

        let (bounded, cut) = bound(report, &[&KILL]);
        assert_eq!((bounded.events.len(), bounded.anchors.len()), (MAX_EVENTS, MAX_ANCHORS));
        assert_eq!(bounded.events.first(), Some(&kill(0)), "the first stay");
        assert_eq!(bounded.events.last(), Some(&kill(511)));
        // 601 events in bounds (600 timed and the one without a time) and 70 anchors.
        assert_eq!(cut, Cut { beyond: 89 + 6, times: 3, kinds: 1 });
        assert!(!cut.is_empty());

        let small = MatchReport { events: vec![kill(1)], ..MatchReport::default() };
        let (kept, cut) = bound(small.clone(), &[&OTHER, &KILL]);
        assert_eq!((kept, cut.is_empty()), (small, true));
    }
}
