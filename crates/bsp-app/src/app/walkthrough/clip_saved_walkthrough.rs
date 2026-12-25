//! A clip the recorder saved arrives in the library on its `ClipSaved` notice without a scan of the
//! folder, without moving the cards the user looks at (US-04) and without a toast (UW-02).

use bsp_model::ids::ClipId;
use egui::Rect;
use egui_kittest::kittest::Queryable;

use super::World;
use super::clips::{self, Clip};

#[test]
fn a_saved_clip_arrives_without_a_scan_and_without_moving_the_cards_in_view() {
    let world = World::new("clip-saved");
    world.write_clips(&clips::rounds(1..=40));
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    for _ in 0..4 {
        // A tile of the fifth row, in view all the way.
        stage.harness.get_by_label_contains("Round 20,").scroll_down();
        stage.settle();
    }
    stage.settle();
    let before = stage.cards();
    assert!(before.iter().all(|(clip, _)| clip.as_u128() != 1), "scrolled past the first row");
    // Two new clips, not a whole row: they wait above the view (the grid's anchor, US-04). A
    // third clip lands on disk unannounced: only a scan of the folder would find it.
    let paths = stage.world.scratch.paths();
    let mut saved = Vec::new();
    for n in 1..=2 {
        let entry = Clip::new(100 + n).at(-i64::try_from(n).unwrap()).write(&paths);
        saved.push((entry.id, entry.video_path));
    }
    let unannounced = Clip::new(200).at(-5).write(&paths).id;
    for (id, video) in saved {
        stage.world.recorder.clip_saved(id, video);
    }
    let arrived = |app: &crate::app::App| app.library.entries().len() == 42;
    stage.until("the saved clips to arrive", arrived);
    stage.settle();
    let library = &stage.harness.state().library;
    assert_eq!(library.entries().len(), 42, "the saved clips, without a scan of the folder");
    assert!(library.entry(unannounced).is_none(), "no scan ran");
    let after = stage.cards();
    let ids = |cards: &[(ClipId, Rect)]| cards.iter().map(|(clip, _)| *clip).collect::<Vec<_>>();
    assert_eq!(ids(&after), ids(&before), "the same cards show");
    for ((clip, was), (_, is)) in before.iter().zip(&after) {
        assert!(
            (is.min - was.min).length() < 0.01,
            "{clip:?} moved from {was:?} to {is:?} (US-04)"
        );
    }
    assert!(stage.harness.state().toasts.is_empty(), "the recorder's work does not toast (UW-02)");
    stage.check_frame();
    stage.audit("library scrolled after a saved clip");
}
