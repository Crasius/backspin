//! The clips on their way on the card of a move (`crate::app::addons::ui::move_pictures`): which ones it
//! shows, where they stand, and that the card keeps its height while the move goes.

use backspin_contract::clip::ClipId;
use backspin_contract::moving::{ClipUnderWay, MoveStand, MoveState};
use egui::accesskit::Role;
use egui::{Rect, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};

use super::hard::{MINIMUM, own_view};
use super::yard::*;
use crate::app::host::fake::FakeHost;
use crate::app::walkthrough::Stage;

const CLIPS: u128 = 9;
/// Frames over which a slot that changed rests.
const REST: usize = 4;

fn on_a_move(name: &str) -> (Stage, FakeHost) {
    let (world, yard) = (world(name), Yard::default());
    for n in 1..=CLIPS {
        yard.clip(&world, n, S3, false);
    }
    let (stage, _dials, host) = start(world, &yard, &[S3, CLOUD]);
    (stage, host)
}

/// The host says that these clips are on their way, each with how many of its bytes are there.
fn goes(stage: &mut Stage, host: &FakeHost, clips: &[(u128, u64)]) {
    let own = |(n, done): &(u128, u64)| ClipUnderWay { clip: ClipId(*n), bytes: SIZE, done: *done };
    let under_way = clips.iter().map(own).collect();
    let way = way(S3, to_storage(CLOUD), true);
    says(stage, host, Some(MoveState { under_way, ..state(way, 9, MoveStand::Goes) }));
}

/// The pictures from the left, each by its clip, with how far that is in percent.
fn shown(stage: &Stage) -> Vec<(String, f64, Rect)> {
    let nodes = stage.harness.query_all_by_role(Role::ProgressIndicator);
    let clips = nodes.filter_map(|node| {
        let own = node.accesskit_node();
        let label = own.label().filter(|label| label.starts_with("Round "))?;
        Some((label, own.numeric_value()?, node.rect()))
    });
    let mut clips: Vec<_> = clips.collect();
    clips.sort_by(|a, b| a.2.left().total_cmp(&b.2.left()));
    clips
}

fn names(stage: &Stage) -> Vec<String> {
    shown(stage).into_iter().map(|(name, ..)| name).collect()
}

fn resize(stage: &mut Stage, size: Vec2) {
    stage.harness.set_size(size);
    stage.settle();
}

#[test]
fn a_picture_stays_until_its_clip_went_and_no_place_moves() {
    let (mut stage, host) = on_a_move("moving-pictures");
    goes(&mut stage, &host, &[]);
    let below = own_view(&stage).unwrap();
    goes(&mut stage, &host, &[(1, 12), (2, 0), (3, 4), (4, 0), (5, 14)]);
    let first = shown(&stage);
    let four = ["Round 4", "Round 2", "Round 3", "Round 1"];
    assert_eq!(names(&stage), four, "those with the most left, together");
    assert_eq!(first.iter().map(|own| own.1).collect::<Vec<_>>(), [0.0, 0.0, 25.0, 75.0]);
    // Clips 4 and 3 went, and two others came.
    goes(&mut stage, &host, &[(1, 12), (2, 8), (5, 15), (6, 0), (7, 4)]);
    stage.harness.run_steps(REST);
    stage.settle();
    stage.harness.run_steps(REST);
    stage.settle();
    assert_eq!(names(&stage), ["Round 6", "Round 2", "Round 7", "Round 1"]);
    let places = |own: &[(String, f64, Rect)]| own.iter().map(|own| own.2).collect::<Vec<_>>();
    assert_eq!(places(&shown(&stage)), places(&first));
    // The last clip keeps its place, and the others empty.
    goes(&mut stage, &host, &[(2, 9)]);
    for _ in 0..3 {
        stage.harness.run_steps(REST);
        stage.settle();
    }
    let last = shown(&stage);
    assert_eq!((names(&stage), last[0].2), (vec!["Round 2".to_owned()], first[1].2));
    assert_eq!(own_view(&stage).unwrap(), below, "the card is as high as before");
    // It waits for something, and none is on its way.
    let (way, waits) = (way(S3, to_storage(CLOUD), true), Some("The line is down.".to_owned()));
    says(&mut stage, &host, Some(MoveState { waits, ..state(way, 9, MoveStand::Goes) }));
    assert_ne!(own_view(&stage).unwrap(), below, "no empty places stand there meanwhile");
}

#[test]
fn a_narrow_page_has_two_pictures_and_a_low_one_none() {
    let (mut stage, host) = on_a_move("moving-pictures-narrow");
    goes(&mut stage, &host, &[(1, 0), (2, 0), (3, 0), (4, 0), (5, 0)]);
    for (size, count) in
        [(vec2(1440.0, 900.0), 4), (vec2(1000.0, 700.0), 4), (vec2(720.0, 900.0), 2), (MINIMUM, 0)]
    {
        resize(&mut stage, size);
        assert_eq!(shown(&stage).len(), count, "{size}");
        stage.audit("the pictures of a move");
    }
}
