//! What a frame of a view costs: `cargo test -p ui-view --release -- --ignored --nocapture cost`.

use std::io::Write;

use backspin_contract::place::Place;
use backspin_contract::view::{Kind, Node, TextStyle, Tone};
use bsp_model::settings::Theme;
use egui::vec2;

use crate::tests::bench::{Bench, node, text};
use crate::tests::gallery;
use crate::tests::match_row;

const FRAMES: usize = 400;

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
    let list = Kind::List { count: 100_000, row_height: 40.0, first: 0 };
    let cases: [(&str, Node); 5] = [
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
