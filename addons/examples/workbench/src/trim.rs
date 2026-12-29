//! A cut of several tracks: handles that snap to the clips, a playhead and a zoom.
//! Shows `drawing` for lanes, `Drag`, `pointer` for the time under it and `scroll` across.

use backspin::prelude::*;

use crate::Workbench;

const TOTAL_SECS: f32 = 60.0;

struct TrackDef {
    name: &'static str,
    color: Color,
    clips: &'static [(f32, f32, &'static str)],
}

const TRACKS: &[TrackDef] = &[
    TrackDef {
        name: "Video",
        color: Color::Tone(Tone::Accent),
        clips: &[(2.0, 18.0, "Intro"), (18.0, 44.0, "Site Execute"), (44.0, 58.0, "Clutch")],
    },
    TrackDef {
        name: "Game audio",
        color: Color::Tone(Tone::Good),
        clips: &[(0.0, 30.0, "Match SFX"), (30.0, 58.0, "Overtime SFX")],
    },
    TrackDef {
        name: "Voice",
        color: Color::Tone(Tone::Warning),
        clips: &[(6.0, 16.0, "Callouts"), (22.0, 40.0, "Comms"), (46.0, 56.0, "Reaction")],
    },
];

fn snap_points() -> Vec<f32> {
    let mut points = vec![0.0, TOTAL_SECS];
    for track in TRACKS {
        for &(start, end, _) in track.clips {
            points.push(start);
            points.push(end);
        }
    }
    points
}

fn snap_time(raw: f32, enabled: bool) -> f32 {
    let clamped = raw.clamp(0.0, TOTAL_SECS);
    if !enabled {
        return clamped;
    }
    for point in snap_points() {
        if (point - clamped).abs() <= 1.5 {
            return point;
        }
    }
    clamped
}

fn fmt_time(secs: f32) -> String {
    let secs = secs.max(0.0);
    let minutes = (secs / 60.0).floor();
    let rest = secs - minutes * 60.0;
    format!("{minutes}:{rest:04.1}")
}

/// Where a time stands, in shares of the way.
fn share_of(secs: f32) -> f32 {
    secs / TOTAL_SECS
}

/// How wide the timeline is at a zoom, in points.
fn timeline_width(zoom: f32) -> f32 {
    (720.0 * zoom).clamp(480.0, 2400.0)
}

/// The marks every five seconds and a time every fifteen.
fn ruler() -> View {
    let mut marks = Drawing::new(1.0, 24.0);
    for secs in (0..=60_u8).step_by(5) {
        let x = share_of(f32::from(secs));
        let top = if secs % 10 == 0 { 4.0 } else { 12.0 };
        marks = marks.line(vec![[x, top], [x, 24.0]], 1.0, Color::Line);
    }
    let times = (0..=60_u8)
        .step_by(15)
        .map(|secs| small(fmt_time(f32::from(secs))).muted().number())
        .collect::<Vec<_>>();
    stack((
        drawing(marks).spread_out().width(share(1.0)).height(24.0),
        row(times).spread(Spread::Between).width(share(1.0)),
    ))
    .height(24.0)
}

/// One track, its clips and their names drawn where they start.
fn lane(track: &TrackDef) -> View {
    let mut clips = Drawing::new(1.0, 36.0).rect([0.0, 0.0], [1.0, 36.0], 4.0, Color::GROUND);
    for &(start, end, name) in track.clips {
        let left = share_of(start);
        let width = (share_of(end) - left).max(0.01);
        clips = clips.rect([left, 4.0], [width, 28.0], 4.0, track.color.faded(0.32)).text(
            [left + 0.012, 11.0],
            name,
            12.0,
            Color::Text,
        );
    }
    drawing(clips).spread_out().width(share(1.0)).height(36.0).corners(Corners::Control).cuts()
}

/// The shade over what is cut away, on the side `at` 0 or 1.
fn cut_away(width: f32, at: f32) -> View {
    column(()).width(share(width)).height(share(1.0)).fill(Color::Rgba(0, 0, 0, 96)).at(at, 0.0)
}

fn handle(name: &'static str, at: f32, handler: fn(&Workbench, HandAt)) -> View {
    column(())
        .width(7.0)
        .height(share(1.0))
        .corners(3.0)
        .fill(Tone::Accent)
        .edge(1.0, Color::ON_ACCENT)
        .cursor(Cursor::SizeAcross)
        .named(name)
        .at(at, 0.0)
        .by(0.5, 0.0)
        .on(Drag, handler)
}

/// Each track's colour and name, beside its lane.
fn track_names() -> View {
    let names = TRACKS
        .iter()
        .map(|track| {
            row((
                column(()).size(8.0).corners(Corners::Round).fill(track.color),
                small(track.name).one_line(),
            ))
            .gap(6.0)
            .align(Align::Center)
            .height(36.0)
        })
        .collect::<Vec<_>>();
    column((column(()).height(24.0), column(names).gap(6.0))).gap(6.0).width(96.0)
}

/// The hairline under the pointer and the time there.
fn hover_marks() -> (View, View) {
    let over = pointer("trim-lane").steps(61);
    let times: Vec<String> = (0..=60_u8).map(|secs| fmt_time(f32::from(secs))).collect();
    let rule = column(())
        .width(1.0)
        .height(share(1.0))
        .fill(Color::Text.faded(0.45))
        .at(over.x().over(0.0, 1.0), 0.0)
        .by(0.5, 0.0)
        .hidden()
        .when(within("trim-lane", Hover), Painted::shown);
    let time = small(over.names(times))
        .number()
        .pad(Pads::of(6.0, 2.0))
        .corners(Corners::Control)
        .fill(Color::Surface)
        .edge(1.0, Color::EDGE)
        .at(over.x().over(0.0, 1.0), 0.0)
        .shift(4.0, 2.0)
        .hidden()
        .when(within("trim-lane", Hover), Painted::shown);
    (rule, time)
}

