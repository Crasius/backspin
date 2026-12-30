//! What a frame of the Viewer costs with nobody in its areas, with a hundred add-ons elsewhere, and
//! with an add-on's player in the place of the app's:
//! `cargo test -p ui-editor --release -- --ignored --nocapture cost_of_a_players_frame`.

use std::io::Write;

use backspin_contract::place::{Content, Contribution, Place, Stands};
use backspin_contract::view::Node;

use crate::areas::{coach, stands, with};

const FRAMES: usize = 400;

/// A hundred that have nothing to do with this clip's player: half of them stand in other parts of
/// the app and in regions of other add-ons, half in the player of another game.
fn unrelated() -> Vec<(Contribution, Content)> {
    let own = |at: usize| {
        let how = if at.is_multiple_of(2) { Stands::Beside } else { Stands::Around };
        let part = ["/controls", "/timeline", "/details"][at % 3];
        let (own, content) = stands(&format!("own-{at}"), how, part, Node::default());
        let elsewhere = match at % 4 {
            0 => Some("backspin/library/rail".to_owned()),
            1 => Some(format!("league/match-{at}")),
            _ => None,
        };
        let own = match elsewhere {
            Some(name) => Contribution { place: Place::Region(name), ..own },
            None => Contribution { game: Some("league-of-legends".to_owned()), ..own },
        };
        (own, content)
    };
    (0..100).map(own).collect()
}

/// Each frame is all of it: egui's own pass, the player at rest, and the add-on's view.
#[test]
#[ignore = "measure: the cost of a frame"]
#[expect(clippy::disallowed_methods, reason = "it measures time")]
fn cost_of_a_players_frame() -> std::io::Result<()> {
    let coachs = vec![stands("Coach", Stands::Instead, "", coach())];
    let cases = [
        ("nobody there", Vec::new()),
        ("a hundred elsewhere", unrelated()),
        ("the coach's player", coachs),
    ];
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
