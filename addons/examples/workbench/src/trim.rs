//! A cut of several tracks: handles that snap to the clips, a playhead and a zoom.
//! Shows `drawing` for lanes, `Drag`, `pointer` for the time under it and `scroll` across.

use backspin::prelude::*;

use crate::page_intro;

// All times here are in seconds.
const TOTAL_TIME: f32 = 60.0;
const SHORTEST_WINDOW: f32 = 2.0;
const SNAP_DISTANCE: f32 = 1.5;

const ZOOM_STEP: f32 = 0.25;
const LEAST_ZOOM: f32 = 0.5;
const MOST_ZOOM: f32 = 3.0;

const RULER_HEIGHT: f32 = 24.0;
const LANE_HEIGHT: f32 = 36.0;
/// The lanes as a group, whose hover shows the time under the pointer.
const LANES: &str = "trim-lane";

struct Track {
    name: &'static str,
    color: Color,
    clips: &'static [TrackClip],
}

struct TrackClip {
    name: &'static str,
    start: f32,
    end: f32,
}

const TRACKS: [Track; 3] = [
    Track {
        name: "Video",
        color: Color::Tone(Tone::Accent),
        clips: &[
            TrackClip { name: "Intro", start: 2.0, end: 18.0 },
            TrackClip { name: "Site Execute", start: 18.0, end: 44.0 },
            TrackClip { name: "Clutch", start: 44.0, end: 58.0 },
        ],
    },
    Track {
        name: "Game audio",
        color: Color::Tone(Tone::Good),
        clips: &[
            TrackClip { name: "Match SFX", start: 0.0, end: 30.0 },
            TrackClip { name: "Overtime SFX", start: 30.0, end: 58.0 },
        ],
    },
    Track {
        name: "Voice",
        color: Color::Tone(Tone::Warning),
        clips: &[
            TrackClip { name: "Callouts", start: 6.0, end: 16.0 },
            TrackClip { name: "Comms", start: 22.0, end: 40.0 },
            TrackClip { name: "Reaction", start: 46.0, end: 56.0 },
        ],
    },
];

/// The part of a clip that stays. All times are in seconds.
#[component]
pub struct TrimPlan {
    #[default(10.0)]
    start: State<f32>,
    #[default(44.0)]
    end: State<f32>,
    #[default(22.0)]
    playhead: State<f32>,
    #[default(1.0)]
    zoom: State<f32>,
    #[default(true)]
    snaps: State<bool>,
}

impl Component for TrimPlan {
    fn view(&self) -> View {
        let intro = page_intro(
            "Multi-Track Trim Plan",
            "Drag trim handles (snapping to clip edges), scrub the playhead, hover for time, Ctrl+wheel to zoom.",
        );
        let ruler = column(ruler()).width(self.timeline_width());
        let timeline =
            scroll(column((ruler, self.lanes())).gap(6.0)).scrolls(Scrolls::across()).grow();
        let snap_hint = if self.snaps.get() {
            "Snapping active (within 1.5s of clip boundaries)."
        } else {
            "Free trim mode (snapping off)."
        };
        scroll(
            column((
                intro,
                self.toolbar(),
                card(row((track_names(), timeline)).gap(Space::Medium).align(Align::Start)),
                small(snap_hint).muted(),
            ))
            .gap(Space::Medium)
            .pad(Space::Large),
        )
    }
}

impl TrimPlan {
    fn toolbar(&self) -> View {
        let start = self.start.get();
        let end = self.end.get();
        let window = format!("Window {} – {}", clock_time(start), clock_time(end));
        let length = format!("Length {}", clock_time(end - start));
        let playhead = format!("Playhead {}", clock_time(self.playhead.get()));
        row((
            chip(window).number().tone(Tone::Accent),
            chip(length).number(),
            chip(playhead).number(),
            spacer(),
            check("Snap to cuts", &self.snaps),
            self.timeline_zoom_controls(),
        ))
        .gap(Space::Small)
        .when(narrow(620.0), Roomed::down)
    }

    fn timeline_zoom_controls(&self) -> View {
        let zoom = format!("{:.1}x", self.zoom.get());
        let zoom_out = button("")
            .icon(Icon::MINUS)
            .quiet()
            .named("Zoom out")
            .on_click(Self::zoom_timeline_out);
        let zoom_in =
            button("").icon(Icon::PLUS).quiet().named("Zoom in").on_click(Self::zoom_timeline_in);
        row((zoom_out, small(zoom).number().width(36.0), zoom_in))
            .gap(Space::Tiny)
            .align(Align::Center)
    }

