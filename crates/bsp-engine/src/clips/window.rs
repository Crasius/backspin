//! Which part of the ring a clip takes and which events mark it.
//!
//! - **Window.** A manual clip is the clip length up to the command's own time `at`, the moment
//!   the hotkey was pressed, however late the control thread gets to it; the length is capped at
//!   the replay buffer's. An auto clip is the policy's window, which the policy built from the
//!   events' own times. Neither uses the time the clip is saved (regression test
//!   `clip_window_uses_event_time_not_save_time`). The ring then starts the clip at the keyframe
//!   at or before the window's start (the GOP rule), and the clip presents from there.
//! - **Markers.** The events inside the clip's real span, from its first frame to its end, as
//!   offsets from the first frame: the policy's events and the recent bookmarks for an auto
//!   clip (the policy never sees a bookmark), the recent events (GSI, detector,
//!   bookmarks) for a manual clip and a recording. Each event is one marker, so one
//!   game moment is one marker: a source sends one event per moment ([`markers`]).
//! - **Recent events.** [`EventLog`] keeps the last [`RECENT_EVENTS`] events in time order; a full
//!   log drops its oldest.
//! - **Titles.** A source may give an event a caption (a KovaaK's highscore: its scenario and
//!   score); the log keeps the last [`RECENT_CAPTIONS`] with their events' times. A clip
//!   whose window holds a caption's time is named by the latest of them, auto and manual alike;
//!   a recording keeps its own name.
//! - **Labels.** The words an add-on gave a bookmark; the log keeps the last [`RECENT_LABELS`]
//!   with their bookmarks' times, and the clip's marker of that bookmark carries them.

use std::collections::VecDeque;

use bsp_model::clip::ClipKind;
use bsp_model::event::{BOOKMARK, Event, EventKind};
use bsp_model::settings::RecordingSettings;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_policy::ClipRequest;

pub(crate) const RECENT_EVENTS: usize = 256;
/// The captions kept (module doc, Titles; our own bound: a highscore comes at most once a run).
pub(crate) const RECENT_CAPTIONS: usize = 16;
/// The labels kept (module doc, Labels): as many as there are events.
pub(crate) const RECENT_LABELS: usize = RECENT_EVENTS;
/// How far before a window's start the markers reach: the GOP rule may start the clip up to one
/// GOP (1 s) earlier.
const MARKER_LEAD: TimeSpan = TimeSpan::from_secs(2);

/// The words of the bookmark at a time (module doc, Labels).
pub(crate) type Label = (Timestamp, String);

/// What asks for a clip.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ClipSource<'a> {
    Manual { length: Option<TimeSpan>, at: Timestamp },
    Auto(&'a ClipRequest),
}

/// The window to snapshot and the events that may mark the clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClipPlan {
    pub(crate) start: Timestamp,
    pub(crate) end: Timestamp,
    pub(crate) kind: ClipKind,
    pub(crate) events: Vec<Event>,
    pub(crate) labels: Vec<Label>,
    /// The latest caption inside the window (module doc, Titles).
    pub(crate) title: Option<String>,
}

/// The plan for `source` (module doc). `recent` holds the events of a manual clip, the
/// bookmarks of an auto clip and the captions of every clip.
pub(crate) fn plan_clip(
    source: ClipSource<'_>,
    recording: &RecordingSettings,
    recent: &EventLog,
) -> ClipPlan {
    match source {
        ClipSource::Manual { length, at } => {
            let length = length.unwrap_or(recording.clip_length).min(recording.replay_buffer);
            let start = at - length.max(TimeSpan::ZERO);
            let events = recent.within(start - MARKER_LEAD, at).collect();
            let labels = recent.labels_within(start - MARKER_LEAD, at);
            let title = recent.title_within(start, at);
            ClipPlan { start, end: at, kind: ClipKind::Manual, events, labels, title }
        }
        ClipSource::Auto(request) => {
            let bookmark = EventKind::of(&BOOKMARK);
            let mut events = request.markers.clone();
            let bookmarks = recent.within(request.start - MARKER_LEAD, request.end);
            // A match report's request holds the live bookmarks of its window already
            // (`control::sources::report`, `mark_live`).
            events.extend(bookmarks.filter(|e| e.kind == bookmark && !request.markers.contains(e)));
            events.sort_by_key(|event| event.time);
            ClipPlan {
                start: request.start,
                end: request.end,
                kind: ClipKind::Auto,
                events,
                labels: recent.labels_within(request.start - MARKER_LEAD, request.end),
                title: recent.title_within(request.start, request.end),
            }
        }
    }
}

