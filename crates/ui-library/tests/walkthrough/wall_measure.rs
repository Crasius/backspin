//! What the groups cost the wall: the processor time of a frame while it scrolls through 3,000 clips,
//! by day without add-ons and in 400 groups with their headings and cards, in turns, so a busy PC
//! slows both. And what the library's size costs it, with no clip selected and with all of them:
//! `BSP_WALL_CLIPS` clips (5,000 by default), sixteen a day. Run it in the release profile:
//!
//! ```text
//! cargo test --release -p ui-library --test walkthrough wall_measure -- --ignored --nocapture
//! ```

use std::time::{Duration, Instant};

use backspin_contract::clip::ClipId as Id;
use backspin_contract::link::About;
use backspin_contract::place::{Badge, Card, Content, Group, Heading, NamedPicture, Place};
use backspin_contract::view::{Picture, Tone};
use bsp_model::settings::Theme;
use egui::{
    Event, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, Rect, TouchPhase, Vec2, pos2, vec2,
};
use egui_kittest::Harness;

use crate::host::{Host, adds};
use crate::support::{self, App, HeldWrites, Scratch, cards, settle};

const WINDOW: Vec2 = vec2(1440.0, 900.0);
const CLIPS: u128 = 3000;
const GROUPS: u128 = 400;
/// Frames in one turn, down and then up, and turns of each wall.
const FRAMES: usize = 60;
const TURNS: usize = 12;
/// Points a frame scrolls.
const STEP: f32 = 24.0;

/// 400 groups of seven clips, with a clip of no group after each second one.
fn groups() -> Vec<Group> {
    let group = |at: u128| {
        let from = at * 7 + at / 2 + 1;
        let is_won = at.is_multiple_of(2);
        let chip = Badge {
            text: if is_won { "Victory" } else { "Defeat" }.to_owned(),
            tone: if is_won { Tone::Good } else { Tone::Bad },
            ..Badge::default()
        };
        let heading = Heading {
            title: format!("Champion {}", at % 60),
            picture: Some(Picture::Asset(format!("champion {}", at % 60))),
            line: format!("Ranked Solo \u{b7} {} min", 20 + at % 25),
            chips: vec![chip],
            pictures: (0..6)
                .map(|item| NamedPicture {
                    picture: Picture::Asset(format!("item {item}")),
                    name: format!("Item {item}"),
                })
                .collect(),
            single_game_view: None,
            drawing: None,
        };
        let clips = (from..from + 7).map(Id).collect();
        Group { key: at.to_string(), clips, heading, ..Group::default() }
    };
    (0..GROUPS).map(group).collect()
}

fn stage(is_grouped: bool, scratch: &Scratch) -> Harness<'static, App> {
    let mut app = App::new(scratch, HeldWrites::open());
    if is_grouped {
        let host = Host::default();
        let addons = [(
            "matches",
            vec![
                adds("wall", Place::Wall, "By match", Some("cs2")),
                adds("cards", Place::Card, "", Some("cs2")),
            ],
        )];
        let about = About::Library("cs2".to_owned());
        host.show("matches", "wall", about, Content::Groups(groups()));
        let card = |clip: u128| Card {
            clip: Id(clip),
            badges: vec![Badge { text: format!("{} / 3", clip % 20), ..Badge::default() }],
            line: "Mid".to_owned(),
            ..Card::default()
        };
        host.cards("matches", "cards", (1..=CLIPS).map(card).collect());
        app = app.with_added(&host, host.places(&addons));
    }
    let mut harness = support::harness_in(app, WINDOW, Theme::Dark);
    settle(&mut harness);
    // On the scroll area, on no tile.
    harness.hover_at(pos2(6.0, 500.0));
    harness.step();
    harness
}

/// One turn: the time of each frame, and how many of them moved the wall.
fn turn(harness: &mut Harness<'_, App>) -> (Vec<Duration>, usize) {
    let (mut times, mut moved) = (Vec::new(), 0);
    for down in [-STEP, STEP] {
        for _ in 0..FRAMES {
            let before = cards(harness).first().copied();
            harness.event(Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, down),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            });
            #[expect(clippy::disallowed_methods, reason = "a measurement is about real time")]
            let start = Instant::now();
            harness.step();
            times.push(start.elapsed());
            moved += usize::from(cards(harness).first().copied() != before);
        }
    }
    (times, moved)
}

fn at_share(times: &mut [Duration], share: usize) -> f64 {
    times.sort_unstable();
    times[times.len() * share / 100].as_secs_f64() * 1000.0
}

#[test]
#[ignore = "measure: the frame of a scrolling wall by day and in 400 groups; a quiet PC"]
fn a_frame_of_the_scrolling_wall_by_day_and_in_groups() {
    let scratch = Scratch::new("measure");
    support::write_wall(&scratch.paths(), CLIPS, 11);
    let mut walls = vec![stage(false, &scratch), stage(true, &scratch)];
    let mut times = [Vec::new(), Vec::new()];
    let mut moved = [0; 2];
    for _ in 0..TURNS {
        for (wall, (times, moved)) in walls.iter_mut().zip(times.iter_mut().zip(&mut moved)) {
            let (turn, count) = turn(wall);
            times.extend(turn);
            *moved += count;
        }
    }
    for (name, (times, moved)) in
        ["by day", "in groups"].into_iter().zip(times.iter_mut().zip(moved))
    {
        let count = times.len();
        let (middle, high) = (at_share(times, 50), at_share(times, 95));
        println!("{name}: median {middle:.2} ms, p95 {high:.2} ms, {moved} of {count} moved");
        assert!(moved * 10 > count * 8, "the wall did not scroll: this measures nothing");
    }
    for (name, wall) in ["by day", "in groups"].into_iter().zip(&walls) {
        let window = Rect::from_min_size(Pos2::ZERO, WINDOW);
        let whole = cards(wall).iter().filter(|(_, rect)| window.contains_rect(*rect)).count();
        let seen = cards(wall).iter().filter(|(_, rect)| window.intersects(*rect)).count();
        println!("{name}: {seen} cards in view, {whole} of them whole");
    }
}

#[test]
#[ignore = "measure: the frame of a scrolling wall in a large library; a quiet PC"]
fn a_frame_of_the_scrolling_wall_in_a_large_library() {
    let count = std::env::var("BSP_WALL_CLIPS").ok().and_then(|n| n.parse().ok()).unwrap_or(5000);
    let scratch = Scratch::new("measure-size");
    support::write_wall(&scratch.paths(), count, 90);
    let mut wall = stage(false, &scratch);
    for selected in ["none", "all"] {
        if selected == "all" {
            wall.key_press_modifiers(Modifiers::COMMAND, egui::Key::A);
            settle(&mut wall);
        }
        let (mut times, mut moved) = (Vec::new(), 0);
        for _ in 0..TURNS {
            let (turn, count) = turn(&mut wall);
            times.extend(turn);
            moved += count;
        }
        let (middle, high) = (at_share(&mut times, 50), at_share(&mut times, 95));
        println!("{count} clips, {selected} selected: median {middle:.2} ms, p95 {high:.2} ms");
        assert!(moved * 10 > times.len() * 8, "the wall did not scroll: this measures nothing");
    }
}