    /// The lanes with the trim window, the playhead and the pointer over them.
    fn lanes(&self) -> View {
        let start = share_of_total(self.start.get());
        let end = share_of_total(self.end.get());
        stack((
            column(TRACKS.iter().map(lane)).gap(6.0).width(share(1.0)),
            cut_away(start).at(0.0, 0.0),
            cut_away(1.0 - end).at(1.0, 0.0),
            trim_handle("Trim start handle", start).on(Drag, Self::drag_trim_start),
            trim_handle("Trim end handle", end).on(Drag, Self::drag_trim_end),
            self.playhead_line(),
            pointer_line(),
            pointer_time(),
        ))
        .height(120.0)
        .width(self.timeline_width())
        .group(LANES)
        .named("Timeline")
        .on(Wheel.ctrl(), Self::zoom_timeline_by_wheel)
    }

    /// The line at the time that plays, with a cap to drag it by.
    fn playhead_line(&self) -> View {
        let cap = column(())
            .size(12.0)
            .corners(Corners::Round)
            .fill(Tone::Bad)
            .edge(1.5, Color::ON_PICTURE);
        let line = column(()).width(2.0).grow().fill(Tone::Bad);
        column((cap, line))
            .align(Align::Center)
            .height(share(1.0))
            .cursor(Cursor::SizeAcross)
            .named("Playhead")
            .at(share_of_total(self.playhead.get()), 0.0)
            .by(0.5, 0.0)
            .on(Drag, Self::drag_playhead)
    }

    /// How wide the timeline is at the zoom it has, in points.
    fn timeline_width(&self) -> f32 {
        (720.0 * self.zoom.get()).clamp(480.0, 2400.0)
    }

    /// The seconds a drag went, on a timeline as wide as it is now.
    fn dragged_seconds(&self, hand: &HandAt) -> f32 {
        let [points_across, _] = hand.by;
        points_across / self.timeline_width() * TOTAL_TIME
    }

    fn drag_trim_start(&self, hand: HandAt) {
        let latest_start = self.end.get() - SHORTEST_WINDOW;
        let dragged_to = self.start.get() + self.dragged_seconds(&hand);
        let start = self.snapped(dragged_to.clamp(0.0, latest_start));
        self.start.set(start.min(latest_start));
    }

    fn drag_trim_end(&self, hand: HandAt) {
        let earliest_end = self.start.get() + SHORTEST_WINDOW;
        let dragged_to = self.end.get() + self.dragged_seconds(&hand);
        let end = self.snapped(dragged_to.clamp(earliest_end, TOTAL_TIME));
        self.end.set(end.max(earliest_end));
    }

    fn drag_playhead(&self, hand: HandAt) {
        let dragged_to = self.playhead.get() + self.dragged_seconds(&hand);
        self.playhead.set(dragged_to.clamp(0.0, TOTAL_TIME));
    }

    /// The edge of a clip that is near, when snapping is on; the time itself otherwise.
    fn snapped(&self, time: f32) -> f32 {
        if !self.snaps.get() {
            return time;
        }
        let is_near = |edge: &f32| (edge - time).abs() <= SNAP_DISTANCE;
        snap_edges().into_iter().find(is_near).unwrap_or(time)
    }

    fn zoom_timeline_in(&self) {
        self.change_timeline_zoom(ZOOM_STEP);
    }

    fn zoom_timeline_out(&self) {
        self.change_timeline_zoom(-ZOOM_STEP);
    }

    fn zoom_timeline_by_wheel(&self, hand: HandAt) {
        let [_, notches_down] = hand.by;
        self.change_timeline_zoom(if notches_down < 0.0 { -ZOOM_STEP } else { ZOOM_STEP });
    }

    fn change_timeline_zoom(&self, change: f32) {
        self.zoom.update(|zoom| *zoom = (*zoom + change).clamp(LEAST_ZOOM, MOST_ZOOM));
    }
}

/// Each track's colour and name, beside its lane.
fn track_names() -> View {
    let names = TRACKS.iter().map(|track| {
        let dot = column(()).size(8.0).corners(Corners::Round).fill(track.color);
        row((dot, small(track.name).one_line())).gap(6.0).align(Align::Center).height(LANE_HEIGHT)
    });
    let beside_ruler = column(()).height(RULER_HEIGHT);
    column((beside_ruler, column(names).gap(6.0))).gap(6.0).width(96.0)
}

/// A mark every five seconds, a longer one every ten, and the time every fifteen.
fn ruler() -> View {
    let mut marks = Drawing::new(1.0, RULER_HEIGHT);
    for seconds in (0..=60_u8).step_by(5) {
        let left = share_of_total(f32::from(seconds));
        let top = if seconds % 10 == 0 { 4.0 } else { 12.0 };
        marks = marks.line(vec![[left, top], [left, RULER_HEIGHT]], 1.0, Color::Line);
    }
    let times = (0..=60_u8)
        .step_by(15)
        .map(|seconds| small(clock_time(f32::from(seconds))).muted().number());
    stack((
        drawing(marks).spread_out().width(share(1.0)).height(RULER_HEIGHT),
        row(times).spread(Spread::Between).width(share(1.0)),
    ))
    .height(RULER_HEIGHT)
}

