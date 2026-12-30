//! Two frames of one scene, under a divider to drag or side by side.
//! Shows the kit's `compare`, `segments`, and `Wheel.ctrl()` to zoom both.

use backspin::prelude::*;

use crate::page_intro;

const ZOOM_STEP: f32 = 0.25;
const LEAST_ZOOM: f32 = 1.0;
const MOST_ZOOM: f32 = 3.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    Original,
    Encoded,
}

struct SceneColors {
    sky: Color,
    hill: Color,
    accent: Color,
    grid: Color,
}

impl Frame {
    const fn name(self) -> &'static str {
        match self {
            Self::Original => "Original · Raw",
            Self::Encoded => "Encoded · 8 Mbps",
        }
    }

    const fn colors(self) -> SceneColors {
        match self {
            Self::Original => SceneColors {
                sky: Color::Rgba(20, 32, 54, 255),
                hill: Color::Rgba(38, 66, 92, 255),
                accent: Color::Rgba(76, 175, 255, 255),
                grid: Color::Rgba(255, 255, 255, 52),
            },
            Self::Encoded => SceneColors {
                sky: Color::Rgba(34, 48, 72, 255),
                hill: Color::Rgba(52, 74, 96, 255),
                accent: Color::Rgba(235, 160, 74, 255),
                grid: Color::Rgba(255, 255, 255, 24),
            },
        }
    }
}

/// The same frame from two exports.
#[component]
pub struct FrameCompare {
    mode: State<usize>,
    #[default(1.0)]
    zoom: State<f32>,
}

impl Component for FrameCompare {
    fn view(&self) -> View {
        let intro = page_intro(
            "Frame Comparison",
            "Drag the divider or compare side by side. Ctrl+wheel zooms both frames together.",
        );
        let zoom = self.zoom.get();
        let is_wipe = self.mode.get() == 0;
        let frames = if is_wipe { frames_under_divider(zoom) } else { frames_side_by_side(zoom) };
        let frames = column(frames).on(Wheel.ctrl(), Self::zoom_frames_by_wheel);
        scroll(column((intro, self.toolbar(), frames)).gap(Space::Medium).pad(Space::Large))
    }
}

impl FrameCompare {
    fn toolbar(&self) -> View {
        let zoom_percent = format!("{:.0}%", self.zoom.get() * 100.0);
        let zoom_out =
            button("").icon(Icon::MINUS).quiet().named("Zoom out").on_click(Self::zoom_frames_out);
        let zoom_in =
            button("").icon(Icon::PLUS).quiet().named("Zoom in").on_click(Self::zoom_frames_in);
        let zoom_controls = row((
            zoom_out,
            small(zoom_percent).number().width(44.0),
            zoom_in,
            button("Reset").quiet().on_click(Self::reset_frame_zoom),
        ))
        .gap(Space::Tiny)
        .align(Align::Center);
        row((segments(["Wipe", "Side by side"], &self.mode), spacer(), zoom_controls))
            .gap(Space::Small)
            .when(narrow(520.0), Roomed::down)
    }

    fn zoom_frames_in(&self) {
        self.change_frame_zoom(ZOOM_STEP);
    }

    fn zoom_frames_out(&self) {
        self.change_frame_zoom(-ZOOM_STEP);
    }

    fn reset_frame_zoom(&self) {
        self.zoom.set(1.0);
    }

    fn zoom_frames_by_wheel(&self, hand: HandAt) {
        let [_, notches_down] = hand.by;
        self.change_frame_zoom(if notches_down < 0.0 { -ZOOM_STEP } else { ZOOM_STEP });
    }

    fn change_frame_zoom(&self, change: f32) {
        self.zoom.update(|zoom| *zoom = (*zoom + change).clamp(LEAST_ZOOM, MOST_ZOOM));
    }
}

fn frames_under_divider(zoom: f32) -> View {
    let wipe = kit::compare(
        "Before and after",
        zoomed_scene(Frame::Original, zoom),
        zoomed_scene(Frame::Encoded, zoom),
    );
    framed((
        wipe.width(share(1.0)).height(share(1.0)),
        frame_badge(Frame::Original).at(0.0, 0.0).shift(12.0, 12.0),
        frame_badge(Frame::Encoded).at(1.0, 0.0).shift(-12.0, 12.0),
    ))
}

