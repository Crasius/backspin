use backspin::prelude::*;

use crate::Workbench;

const TOTAL_SECS: f64 = 60.0;

struct TrackDef {
    name: &'static str,
    color: Color,
    clips: &'static [(f64, f64, &'static str)],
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

fn snap_points() -> Vec<f64> {
    let mut pts = vec![0.0, TOTAL_SECS];
    for t in TRACKS {
        for &(s, e, _) in t.clips {
            pts.push(s);
            pts.push(e);
        }
    }
    pts
}

fn snap_time(raw: f64, enabled: bool) -> f64 {
    let clamped = raw.clamp(0.0, TOTAL_SECS);
    if !enabled {
        return clamped;
    }
    for pt in snap_points() {
        if (pt - clamped).abs() <= 1.5 {
            return pt;
        }
    }
    clamped
}

fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0);
    let mins = (s / 60.0).floor() as u32;
    let rem = s - f64::from(mins) * 60.0;
    format!("{mins}:{rem:04.1}")
}

impl Workbench {
    pub fn trim_page(&self) -> View {
        let start = self.trim_start.get();
        let end = self.trim_end.get();
        let playhead = self.trim_playhead.get();
        let zoom = self.trim_zoom.get();
        let snap = self.trim_snap.get();

        let timeline_w = (720.0 * zoom as f32).clamp(480.0, 2400.0);
        let to_x = |t: f64| (t / TOTAL_SECS) as f32;

        // Hover pointer over timeline for live time readout without roundtrip.
        let over = pointer("trim-lane").steps(61);
        let time_names: Vec<String> = (0..=60).map(|s| fmt_time(f64::from(s))).collect();

        // Ruler ticks
        let mut ruler_draw = Drawing::new(1.0, 24.0);
        for s in (0..=60).step_by(5) {
            let x = s as f32 / TOTAL_SECS as f32;
            let top = if s % 10 == 0 { 4.0 } else { 12.0 };
            ruler_draw = ruler_draw.line(vec![[x, top], [x, 24.0]], 1.0, Color::Line);
        }
        let ruler = stack((
            drawing(ruler_draw).spread_out().width(share(1.0)).height(24.0),
            row((0..=60)
                .step_by(15)
                .map(|s| small(fmt_time(f64::from(s))).muted().number())
                .collect::<Vec<_>>())
            .spread(Spread::Between)
            .width(share(1.0)),
        ))
        .height(24.0);

        // Multi-track clip lanes: render clip labels right inside the drawing at exact clip starts.
        let lanes: Vec<View> = TRACKS
            .iter()
            .map(|track| {
                let mut d =
                    Drawing::new(1.0, 36.0).rect([0.0, 0.0], [1.0, 36.0], 4.0, Color::GROUND);
                for &(cs, ce, name) in track.clips {
                    let x0 = to_x(cs);
                    let w = (to_x(ce) - x0).max(0.01);
                    d = d.rect([x0, 4.0], [w, 28.0], 4.0, track.color.faded(0.32)).text(
                        [x0 + 0.012, 11.0],
                        name,
                        12.0,
                        Color::Text,
                    );
                }
                drawing(d)
                    .spread_out()
                    .width(share(1.0))
                    .height(36.0)
                    .corners(Corners::Control)
                    .cuts()
            })
            .collect();

        let track_stack = column(lanes).gap(6.0).width(share(1.0));

        // Trim window shade & handles
        let start_s = to_x(start);
        let end_s = to_x(end);
        let left_dim = column(())
            .width(share(start_s))
            .height(share(1.0))
            .fill(Color::Rgba(0, 0, 0, 96))
            .at(0.0, 0.0);
        let right_dim = column(())
            .width(share((1.0 - end_s).max(0.0)))
            .height(share(1.0))
            .fill(Color::Rgba(0, 0, 0, 96))
            .at(1.0, 0.0);

        let handle = |name: &'static str, at: f32, handler: fn(&Workbench, HandAt)| {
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
        };
        let start_handle = handle("Trim start handle", start_s, Self::trim_drag_start);
        let end_handle = handle("Trim end handle", end_s, Self::trim_drag_end);

        // Playhead line + draggable cap
        let play_s = to_x(playhead);
        let playhead_bar = column((
            column(())
                .size(12.0)
                .corners(Corners::Round)
                .fill(Tone::Bad)
                .edge(1.5, Color::ON_PICTURE),
            column(()).width(2.0).grow().fill(Tone::Bad),
        ))
        .align(Align::Center)
        .height(share(1.0))
        .cursor(Cursor::SizeAcross)
        .named("Playhead")
        .at(play_s, 0.0)
        .by(0.5, 0.0)
        .on(Drag, Self::trim_drag_playhead);

