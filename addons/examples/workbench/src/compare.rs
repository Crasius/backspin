//! Two frames of one scene, under a divider to drag or side by side.
//! Shows the kit's `compare`, `segments`, and `Wheel.ctrl()` to zoom both.

use backspin::prelude::*;

use crate::Workbench;

fn scene_drawing(is_encoded: bool) -> View {
    let sky = if is_encoded { Color::Rgba(34, 48, 72, 255) } else { Color::Rgba(20, 32, 54, 255) };
    let hill = if is_encoded { Color::Rgba(52, 74, 96, 255) } else { Color::Rgba(38, 66, 92, 255) };
    let accent =
        if is_encoded { Color::Rgba(235, 160, 74, 255) } else { Color::Rgba(76, 175, 255, 255) };
    let grid_color =
        if is_encoded { Color::Rgba(255, 255, 255, 24) } else { Color::Rgba(255, 255, 255, 52) };

    let mut scene = Drawing::new(480.0, 270.0)
        .rect([0.0, 0.0], [480.0, 270.0], 0.0, sky)
        .shape(Shape::Polygon {
            points: vec![
                [0.0, 270.0],
                [0.0, 180.0],
                [150.0, 120.0],
                [310.0, 165.0],
                [480.0, 95.0],
                [480.0, 270.0],
            ],
            fill: hill,
        })
        .circle([356.0, 72.0], 26.0, accent.faded(0.85))
        .rect([42.0, 176.0], [126.0, 56.0], 8.0, Color::Rgba(12, 16, 24, 190))
        .rect([54.0, 190.0], [74.0, 8.0], 4.0, accent)
        .rect([54.0, 206.0], [96.0, 6.0], 3.0, Color::Rgba(255, 255, 255, 160))
        .rect([340.0, 196.0], [108.0, 36.0], 6.0, Color::Rgba(12, 16, 24, 190));

    for column in 1..6_u8 {
        let x = f32::from(column) * 80.0;
        scene = scene.line(vec![[x, 0.0], [x, 270.0]], 1.0, grid_color);
    }
    if is_encoded {
        // Subtle macroblock bands to visually distinguish the compressed frame.
        scene = scene.rect([180.0, 72.0], [48.0, 32.0], 0.0, Color::Rgba(255, 255, 255, 14)).rect(
            [228.0, 104.0],
            [48.0, 32.0],
            0.0,
            Color::Rgba(0, 0, 0, 22),
        );
    }
    drawing(scene).spread_out().width(share(1.0)).height(share(1.0))
}

fn corner_badge(name: &str, right: bool) -> View {
    let pill = small(name)
        .ink(Color::ON_PICTURE)
        .pad(Pads::of(10.0, 4.0))
        .corners(Corners::Round)
        .fill(Color::Rgba(10, 12, 18, 195));
    if right { pill.at(1.0, 0.0).shift(-12.0, 12.0) } else { pill.at(0.0, 0.0).shift(12.0, 12.0) }
}

impl Workbench {
    pub fn compare_page(&self) -> View {
        let mode = self.compare_mode.get();
        let zoom = self.compare_zoom.get();

        let framed = |is_encoded: bool| {
            stack(scene_drawing(is_encoded).scale(zoom)).width(share(1.0)).height(share(1.0)).cuts()
        };

        let stage = if mode == 0 {
            let wipe = kit::compare("Before and after", framed(false), framed(true));
            stack((
                wipe.width(share(1.0)).height(share(1.0)),
                corner_badge("Original · Raw", false),
                corner_badge("Encoded · 8 Mbps", true),
            ))
            .ratio(16.0 / 9.0)
            .corners(Corners::Card)
            .edge(1.0, Color::Line)
            .cuts()
        } else {
            let pane = |name: &str, is_encoded: bool| {
                stack((framed(is_encoded), corner_badge(name, false)))
                    .ratio(16.0 / 9.0)
                    .corners(Corners::Card)
                    .edge(1.0, Color::Line)
                    .cuts()
                    .grow()
            };
            column((pane("Original · Raw", false), pane("Encoded · 8 Mbps", true)))
                .gap(Space::Medium)
                .when(wide(640.0), Roomed::across)
        };

        let stage = column(stage).on(Wheel.ctrl(), Self::compare_wheel_zoom);

        let toolbar = row((
            segments(["Wipe", "Side by side"], &self.compare_mode),
            spacer(),
            row((
                button("")
                    .icon(Icon::MINUS)
                    .quiet()
                    .named("Zoom out")
                    .on_click(Self::compare_zoom_out),
                small(format!("{:.0}%", zoom * 100.0)).number().width(44.0),
                button("")
                    .icon(Icon::PLUS)
                    .quiet()
                    .named("Zoom in")
                    .on_click(Self::compare_zoom_in),
                button("Reset").quiet().on_click(Self::compare_zoom_reset),
            ))
            .gap(Space::Tiny)
            .align(Align::Center),
        ))
        .gap(Space::Small)
        .when(narrow(520.0), Roomed::down);

        scroll(
            column((
                column((
                    title("Frame Comparison"),
                    small("Drag the divider or compare side by side. Ctrl+wheel zooms both frames together.")
                        .muted(),
                ))
                .gap(2.0),
                toolbar,
                stage,
            ))
            .gap(Space::Medium)
            .pad(Space::Large),
        )
    }

    fn compare_zoom_in(&self) {
        self.compare_zoom.update(|z| *z = (*z + 0.25).min(3.0));
    }

    fn compare_zoom_out(&self) {
        self.compare_zoom.update(|z| *z = (*z - 0.25).max(1.0));
    }

    fn compare_zoom_reset(&self) {
        self.compare_zoom.set(1.0);
    }

    fn compare_wheel_zoom(&self, hand: HandAt) {
        let delta = if hand.by[1] < 0.0 { -0.25 } else { 0.25 };
        self.compare_zoom.update(|z| *z = (*z + delta).clamp(1.0, 3.0));
    }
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