/// The events that mark a file whose first frame is at `first` and which ends at `end`, each
/// with its offset from that frame: one marker per event (module doc, Markers), which the
/// sidecar makes from the event's own definition (`super::sidecar::mark`).
pub(crate) fn markers<'a>(
    events: impl IntoIterator<Item = &'a Event>,
    first: Timestamp,
    end: Timestamp,
) -> Vec<(Event, TimeSpan)> {
    let inside = events.into_iter().filter(|e| e.time >= first && e.time <= end);
    inside.map(|e| (*e, e.time.since(first))).collect()
}

/// The recent events and captions (module doc).
#[derive(Debug)]
pub(crate) struct EventLog {
    events: VecDeque<Event>,
    /// Captions with their events' times, in the order they came.
    captions: VecDeque<(Timestamp, String)>,
    labels: VecDeque<Label>,
}

impl Default for EventLog {
    fn default() -> Self {
        Self {
            events: VecDeque::with_capacity(RECENT_EVENTS),
            captions: VecDeque::with_capacity(RECENT_CAPTIONS),
            labels: VecDeque::new(),
        }
    }
}

impl EventLog {
    pub(crate) fn push(&mut self, event: Event) {
        if self.events.len() == RECENT_EVENTS {
            self.events.pop_front();
        }
        let at = self.events.partition_point(|e| e.time <= event.time);
        self.events.insert(at, event);
    }

    /// The events in `[start, end]`, in time order.
    pub(crate) fn within(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> impl Iterator<Item = Event> + '_ {
        self.events.iter().filter(move |e| e.time >= start && e.time <= end).copied()
    }

    /// Keeps `title` as the caption of the event at `at` (module doc, Titles).
    pub(crate) fn caption(&mut self, at: Timestamp, title: String) {
        if self.captions.len() == RECENT_CAPTIONS {
            self.captions.pop_front();
        }
        self.captions.push_back((at, title));
    }

    /// Keeps the words of the bookmark at `at` (module doc, Labels).
    pub(crate) fn label(&mut self, at: Timestamp, label: String) {
        if self.labels.len() == RECENT_LABELS {
            self.labels.pop_front();
        }
        self.labels.push_back((at, label));
    }

    /// The labels in `[start, end]`, in the order they came.
    pub(crate) fn labels_within(&self, start: Timestamp, end: Timestamp) -> Vec<Label> {
        self.labels.iter().filter(|(at, _)| *at >= start && *at <= end).cloned().collect()
    }