impl Workbench {
    pub fn trim_page(&self) -> View {
        let zoom = self.trim_zoom.get();
        let lanes =
            scroll(column((column(ruler()).width(timeline_width(zoom)), self.timeline())).gap(6.0))
                .scrolls(Scrolls::across())
                .grow();
        let hint = small(if self.trim_snap.get() {
            "Snapping active (within 1.5s of clip boundaries)."
        } else {
            "Free trim mode (snapping off)."
        })
        .muted();
        let intro = column((
            title("Multi-Track Trim Plan"),
            small("Drag trim handles (snapping to clip edges), scrub the playhead, hover for time, Ctrl+wheel to zoom.")
                .muted(),
        ))
        .gap(2.0);
        scroll(
            column((
                intro,
                self.trim_toolbar(),
                card(row((track_names(), lanes)).gap(Space::Medium).align(Align::Start)),
                hint,
            ))
            .gap(Space::Medium)
            .pad(Space::Large),
        )
    }

    /// The lanes with the trim window, the playhead and the pointer over them.
    fn timeline(&self) -> View {
        let start = share_of(self.trim_start.get());
        let end = share_of(self.trim_end.get());
        let lanes: Vec<View> = TRACKS.iter().map(lane).collect();
        let (rule, time) = hover_marks();
        stack((
            column(lanes).gap(6.0).width(share(1.0)),
            cut_away(start, 0.0),
            cut_away((1.0 - end).max(0.0), 1.0),
            handle("Trim start handle", start, Self::trim_drag_start),
            handle("Trim end handle", end, Self::trim_drag_end),
            self.playhead(),
            rule,
            time,
        ))
        .height(120.0)
        .width(timeline_width(self.trim_zoom.get()))
        .group("trim-lane")
        .named("Timeline")
        .on(Wheel.ctrl(), Self::trim_wheel_zoom)
    }

    /// The line at the time that plays, with a cap to drag it by.
    fn playhead(&self) -> View {
        let cap = column(())
            .size(12.0)
            .corners(Corners::Round)
            .fill(Tone::Bad)
            .edge(1.5, Color::ON_PICTURE);
        column((cap, column(()).width(2.0).grow().fill(Tone::Bad)))
            .align(Align::Center)
            .height(share(1.0))
            .cursor(Cursor::SizeAcross)
            .named("Playhead")
            .at(share_of(self.trim_playhead.get()), 0.0)
            .by(0.5, 0.0)
            .on(Drag, Self::trim_drag_playhead)
    }

    fn trim_toolbar(&self) -> View {
        let start = self.trim_start.get();
        let end = self.trim_end.get();
        let zoom = self.trim_zoom.get();
        let zoom_row = row((
            button("").icon(Icon::MINUS).quiet().named("Zoom out").on_click(Self::trim_zoom_out),
            small(format!("{zoom:.1}x")).number().width(36.0),
            button("").icon(Icon::PLUS).quiet().named("Zoom in").on_click(Self::trim_zoom_in),
        ))
        .gap(Space::Tiny)
        .align(Align::Center);
        row((
            chip(format!("Window {} – {}", fmt_time(start), fmt_time(end)))
                .number()
                .tone(Tone::Accent),
            chip(format!("Length {}", fmt_time((end - start).max(0.0)))).number(),
            chip(format!("Playhead {}", fmt_time(self.trim_playhead.get()))).number(),
            spacer(),
            check("Snap to cuts", &self.trim_snap),
            zoom_row,
        ))
        .gap(Space::Small)
        .when(narrow(620.0), Roomed::down)
    }

    /// The seconds a drag went, on a timeline as wide as it is now.
    fn dragged_secs(&self, hand: &HandAt) -> f32 {
        hand.by[0] / timeline_width(self.trim_zoom.get()) * TOTAL_SECS
    }

    fn trim_drag_start(&self, hand: HandAt) {
        let end = self.trim_end.get();
        let raw = (self.trim_start.get() + self.dragged_secs(&hand)).clamp(0.0, end - 2.0);
        let snapped = snap_time(raw, self.trim_snap.get()).min(end - 2.0);
        self.trim_start.set(snapped);
    }

    fn trim_drag_end(&self, hand: HandAt) {
        let start = self.trim_start.get();
        let raw = (self.trim_end.get() + self.dragged_secs(&hand)).clamp(start + 2.0, TOTAL_SECS);
        let snapped = snap_time(raw, self.trim_snap.get()).max(start + 2.0);
        self.trim_end.set(snapped);
    }

    fn trim_drag_playhead(&self, hand: HandAt) {
        let by = self.dragged_secs(&hand);
        self.trim_playhead.update(|p| *p = (*p + by).clamp(0.0, TOTAL_SECS));
    }

    fn trim_wheel_zoom(&self, hand: HandAt) {
        let delta = if hand.by[1] < 0.0 { -0.25 } else { 0.25 };
        self.trim_zoom.update(|z| *z = (*z + delta).clamp(0.5, 3.0));
    }

    fn trim_zoom_in(&self) {
        self.trim_zoom.update(|z| *z = (*z + 0.25).min(3.0));
    }

    fn trim_zoom_out(&self) {
        self.trim_zoom.update(|z| *z = (*z - 0.25).max(0.5));
    }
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
