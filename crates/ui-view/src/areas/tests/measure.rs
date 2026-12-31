//! What an area costs a frame: `cargo test -p ui-view --release -- --ignored --nocapture an_area`.

use std::io::Write;

use backspin_contract::link::About;
use backspin_contract::place::Stands;
use egui::{Rect, Ui, vec2};

use super::town::{LOW, PLAYER, page_with, who, words};
use crate::Painter;
use crate::areas::{self, Spot, Surface};
use crate::tests::bench::{Painted, Stage};

const TIMES: u32 = 100_000;

/// Draws nothing, so that only the way to it is measured.
struct Empty;

impl Surface for Empty {
    fn high(&mut self, _: &Ui, _: &mut Painter<'_>, _: &str, _: f32) -> f32 {
        LOW
    }

    fn draw(&mut self, _: &mut Ui, _: &mut Painter<'_>, _: &str, _: Rect) {}
}

#[test]
#[ignore = "measure: the cost of an area"]
#[expect(clippy::disallowed_methods, reason = "it measures time")]
fn cost_of_an_area() -> std::io::Result<()> {
    let elsewhere = |id| who(id, Stands::Instead, PLAYER);
    let cases = [
        ("no add-on stands in any area", Vec::new(), "backspin/player/details"),
        ("one stands in another area", vec![elsewhere("coach")], "backspin/player/details"),
        ("one stands instead of it", vec![elsewhere("coach")], PLAYER),
    ];
    for (name, all, area) in cases {
        let is_there = !all.is_empty();
        let page = page_with(all);
        let town = page.state();
        if is_there {
            town.shows("coach", words("Coach"));
            town.places.begin_frame();
        }
        let (mut pictures, mut parts) = (Painted::default(), Stage::default());
        let about = About::Clip(backspin_contract::clip::ClipId(1));
        let mut took = std::time::Duration::ZERO;
        let _pass = page.ctx.run_ui(egui::RawInput::default(), |ui| {
            let mut painter = Painter::new(&town.places, &mut pictures, &mut parts);
            let rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0));
            let spot = Spot { area, about: &about, game: None };
            let times = if area == PLAYER { TIMES / 100 } else { TIMES };
            let began = std::time::Instant::now();
            for _ in 0..times {
                areas::show(ui, &mut painter, &mut Empty, spot, rect);
            }
            took = began.elapsed() / times;
        });
        writeln!(std::io::stdout(), "{name}: {} ns", took.as_nanos())?;
    }
    Ok(())
}
