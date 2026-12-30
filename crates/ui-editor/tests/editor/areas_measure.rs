//! What a frame of the Viewer costs with an add-on's player in the place of the app's:
//! `cargo test -p ui-editor --release -- --ignored --nocapture cost_of_a_players_frame`.

use std::io::Write;

use backspin_contract::place::{Content, Contribution, Stands};

use crate::areas::{coach, stands, with};

const FRAMES: usize = 400;

/// Each frame is all of it: egui's own pass, the player at rest, and the add-on's view.
#[test]
#[ignore = "measure: the cost of a frame"]
#[expect(clippy::disallowed_methods, reason = "it measures time")]
fn cost_of_a_players_frame() -> std::io::Result<()> {
    let coachs = || vec![stands("Coach", Stands::Instead, "", coach())];
    let cases: [(&str, Vec<(Contribution, Content)>); 2] =
        [("the app's player", Vec::new()), ("the coach's player", coachs())];
    for (at, (name, shows)) in cases.into_iter().enumerate() {
        let (mut rig, _host, _dir) = with(&format!("areas-cost-{at}"), shows);
        let mut times = Vec::with_capacity(FRAMES);
        for _ in 0..FRAMES {
            let began = std::time::Instant::now();
            rig.harness.step();
            times.push(began.elapsed().as_micros());
        }
        times.sort_unstable();
        let (middle, late) = (times[FRAMES / 2], times[FRAMES * 95 / 100]);
        writeln!(std::io::stdout(), "{name}: median {middle} us, p95 {late} us")?;
    }
    Ok(())
}
