//! What a frame of a view costs: `cargo test -p ui-view --release -- --ignored --nocapture cost`.

use std::io::Write;

use backspin::prelude::*;
use backspin::test::TestApp;
use backspin_contract::place::Place;
use backspin_contract::view::{Kind, Node, TextStyle, Tone};
use bsp_model::settings::Theme;
use egui::vec2;

use crate::tests::bench::{Bench, node, text};
use crate::tests::gallery;
use crate::tests::match_row;

const FRAMES: usize = 400;

struct Curve {
    places: Vec<[f32; 2]>,
}

impl Default for Curve {
    fn default() -> Self {
        let place = |at: u16| {
            let high = (f32::from(at) / 40.0).sin().mul_add(0.4, 0.5);
            [f32::from(at) / 2_000.0, high + f32::from(at % 7) / 70.0]
        };
        Self { places: (0..2_000).map(place).collect() }
    }
}

impl Addon for Curve {
    fn setup(app: &mut Setup<Self>) {
        app.page("curve", "Curve", Self::page);
    }
}

impl Curve {
    fn page(&self) -> View {
        let line = path([0.0, 0.5]).lines(self.places.iter().copied());
        drawing(Drawing::new(1.0, 1.0))
            .spread_out()
            .area("line", |own| own.path(line).edge(2.0, Tone::Accent))
            .width(share(1.0))
            .height(400.0)
    }
}

/// Each frame is the whole of it: egui's own pass, the lookup of the view, layout and shapes.
#[test]
#[ignore = "measure: the cost of a frame"]
#[expect(clippy::disallowed_methods, reason = "it measures time")]
fn cost_of_a_frame() -> std::io::Result<()> {
    let page = |rows: u32| {
        let row = |at: u32| match_row("Ahri", &format!("Row {at}"), ("Victory", Tone::Good), at);
        node(Kind::Column, (0..rows).map(row).collect())
    };
    let names = (0..60).map(|at| text(TextStyle::Label, &format!("Row {at}"))).collect();
    let list = Kind::list(100_000, 40.0, 0);
    let chart = TestApp::<Curve>::new().page("curve").tree().clone();
    let cases: [(&str, Node); 6] = [
        ("a line through 2 000 places", chart),
        ("nothing", node(Kind::Column, Vec::new())),
        ("a page", page(38)),
        ("a page ten times as long", page(380)),
        ("a list of 100 000 rows", node(list, names)),
        ("the gallery", gallery::page("all")),
    ];
    for (name, tree) in cases {
        let nodes = tree.count();
        let mut harness = Bench::harness(tree, Place::Page, Theme::Dark, vec2(1200.0, 900.0));
        let mut times = Vec::with_capacity(FRAMES);
        for _ in 0..FRAMES {
            let began = std::time::Instant::now();
            harness.step();
            times.push(began.elapsed().as_micros());
        }
        times.sort_unstable();
        let (middle, late) = (times[FRAMES / 2], times[FRAMES * 95 / 100]);
        writeln!(std::io::stdout(), "{name}: {nodes} nodes, median {middle} us, p95 {late} us")?;
    }
    Ok(())
}
