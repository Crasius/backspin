//! A clip the GPU's decoder refuses: its card greys out and says why in the refusal's own sentence,
//! on the card under "Can't play" (`parts`' unit test holds the headline), in its tooltip and in
//! the screen reader's line. The still goes through the app's own mapping (`parts::unplayable`) on
//! bsp-decode's pattern backend, which refuses AV1 at 10 bits; no other decoder makes a picture in
//! its place. With `BSP_SHOTS` the library is rendered to `<BSP_SHOTS>/refused-card.png`.

use std::path::Path;
use std::sync::Arc;

use bsp_decode::test_support::refusing;
use bsp_decode::{DecodeError, Refusal};
use bsp_model::clip::VideoCodec;
use bsp_store::library::picture::Moment;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::{Clip, World};
use crate::app::parts::unplayable;

#[test]
fn a_clip_the_gpu_refuses_says_cant_play_and_why_on_its_card() {
    let refusal = DecodeError::Refused {
        codec: VideoCodec::Av1,
        full_chroma: false,
        bit_depth: 10,
        why: Refusal::BitDepth,
    };
    let world = World::new("refused-card");
    world.write_clips(&[Clip::new(1).real()]);
    world.recorder.serve();
    let mut parts = world.parts();
    let gpu = refusing(refusal);
    parts.pictures = Arc::new(move |video: &Path, moment: Moment, width: u32| {
        bsp_decode::stills::thumbnail_on(&gpu, video, moment.at, moment.earliest, width)
            .map_err(unplayable)
    });
    let mut stage = world.start_with(parts);
    stage.settle();
    assert_eq!(refusal.sentence(), "This graphics card cannot decode 10-bit AV1.");
    let said = format!("can't play: {}", refusal.sentence());
    let card = stage.harness.get_by_label_contains(&said);
    assert!(card.accesskit_node().label().unwrap_or_default().starts_with("Round 1,"));
    // On the card, under "Can't play": the sentence itself, in place of the folder line.
    let shown = stage.harness.get_by_label(refusal.sentence());
    assert_eq!(shown.accesskit_node().role(), Role::Label);
    assert!(stage.harness.query_by_label_contains("Video damaged").is_none());
    if let Some(path) = shots::save(&mut stage.harness, "refused-card").unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
}