        // Hover pointer hairline & live time pill
        let hover_rule = column(())
            .width(1.0)
            .height(share(1.0))
            .fill(Color::Text.faded(0.45))
            .at(over.x().over(0.0, 1.0), 0.0)
            .by(0.5, 0.0)
            .hidden()
            .when(within("trim-lane", Hover), Painted::shown);
        let hover_label = small(over.names(time_names))
            .number()
            .pad(Pads::of(6.0, 2.0))
            .corners(Corners::Control)
            .fill(Color::Surface)
            .edge(1.0, Color::EDGE)
            .at(over.x().over(0.0, 1.0), 0.0)
            .shift(4.0, 2.0)
            .hidden()
            .when(within("trim-lane", Hover), Painted::shown);

        let timeline_canvas = stack((
            track_stack,
            left_dim,
            right_dim,
            start_handle,
            end_handle,
            playhead_bar,
            hover_rule,
            hover_label,
        ))
        .height(120.0)
        .width(timeline_w)
        .group("trim-lane")
        .named("Timeline")
        .on(Wheel.ctrl(), Self::trim_wheel_zoom);

        let track_names = column((
            column(()).height(24.0),
            column(
                TRACKS
                    .iter()
                    .map(|t| {
                        row((
                            column(()).size(8.0).corners(Corners::Round).fill(t.color),
                            small(t.name).one_line(),
                        ))
                        .gap(6.0)
                        .align(Align::Center)
                        .height(36.0)
                    })
                    .collect::<Vec<_>>(),
            )
            .gap(6.0),
        ))
        .gap(6.0)
        .width(96.0);

        let scrollable_lanes =
            scroll(column((column(ruler).width(timeline_w), timeline_canvas)).gap(6.0))
                .scrolls(Scrolls::across())
                .grow();

        let toolbar = row((
            chip(format!("Window {} – {}", fmt_time(start), fmt_time(end)))
                .number()
                .tone(Tone::Accent),
            chip(format!("Length {}", fmt_time((end - start).max(0.0)))).number(),
            chip(format!("Playhead {}", fmt_time(playhead))).number(),
            spacer(),
            check("Snap to cuts", &self.trim_snap),
            row((
                button("")
                    .icon(Icon::MINUS)
                    .quiet()
                    .named("Zoom out")
                    .on_click(Self::trim_zoom_out),
                small(format!("{zoom:.1}x")).number().width(36.0),
                button("").icon(Icon::PLUS).quiet().named("Zoom in").on_click(Self::trim_zoom_in),
            ))
            .gap(Space::Tiny)
            .align(Align::Center),
        ))
        .gap(Space::Small)
        .when(narrow(620.0), Roomed::down);

        scroll(
            column((
                column((
                    title("Multi-Track Trim Plan"),
                    small("Drag trim handles (snapping to clip edges), scrub the playhead, hover for time, Ctrl+wheel to zoom.")
                        .muted(),
                ))
                .gap(2.0),
                toolbar,
                card(row((track_names, scrollable_lanes)).gap(Space::Medium).align(Align::Start)),
                small(if snap {
                    "Snapping active (within 1.5s of clip boundaries)."
                } else {
                    "Free trim mode (snapping off)."
                })
                .muted(),
            ))
            .gap(Space::Medium)
            .pad(Space::Large),
        )
    }

    fn trim_drag_start(&self, hand: HandAt) {
        let zoom = self.trim_zoom.get();
        let width = (720.0 * zoom).clamp(480.0, 2400.0);
        let delta_s = f64::from(hand.by[0]) / width * TOTAL_SECS;
        let end = self.trim_end.get();
        let raw = (self.trim_start.get() + delta_s).clamp(0.0, end - 2.0);
        let snapped = snap_time(raw, self.trim_snap.get()).min(end - 2.0);
        self.trim_start.set(snapped);
    }

    fn trim_drag_end(&self, hand: HandAt) {
        let zoom = self.trim_zoom.get();
        let width = (720.0 * zoom).clamp(480.0, 2400.0);
        let delta_s = f64::from(hand.by[0]) / width * TOTAL_SECS;
        let start = self.trim_start.get();
        let raw = (self.trim_end.get() + delta_s).clamp(start + 2.0, TOTAL_SECS);
        let snapped = snap_time(raw, self.trim_snap.get()).max(start + 2.0);
        self.trim_end.set(snapped);
    }

    fn trim_drag_playhead(&self, hand: HandAt) {
        let zoom = self.trim_zoom.get();
        let width = (720.0 * zoom).clamp(480.0, 2400.0);
        let delta_s = f64::from(hand.by[0]) / width * TOTAL_SECS;
        self.trim_playhead.update(|p| *p = (*p + delta_s).clamp(0.0, TOTAL_SECS));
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