    /// The caption of the latest event in `[start, end]` (module doc, Titles).
    pub(crate) fn title_within(&self, start: Timestamp, end: Timestamp) -> Option<String> {
        let inside = self.captions.iter().filter(|(at, _)| *at >= start && *at <= end);
        inside.max_by_key(|(at, _)| *at).map(|(_, title)| title.clone())
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::event::{BOOKMARK, EventDef, EventSource};
    use bsp_model::game::GameId;
    use bsp_model::settings::Settings;

    use super::*;
    use crate::test_kinds::declared;

    fn t(ms: i64) -> Timestamp {
        Timestamp::from_hns(ms * 10_000)
    }

    fn event(kind: &'static EventDef, ms: i64, source: EventSource) -> Event {
        Event::new(kind, t(ms), source)
    }

    #[test]
    fn clip_window_uses_event_time_not_save_time() {
        let mut settings = Settings::default().recording;
        settings.clip_length = TimeSpan::from_secs(30);
        let kill = event(declared("cs2", "headshot"), 60_000, EventSource::GameApi);
        let request = ClipRequest {
            start: t(55_000),
            end: t(63_000),
            markers: vec![kill],
            game: GameId::new("cs2"),
            holds: None,
        };
        // The control thread saves the clip long after the event; the window stays the event's.
        let auto = plan_clip(ClipSource::Auto(&request), &settings, &EventLog::default());
        assert_eq!((auto.start, auto.end, auto.kind), (t(55_000), t(63_000), ClipKind::Auto));
        // A hotkey at 100 s handled whenever: the clip length up to 100 s.
        let mut log = EventLog::default();
        log.push(event(&BOOKMARK, 75_000, EventSource::Hotkey));
        log.push(event(&BOOKMARK, 40_000, EventSource::Hotkey));
        let source = ClipSource::Manual { length: None, at: t(100_000) };
        let manual = plan_clip(source, &settings, &log);
        assert_eq!((manual.start, manual.end), (t(100_000) - settings.clip_length, t(100_000)));
        assert_eq!(manual.events.len(), 1, "only the bookmark near the window, 70 s to 100 s");
    }

    /// The policy never sees a bookmark, so an auto clip takes the recent bookmarks inside
    /// its window beside the policy's events, once each, and no other recent event.
    #[test]
    fn an_auto_clip_is_marked_by_the_recent_bookmarks_inside_its_window() {
        let settings = Settings::default().recording;
        let kill = event(declared("cs2", "kill"), 60_000, EventSource::GameApi);
        let inside = event(&BOOKMARK, 58_000, EventSource::Hotkey);
        let mut log = EventLog::default();
        for logged in [inside, kill, event(&BOOKMARK, 40_000, EventSource::Hotkey)] {
            log.push(logged);
        }
        log.push(event(declared("cs2", "death"), 57_000, EventSource::GameApi));
        let mut request = ClipRequest {
            start: t(55_000),
            end: t(63_000),
            markers: vec![kill],
            game: GameId::new("cs2"),
            holds: None,
        };
        let plan = plan_clip(ClipSource::Auto(&request), &settings, &log);
        assert_eq!(plan.events, [inside, kill], "the bookmark inside, in time order");
        request.markers = vec![inside, kill];
        let plan = plan_clip(ClipSource::Auto(&request), &settings, &log);
        assert_eq!(plan.events, [inside, kill], "a request that holds it already: once");
    }

    #[test]
    fn a_manual_clip_is_never_longer_than_the_replay_buffer() {
        let mut settings = Settings::default().recording;
        settings.replay_buffer = TimeSpan::from_secs(20);
        let source = ClipSource::Manual { length: Some(TimeSpan::from_secs(90)), at: t(100_000) };
        let plan = plan_clip(source, &settings, &EventLog::default());
        assert_eq!(plan.start, t(80_000));
    }

    #[test]
    fn markers_are_offsets_from_the_first_frame_inside_the_file() {
        let events = [
            event(declared("cs2", "kill"), 9_000, EventSource::GameApi),
            event(declared("cs2", "headshot"), 12_500, EventSource::GameApi),
            event(&BOOKMARK, 20_000, EventSource::Hotkey),
            event(declared("cs2", "round_win"), 20_001, EventSource::GameApi),
        ];
        let markers = markers(&events, t(10_000), t(20_000));
        let at: Vec<i64> = markers.iter().map(|(_, at)| at.as_millis()).collect();
        assert_eq!(at, [2_500, 10_000]);
        assert_eq!((markers[0].0.kind.id(), markers[1].0.kind.id()), ("headshot", "bookmark"));
        assert_eq!(markers[1].0.source, EventSource::Hotkey);
    }

    /// A clip is named by the latest caption inside its window, auto and manual alike; one
    /// outside names nothing, and a full log forgets its oldest caption.
    #[test]
    fn a_clip_is_named_by_the_latest_caption_inside_its_window() {
        let settings = Settings::default().recording;
        let mut log = EventLog::default();
        log.caption(t(70_000), "A 1.00".to_owned());
        log.caption(t(135_000), "A 2.00".to_owned());
        let title = |log: &EventLog, start, end| {
            let request = ClipRequest {
                start: t(start),
                end: t(end),
                markers: Vec::new(),
                game: GameId::new("kovaaks"),
                holds: None,
            };
            plan_clip(ClipSource::Auto(&request), &settings, log).title
        };
        assert_eq!(title(&log, 5_000, 76_000).as_deref(), Some("A 1.00"));
        assert_eq!(title(&log, 70_000, 141_000).as_deref(), Some("A 2.00"), "the latest of two");
        assert_eq!(title(&log, 0, 60_000), None);
        let manual = ClipSource::Manual { length: Some(TimeSpan::from_secs(10)), at: t(140_000) };
        assert_eq!(plan_clip(manual, &settings, &log).title.as_deref(), Some("A 2.00"));
        let later = i64::try_from(RECENT_CAPTIONS).unwrap();
        for n in 0..later {
            log.caption(t(200_000 + n), format!("B {n}"));
        }
        assert_eq!(title(&log, 0, 150_000), None, "both are gone");
    }

    #[test]
    fn the_event_log_keeps_time_order_and_drops_the_oldest_when_full() {
        let mut log = EventLog::default();
        for i in 0..300 {
            log.push(event(declared("cs2", "kill"), 1_000 + i, EventSource::Detector));
        }
        log.push(event(declared("cs2", "death"), 1_100, EventSource::Detector));
        let all: Vec<Event> = log.within(t(0), t(10_000)).collect();
        assert_eq!(all.len(), RECENT_EVENTS);
        assert!(all.windows(2).all(|w| w[0].time <= w[1].time));
        assert_eq!(all[0].time, t(1_045));
    }
}
