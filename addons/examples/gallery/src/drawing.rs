//! Drawings of your own: shapes, lines, and areas a hand finds.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(drawing, "Drawing"),
    specimen!(spread_out, "As wide as its room"),
    specimen!(line, "Line").of("Drawing::line"),
    specimen!(rect, "Rectangle").of("Drawing::rect"),
    specimen!(circle, "Circle").of("Drawing::circle"),
    specimen!(words, "Words").of("Drawing::text"),
    specimen!(shade, "Shade").of("Drawing::shade"),
    specimen!(trail, "Trail").of("Shape::Trail"),
    specimen!(ink_line, "Ink").of("Shape::Ink"),
    specimen!(polygon, "Polygon").of("Shape::Polygon"),
    specimen!(outlined, "With a line around it").of("Shape::Rect"),
    specimen!(dashed, "Dashed circle").of("Shape::Circle"),
    specimen!(glow, "Glow").of("Shape::Glow"),
    specimen!(cut, "Cut").of("Shape::Cut"),
    specimen!(word, "Word on a key").of("Shape::Word"),
    specimen!(anchor, "Where words stand").of("Shape::Text"),
    specimen!(icon_in, "Icon").of("Shape::Icon"),
    specimen!(picture_in, "Picture").of("Shape::Picture"),
    specimen!(area, "Area"),
    specimen!(area_forms, "Forms of an area").of("Area"),
    specimen!(path, "Path").of("path"),
    specimen!(path_curves, "Curves").of("path"),
    specimen!(trim, "Part of a line").of("trim"),
    specimen!(dashes, "Dashes").of("dashes"),
    specimen!(around, "Turns around a point").of("around"),
    specimen!(area_in_area, "Areas in an area").of("Area::area"),
];

/// Shapes.
impl Gallery {
    fn drawing(&self) -> View {
        let ground = Drawing::new(200.0, 80.0).rect([0.0, 0.0], [200.0, 80.0], 8.0, Color::Surface);
        let score = vec![[16.0, 60.0], [60.0, 44.0], [100.0, 50.0], [150.0, 24.0], [184.0, 16.0]];
        drawing(ground.line(score, 2.0, Tone::Accent).circle([184.0, 16.0], 4.0, Tone::Accent))
    }

    fn spread_out(&self) -> View {
        let score = vec![[0.0, 1.0], [0.3, 0.6], [0.5, 0.7], [0.8, 0.2], [1.0, 0.0]];
        drawing(Drawing::new(1.0, 1.0).line(score, 2.0, Tone::Accent)).spread_out().height(60.0)
    }

    fn line(&self) -> View {
        let turns = vec![[4.0, 36.0], [60.0, 8.0], [116.0, 36.0], [172.0, 8.0]];
        drawing(Drawing::new(176.0, 44.0).line(turns, 3.0, Tone::Good))
    }

    fn rect(&self) -> View {
        drawing(Drawing::new(120.0, 48.0).rect([0.0, 0.0], [120.0, 48.0], 8.0, Tone::Accent))
    }

    fn circle(&self) -> View {
        drawing(Drawing::new(64.0, 64.0).circle([32.0, 32.0], 30.0, Tone::Warning))
    }

    /// Words that begin at a point: where, what, how large, in which colour.
    fn words(&self) -> View {
        drawing(Drawing::new(160.0, 32.0).text([0.0, 0.0], "Site A", 24.0, Color::Text))
    }

    fn shade(&self) -> View {
        let (at, size) = ([0.0, 0.0], [240.0, 135.0]);
        let picture = asset("pictures/dusk.png");
        let harbor = Shape::Picture { at, size, picture, round: 0.0 };
        let shaded =
            Drawing::new(240.0, 135.0).shape(harbor).shade([0.0, 65.0], [240.0, 70.0], 0.0, 0.8);
        drawing(shaded.text([12.0, 106.0], "Harbor", 18.0, Color::ON_PICTURE))
    }

