//! Split into clips: a long recording's menu cuts the clips its game's auto clip rules make of it,
//! which join the library as auto clips of the recording, and the recording stays; a manual clip's
//! menu has no such entry.

use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::{Clip, World};
use crate::app::App;

/// The clips the library holds that were cut from `recording`.
fn parts_of(app: &App, recording: ClipId) -> Vec<(ClipKind, usize)> {
    app.library
        .entries()
        .iter()
        .filter(|entry| entry.sidecar.source_clip == Some(recording))
        .map(|entry| (entry.sidecar.kind, entry.sidecar.markers.len()))
        .collect()
}

#[test]
fn split_into_clips_cuts_a_recordings_fight_into_an_auto_clip_and_keeps_the_recording() {
    let world = World::new("split");
    // Two kills a second apart: CS2's multi-kill (on as shipped, two kills at least) makes one
    // clip of them, cut to the 3 s the recording holds.
    let recording = Clip::new(1).real().kind(ClipKind::Recording).moments("kill", &[1, 2]);
    world.write_clips(&[recording, Clip::new(2).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();

    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.settle();
    assert!(
        stage.harness.query_by_role_and_label(Role::MenuItem, "Split into clips").is_none(),
        "a manual clip's menu has no split"
    );
    stage.harness.key_press(egui::Key::Escape);
    stage.settle();

    stage.harness.get_by_label_contains("Round 1,").click_secondary();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, "Split into clips").click();
    let id = ClipId::from_u128(1);
    stage.until("the recording's clip in the library", |app| !parts_of(app, id).is_empty());
    stage.until("the split's end", |app| app.splits.is_idle());
    stage.settle();

    let app = stage.harness.state();
    assert_eq!(parts_of(app, id), vec![(ClipKind::Auto, 2)], "one auto clip with both kills");
    assert!(app.library.entry(id).is_some(), "the recording stays");
    assert!(stage.harness.query_by_label_contains("Cut 1 clip from the recording").is_some());
}
