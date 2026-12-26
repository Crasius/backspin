//! Walkthroughs of the Codec test row: what it says before, while and after a test, the warning
//! and the way out when the codec in use fails, and a test after the graphics card changed.

use bsp_ipc::CodecVerdict;
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{GpuChoice, Settings};
use egui::accesskit::Role;
use egui::{Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::Settle as _;
use super::{Scratch, State, build, draw, press, saved, settle, shows};
use crate::CodecProbe;

const AREA: Vec2 = vec2(1228.0, 916.0);
const BEFORE: &str = "Records a short test in each codec and plays it back.";
const FAILED: &str =
    "HEVC failed the test on this graphics card. Update its driver and test again.";

/// The page on HEVC with `probe` behind the row.
fn on_hevc(scratch: &Scratch, probe: CodecProbe) -> Harness<'static, State> {
    let mut settings = Settings::default();
    settings.recording.codec = VideoCodec::Hevc;
    let frame = move |ui: &mut egui::Ui, state: &mut State| {
        state.check_codec = probe;
        draw(ui, state);
    };
    let mut harness = build(Harness::builder(), scratch, settings, AREA, frame);
    harness.run_settled();
    harness
}

fn test(harness: &mut Harness<'_, State>) {
    press(harness, Role::Button, "Test the codecs");
    settle(harness);
    harness.run_settled();
}

/// A driver as a GTX 1660 Super had it: HEVC offered and broken, no AV1 on the card.
#[expect(clippy::unnecessary_wraps, reason = "the probe's shape")]
fn broken_hevc(codec: VideoCodec) -> Option<CodecVerdict> {
    Some(match codec {
        VideoCodec::Av1 => CodecVerdict::Missing,
        VideoCodec::Hevc => CodecVerdict::RecordingFailed,
        VideoCodec::H264 => CodecVerdict::Works,
    })
}

#[test]
fn a_codec_in_use_that_fails_is_said_and_one_click_takes_the_one_that_works() {
    let scratch = Scratch::new("codec-check-failed");
    let mut harness = on_hevc(&scratch, broken_hevc);
    assert!(shows(&harness, BEFORE));
    assert!(!shows(&harness, FAILED));
    test(&mut harness);
    assert!(shows(&harness, "Failed: HEVC. Works: H.264. Not on this graphics card: AV1."));
    assert!(shows(&harness, FAILED), "the warning under the Codec row");
    let picture = shots::save(&mut harness, "codec-check-failed");
    assert!(picture.is_ok(), "{picture:?}");

    press(&mut harness, Role::Button, "Use H.264");
    settle(&mut harness);
    assert_eq!(saved(&scratch).recording.codec, VideoCodec::H264);
    assert!(!shows(&harness, FAILED), "the codec in use works");
}

#[test]
fn a_card_whose_codecs_all_work_says_so_without_a_warning() {
    let scratch = Scratch::new("codec-check-works");
    let mut harness = on_hevc(&scratch, |_| Some(CodecVerdict::Works));
    test(&mut harness);
    assert!(shows(&harness, "Works: AV1, HEVC, H.264."));
    assert!(harness.query_by_label("Use H.264").is_none());
}

#[test]
fn a_test_that_could_not_run_blames_no_codec() {
    let scratch = Scratch::new("codec-check-none");
    let mut harness = on_hevc(&scratch, |_| None);
    test(&mut harness);
    assert!(shows(&harness, "The test could not start."));
    assert!(!shows(&harness, FAILED));
}

#[test]
fn another_graphics_card_makes_the_results_void() {
    let scratch = Scratch::new("codec-check-card");
    let mut harness = on_hevc(&scratch, broken_hevc);
    test(&mut harness);
    assert!(shows(&harness, FAILED));
    let other = GpuChoice { name: Some("Another card".to_owned()), luid: 9 };
    harness.state_mut().page_mut().draft.general.gpu = Some(other);
    harness.run_settled();
    assert!(!shows(&harness, FAILED), "that was the other card");
    assert!(shows(&harness, BEFORE));
}