    fn trail(&self) -> View {
        let points = vec![[4.0, 50.0], [50.0, 16.0], [96.0, 30.0], [150.0, 8.0], [196.0, 26.0]];
        let (width, color) = (6.0, Tone::Accent.into());
        let trail = Shape::Trail { points, width, color, from: 0.0, to: 1.0 };
        drawing(Drawing::new(200.0, 60.0).shape(trail))
    }

    fn ink_line(&self) -> View {
        let dot = |step: u8| {
            let along = f32::from(step) / 60.0;
            let at = [6.0 + along * 188.0, 32.0 + 22.0 * (along * 9.0).sin()];
            Dot { at, width: 2.0 + 8.0 * along, color: [90, 140, 255, 255] }
        };
        let points = (0..=60).map(dot).collect();
        drawing(Drawing::new(200.0, 64.0).shape(Shape::Ink { points }))
    }

    fn polygon(&self) -> View {
        let points = vec![[40.0, 4.0], [76.0, 68.0], [4.0, 68.0]];
        drawing(Drawing::new(80.0, 72.0).shape(Shape::Polygon { points, fill: Tone::Bad.into() }))
    }

    fn outlined(&self) -> View {
        let line = Some(Stroke { width: 2.0, color: Tone::Accent.into() });
        let (at, size, fill) = ([2.0, 2.0], [116.0, 44.0], Some(Color::Surface));
        drawing(Drawing::new(120.0, 48.0).shape(Shape::Rect { at, size, round: 8.0, fill, line }))
    }

    fn dashed(&self) -> View {
        let line = Some(Stroke { width: 2.0, color: Tone::Accent.into() });
        let (at, radius) = ([32.0, 32.0], 28.0);
        let circle = Shape::Circle { at, radius, fill: None, line, dashes: 12 };
        drawing(Drawing::new(64.0, 64.0).shape(circle))
    }

    fn glow(&self) -> View {
        let (at, size, color) = ([24.0, 24.0], [96.0, 48.0], Tone::Accent.into());
        let glow = Shape::Glow { at, size, round: 8.0, reach: 20.0, color };
        drawing(Drawing::new(144.0, 96.0).shape(glow).rect(at, size, 8.0, Color::Surface))
    }

    fn cut(&self) -> View {
        let full = Drawing::new(48.0, 48.0).circle([24.0, 24.0], 24.0, Tone::Accent);
        let half = Shape::Cut { at: [0.0, 20.0], size: [48.0, 28.0], shapes: full.shapes };
        drawing(Drawing::new(48.0, 48.0).circle([24.0, 24.0], 24.0, Color::Line).shape(half))
    }

    fn word(&self) -> View {
        let key = Shape::Word {
            center: [24.0, 24.0],
            text: "Shift".into(),
            size: 18.0,
            most: 36.0,
            color: Color::Text,
            face: Face::Narrow,
            is_bold: true,
            is_number: false,
        };
        let ground = Drawing::new(48.0, 48.0).rect([0.0, 0.0], [48.0, 48.0], 8.0, Color::CONTROL);
        drawing(ground.shape(key))
    }

    fn anchor(&self) -> View {
        let score = |align: Anchor, top: f32| Shape::Text {
            at: [100.0, top],
            text: "13 : 11".into(),
            size: 14.0,
            color: Color::Text,
            align,
        };
        let middle = vec![[100.0, 0.0], [100.0, 72.0]];
        drawing(
            Drawing::new(200.0, 72.0)
                .line(middle, 1.0, Tone::Accent)
                .shape(score(Anchor::LeftTop, 2.0))
                .shape(score(Anchor::CenterTop, 26.0))
                .shape(score(Anchor::RightTop, 50.0)),
        )
    }

    fn icon_in(&self) -> View {
        let (at, size, color) = ([24.0, 24.0], 40.0, Tone::Warning.into());
        drawing(Drawing::new(48.0, 48.0).shape(Shape::Icon { at, size, icon: Icon::TROPHY, color }))
    }