/// One track, its clips and their names drawn where they start.
fn lane(track: &Track) -> View {
    let mut lane =
        Drawing::new(1.0, LANE_HEIGHT).rect([0.0, 0.0], [1.0, LANE_HEIGHT], 4.0, Color::GROUND);
    for clip in track.clips {
        let left = share_of_total(clip.start);
        let width = (share_of_total(clip.end) - left).max(0.01);
        lane = lane.rect([left, 4.0], [width, 28.0], 4.0, track.color.faded(0.32)).text(
            [left + 0.012, 11.0],
            clip.name,
            12.0,
            Color::Text,
        );
    }
    drawing(lane)
        .spread_out()
        .width(share(1.0))
        .height(LANE_HEIGHT)
        .corners(Corners::Control)
        .cuts()
}

/// The shade over what is cut away.
fn cut_away(width: f32) -> View {
    column(()).width(share(width)).height(share(1.0)).fill(Color::Rgba(0, 0, 0, 96))
}

fn trim_handle(name: &str, share_across: f32) -> View {
    column(())
        .width(7.0)
        .height(share(1.0))
        .corners(3.0)
        .fill(Tone::Accent)
        .edge(1.0, Color::ON_ACCENT)
        .cursor(Cursor::SizeAcross)
        .named(name)
        .at(share_across, 0.0)
        .by(0.5, 0.0)
}

/// The pointer over the lanes, in steps of a second.
fn lane_pointer() -> Pointer {
    pointer(LANES).steps(61)
}

/// The hairline under the pointer.
fn pointer_line() -> View {
    column(())
        .width(1.0)
        .height(share(1.0))
        .fill(Color::Text.faded(0.45))
        .at(lane_pointer().x().over(0.0, 1.0), 0.0)
        .by(0.5, 0.0)
        .hidden()
        .when(within(LANES, Hover), Painted::shown)
}

/// The time under the pointer.
fn pointer_time() -> View {
    let times = (0..=60_u8).map(|seconds| clock_time(f32::from(seconds)));
    small(lane_pointer().names(times))
        .number()
        .pad(Pads::of(6.0, 2.0))
        .corners(Corners::Control)
        .fill(Color::Surface)
        .edge(1.0, Color::EDGE)
        .at(lane_pointer().x().over(0.0, 1.0), 0.0)
        .shift(4.0, 2.0)
        .hidden()
        .when(within(LANES, Hover), Painted::shown)
}

/// Where a handle snaps to: both ends of the timeline and of every clip.
fn snap_edges() -> Vec<f32> {
    let mut edges = vec![0.0, TOTAL_TIME];
    for clip in TRACKS.iter().flat_map(|track| track.clips) {
        edges.extend([clip.start, clip.end]);
    }
    edges
}

/// How far along the timeline a time is, from 0 to 1.
fn share_of_total(time: f32) -> f32 {
    time / TOTAL_TIME
}

/// `1:05.5` for 65.5 seconds.
fn clock_time(time: f32) -> String {
    let minutes = (time / 60.0).floor();
    let seconds = time - minutes * 60.0;
    format!("{minutes}:{seconds:04.1}")
}

#[cfg(test)]
mod tests {
    use backspin::contract::view::{HandAt, Phase};
    use backspin::prelude::{Drag, Wheel};
    use backspin::test::TestApp;

    use crate::Workbench;

    #[test]
    fn trim_handles_snap_playhead_and_ctrl_wheel_zoom() {
        let mut app = TestApp::<Workbench>::new();
        let mut page = app.page("trim");
        assert!(page.sees("Window 0:10.0 – 0:44.0"));
        page.shot("trim");
        page.sized(380.0, 760.0).shot("trim-narrow");

        page.sized(1100.0, 760.0);
        // Drag trim start handle right by ~90px (~7.5s -> snaps to 18.0s clip boundary!).
        page.by_hand_at(
            "Trim start handle",
            Drag,
            HandAt { by: [90.0, 0.0], phase: Phase::End, ..HandAt::default() },
        );
        assert!(page.sees("Window 0:18.0 – 0:44.0"));

        // Drag playhead
        page.by_hand_at(
            "Playhead",
            Drag,
            HandAt { by: [120.0, 0.0], phase: Phase::End, ..HandAt::default() },
        );
        assert!(page.sees("Playhead 0:32.0"));

        // Zoom with Ctrl+wheel
        page.by_hand_at("Timeline", Wheel.ctrl(), HandAt { by: [0.0, 1.0], ..HandAt::default() });
        assert!(page.sees("1.2x") || page.sees("1.3x"));
    }
}
