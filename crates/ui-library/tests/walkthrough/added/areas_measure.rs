//! What a frame of the library costs with nobody in its areas, with a hundred add-ons elsewhere, with
//! parts beside its areas, with a page and with a table of an add-on's own, over 20,000 clips:
//! `cargo test -p ui-library --release -- --ignored --nocapture cost_of_a_librarys_frame`.

use std::io::Write;

use backspin_contract::link::About;
use backspin_contract::place::{Content, Contribution, Place, Stands};
use backspin_contract::view::Node;
use bsp_model::settings::Theme;

use super::BOARD;
use super::areas::{OWN, Shows, board, stands, text};
use super::rows::{list, wall};
use crate::host::Host;
use crate::support::{self, App, HeldWrites, Scratch, settle};

const CLIPS: u128 = 20_000;
const FRAMES: usize = 200;

/// A hundred that have nothing to do with the library.
fn unrelated() -> Vec<Shows> {
    let own = |at: usize| {
        let (own, about, view) = stands(Stands::Beside, "", About::None, Node::default());
        let place = if at.is_multiple_of(2) { "backspin/player/details" } else { "league/match" };
        let (id, place) = (format!("own-{at}"), Place::Region(place.to_owned()));
        (Contribution { id, place, ..own }, about, view)
    };
    (0..100).map(own).collect()
}

fn beside() -> Vec<Shows> {
    let parts = ["/clips", "/filters", "/rail"];
    parts.map(|part| stands(Stands::Beside, part, About::Wall, text("Beside it"))).into()
}

/// Each frame is all of it: egui's own pass, the wall at rest, and what the add-ons show.
#[test]
#[ignore = "measure: the cost of a frame"]
#[expect(clippy::disallowed_methods, reason = "it measures time")]
fn cost_of_a_librarys_frame() -> std::io::Result<()> {
    let scratch = Scratch::new("areas-cost");
    support::write_wall(&scratch.paths(), CLIPS, 11);
    let cases = [
        ("nobody there", Vec::new()),
        ("a hundred elsewhere", unrelated()),
        ("parts beside", beside()),
        ("a page of its own", vec![stands(Stands::Instead, "", About::Wall, board())]),
        ("a table of its own", wall(list(CLIPS, 32.0, 1..=60))),
    ];
    for (name, all) in cases {
        let host = Host::default();
        let mut own = Vec::new();
        for (contribution, about, view) in all {
            host.show(OWN, &contribution.id, about, Content::View(view));
            own.push(contribution);
        }
        let app = App::new(&scratch, HeldWrites::open());
        let app = app.with_added(&host, host.places(&[(OWN, own)]));
        let mut harness = support::harness_in(app, BOARD, Theme::Dark);
        settle(&mut harness);
        harness.state().added.as_ref().unwrap().1.switch(OWN, true);
        settle(&mut harness);
        let mut times = Vec::with_capacity(FRAMES);
        for _ in 0..FRAMES {
            let began = std::time::Instant::now();
            harness.step();
            times.push(began.elapsed().as_micros());
        }
        times.sort_unstable();
        let (middle, late) = (times[FRAMES / 2], times[FRAMES * 95 / 100]);
        writeln!(std::io::stdout(), "{name}: median {middle} us, p95 {late} us")?;
    }
    Ok(())
}