    fn picture_in(&self) -> View {
        let (at, size) = ([0.0, 0.0], [160.0, 90.0]);
        let picture = asset("pictures/dawn.png");
        drawing(Drawing::new(160.0, 90.0).shape(Shape::Picture { at, size, picture, round: 12.0 }))
    }
}

/// Areas and lines.
impl Gallery {
    fn area(&self) -> View {
        let site = Color::Tone(Tone::Accent);
        drawing(Drawing::new(200.0, 110.0)).area("a", |area| {
            area.polygon([[20.0, 20.0], [150.0, 8.0], [180.0, 70.0], [60.0, 100.0]])
                .fill(site.faded(0.2))
                .edge(1.0, site)
                .when(Hover, |look| look.fill(site.faded(0.5)))
                .named("Site A, 14 kills")
                .on_click(Self::save)
        })
    }

    fn area_forms(&self) -> View {
        let half = Color::Tone(Tone::Accent).faded(0.4);
        drawing(Drawing::new(300.0, 80.0))
            .area("rect", |area| area.rect([4.0, 10.0], [80.0, 60.0]).corners(8.0).fill(half))
            .area("circle", |area| area.circle([150.0, 40.0], 34.0).fill(half))
            .area("ring", |area| area.ring([250.0, 40.0], (20.0, 34.0), (0.0, 250.0)).fill(half))
    }

    fn path(&self) -> View {
        let house = path([4.0, 60.0]).line([4.0, 28.0]).line([40.0, 4.0]).line([76.0, 28.0]);
        drawing(Drawing::new(80.0, 64.0)).area("house", |area| {
            area.path(house.line([76.0, 60.0]).close()).edge(2.0, Tone::Accent)
        })
    }

    fn path_curves(&self) -> View {
        let throw = path([6.0, 74.0]).bend([100.0, -50.0], [194.0, 74.0]);
        let run = path([6.0, 74.0]).curve([70.0, 74.0], [130.0, 20.0], [194.0, 20.0]);
        drawing(Drawing::new(200.0, 80.0))
            .area("throw", |area| area.path(throw).edge(2.0, Tone::Warning))
            .area("run", |area| area.path(run).edge(2.0, Tone::Good))
    }

    fn trim(&self) -> View {
        let circle = |area: Area| area.ring([40.0, 40.0], (34.0, 34.0), (0.0, 360.0));
        drawing(Drawing::new(80.0, 80.0))
            .area("all", |area| circle(area).edge(6.0, Color::Line))
            .area("done", |area| circle(area).edge(6.0, Tone::Accent).trim(0.0, 0.72).round_ends())
    }

    fn dashes(&self) -> View {
        let way = path([6.0, 50.0]).bend([100.0, -30.0], [194.0, 50.0]);
        drawing(Drawing::new(200.0, 56.0))
            .area("way", |area| area.path(way).edge(2.0, Color::Text).dashes(8.0, 6.0))
    }

    fn around(&self) -> View {
        let center = [40.0, 40.0];
        let hand = |area: Area| area.path(path(center).line([40.0, 12.0])).around(center);
        drawing(Drawing::new(80.0, 80.0).circle(center, 36.0, Color::Surface))
            .area("hour", |area| hand(area).edge(4.0, Color::Text).turn(300.0))
            .area("minute", |area| hand(area).edge(2.0, Tone::Accent).turn(60.0))
    }

    fn area_in_area(&self) -> View {
        let room =
            |area: Area, at: [f32; 2], size: [f32; 2]| area.rect(at, size).edge(1.0, Color::Text);
        drawing(Drawing::new(200.0, 100.0)).area("house", |area| {
            room(area, [10.0, 10.0], [180.0, 80.0])
                .fill(Color::Surface)
                .area("hall", |area| room(area, [10.0, 10.0], [70.0, 80.0]))
                .area("yard", |area| room(area, [80.0, 50.0], [110.0, 40.0]))
                .turn(-4.0)
        })
    }
}