fn frames_side_by_side(zoom: f32) -> View {
    let frames = [Frame::Original, Frame::Encoded].map(|frame| {
        let badge = frame_badge(frame).at(0.0, 0.0).shift(12.0, 12.0);
        framed((zoomed_scene(frame, zoom), badge)).grow()
    });
    column(frames).gap(Space::Medium).when(wide(640.0), Roomed::across)
}

/// The surface the frames stand on, as wide as there is room.
fn framed(layers: impl Children) -> View {
    stack(layers).ratio(16.0 / 9.0).corners(Corners::Card).edge(1.0, Color::Line).cuts()
}

fn frame_badge(frame: Frame) -> View {
    small(frame.name())
        .ink(Color::ON_PICTURE)
        .pad(Pads::of(10.0, 4.0))
        .corners(Corners::Round)
        .fill(Color::Rgba(10, 12, 18, 195))
}

fn zoomed_scene(frame: Frame, zoom: f32) -> View {
    let scene = drawing(scene(frame)).spread_out().width(share(1.0)).height(share(1.0));
    stack(scene.scale(zoom)).width(share(1.0)).height(share(1.0)).cuts()
}

/// A landscape drawn in place of a frame of a game.
fn scene(frame: Frame) -> Drawing {
    let colors = frame.colors();
    let hill = vec![
        [0.0, 270.0],
        [0.0, 180.0],
        [150.0, 120.0],
        [310.0, 165.0],
        [480.0, 95.0],
        [480.0, 270.0],
    ];
    let mut scene = Drawing::new(480.0, 270.0)
        .rect([0.0, 0.0], [480.0, 270.0], 0.0, colors.sky)
        .shape(Shape::Polygon { points: hill, fill: colors.hill })
        .circle([356.0, 72.0], 26.0, colors.accent.faded(0.85))
        .rect([42.0, 176.0], [126.0, 56.0], 8.0, Color::Rgba(12, 16, 24, 190))
        .rect([54.0, 190.0], [74.0, 8.0], 4.0, colors.accent)
        .rect([54.0, 206.0], [96.0, 6.0], 3.0, Color::Rgba(255, 255, 255, 160))
        .rect([340.0, 196.0], [108.0, 36.0], 6.0, Color::Rgba(12, 16, 24, 190));
    for grid_line in 1..6_u8 {
        let left = f32::from(grid_line) * 80.0;
        scene = scene.line(vec![[left, 0.0], [left, 270.0]], 1.0, colors.grid);
    }
    if frame == Frame::Encoded {
        // Two faint blocks, as an encoder leaves them, tell the encoded frame apart.
        scene = scene.rect([180.0, 72.0], [48.0, 32.0], 0.0, Color::Rgba(255, 255, 255, 14)).rect(
            [228.0, 104.0],
            [48.0, 32.0],
            0.0,
            Color::Rgba(0, 0, 0, 22),
        );
    }
    scene
}

#[cfg(test)]
mod tests {
    use backspin::contract::view::{HandAt, Value};
    use backspin::prelude::Wheel;
    use backspin::test::TestApp;

    use crate::Workbench;

    #[test]
    fn compare_wipe_side_by_side_and_zoom() {
        let mut app = TestApp::<Workbench>::new();
        let mut page = app.page("compare");
        assert!(page.sees("Original · Raw"));
        assert!(page.sees("Encoded · 8 Mbps"));
        page.shot("compare-wipe");

        page.turns("Before and after", 72.0);
        page.click("Zoom in");
        assert!(page.sees("125%"));

        page.by_hand_at(
            "Original · Raw",
            Wheel.ctrl(),
            HandAt { by: [0.0, 1.0], ..HandAt::default() },
        );
        assert!(page.sees("150%"));

        page.set("Wipe", Value::Index(1));
        page.shot("compare-side");
        page.sized(380.0, 760.0).shot("compare-narrow");
    }
}
