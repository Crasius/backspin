//! Walkthroughs of the Codec row and what follows from it: the list holds the codecs the GPU
//! encodes, a stored codec it lacks is said under the row with what is recorded instead, and the
//! HDR switch is off with its reason where the codec has no 10 bits.

use bsp_ipc::Notice;
use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, EncodeSupport, GpuInfo};
use bsp_model::settings::Settings;
use bsp_model::stats::{HealthIssue, PipelineStats, RecorderState};
use bsp_model::units::ByteSize;
use egui::accesskit::Role;
use egui::{Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::Settle as _;
use super::{Scratch, State, choose, harness, press, rect_of, saved, settle, shows};

const AREA: Vec2 = vec2(1228.0, 916.0);
const FALLBACK: &str = "This GPU has no AV1 encoder, so Backspin records HEVC. Choose a codec \
                        from the list.";
const NO_HDR: &str = "H.264 has no HDR here. Choose AV1 or HEVC.";
const HDR_HINT: &str = "Off: HDR games are saved as SDR.";

/// A GPU of the generation before AV1 encoding: HEVC with 10 bits, H.264 with 8.
fn older_gpu() -> Notice {
    Notice::Gpus(vec![GpuInfo {
        luid: 1,
        name: "NVIDIA GeForce RTX 3070".to_owned(),
        dedicated_memory: ByteSize::from_gib(8),
        driver: 0,
        is_default: true,
        encode: EncodeSupport {
            av1: CodecSupport::No,
            hevc: CodecSupport::TenBit,
            h264: CodecSupport::EightBit,
            ..EncodeSupport::default()
        },
    }])
}

/// The entries of the Codec list, which stays open.
fn open_list(harness: &mut Harness<'_, State>) -> Vec<String> {
    press(harness, Role::ComboBox, "Codec");
    harness.run_settled();
    let entries = [Role::MenuItem, Role::MenuItemCheckBox]
        .into_iter()
        .flat_map(|role| harness.query_all_by_role(role))
        .map(|node| (node.rect().top(), node.accesskit_node().label().unwrap_or_default()));
    let mut entries: Vec<(f32, String)> = entries.collect();
    entries.sort_by(|a, b| a.0.total_cmp(&b.0));
    entries.into_iter().map(|(_, label)| label).collect()
}

/// Picks `entry` from the open Codec list.
fn pick(harness: &mut Harness<'_, State>, entry: &str) {
    let item = harness
        .query_all_by_label(entry)
        .find(|node| {
            matches!(node.accesskit_node().role(), Role::MenuItem | Role::MenuItemCheckBox)
        })
        .unwrap_or_else(|| panic!("{entry} is not in the list"));
    item.click();
    harness.run_settled();
}

/// The hint under the HDR label.
fn hdr_hint(harness: &Harness<'_, State>) -> Option<String> {
    let row = rect_of(harness, Role::Label, "HDR");
    harness
        .query_all_by_role(Role::Label)
        .filter(|node| node.rect() != row && row.contains_rect(node.rect()))
        .min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .and_then(|node| node.accesskit_node().value())
}

fn is_hdr_off(harness: &Harness<'_, State>) -> bool {
    harness.get_by_role_and_label(Role::Switch, "HDR").accesskit_node().is_disabled()
}

fn shot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    let picture = shots::save(harness, name);
    assert!(picture.is_ok(), "{name}: {picture:?}");
}

#[test]
fn the_codec_list_holds_what_the_gpu_encodes_and_a_missing_codec_is_said_under_the_row() {
    let scratch = Scratch::new("codec-row");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    // Before a recorder named the GPU, no choice is locked away.
    assert_eq!(open_list(&mut harness), ["AV1", "HEVC", "H.264"]);
    pick(&mut harness, "AV1");
    assert!(!shows(&harness, FALLBACK));
    assert!(!is_hdr_off(&harness));
    assert_eq!(hdr_hint(&harness).as_deref(), Some(HDR_HINT));

    // The GPU has no AV1: the row keeps the stored choice and says what is recorded instead.
    harness.state_mut().page_mut().on_notice(&older_gpu());
    harness.run_settled();
    assert!(shows(&harness, FALLBACK), "the note under the Codec row");
    assert_eq!(harness.state().page().settings().recording.codec, VideoCodec::Av1);
    shot(&mut harness, "codec-fallback");
    assert_eq!(open_list(&mut harness), ["HEVC", "H.264"], "only what the GPU encodes");
    shot(&mut harness, "codec-list");

    // A codec from the list ends the note and is saved.
    pick(&mut harness, "HEVC");
    settle(&mut harness);
    assert_eq!(saved(&scratch).recording.codec, VideoCodec::Hevc);
    assert!(!shows(&harness, FALLBACK));
    assert!(!is_hdr_off(&harness), "this GPU records HEVC in 10 bits");

    // H.264: the HDR switch is off and its hint says why.
    choose(&mut harness, "Codec", "H.264");
    settle(&mut harness);
    assert_eq!(saved(&scratch).recording.codec, VideoCodec::H264);
    assert!(is_hdr_off(&harness));
    assert_eq!(hdr_hint(&harness).as_deref(), Some(NO_HDR));
    shot(&mut harness, "codec-h264-hdr-off");
    choose(&mut harness, "Codec", "HEVC");
    assert!(!is_hdr_off(&harness));
    assert_eq!(hdr_hint(&harness).as_deref(), Some(HDR_HINT));
}

#[test]
fn a_fallback_the_recorder_reports_is_logged_once_and_stands_under_the_row() {
    let scratch = Scratch::new("codec-health");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    let issue = HealthIssue::CodecFallback { wanted: VideoCodec::Av1, used: VideoCodec::Hevc };
    let status = Notice::Status {
        state: RecorderState::WaitingForGame,
        stats: PipelineStats::default(),
        health: vec![issue],
        version: "0.1.0".to_owned(),
        running: Vec::new(),
        switched_off: None,
    };
    for _ in 0..3 {
        harness.state_mut().page_mut().on_notice(&status);
        harness.run_settled();
    }
    assert!(shows(&harness, FALLBACK), "under the Codec row");
    let page = harness.state().page();
    let said = page.activity().newest_first().filter(|e| e.text.contains("no AV1 encoder"));
    assert_eq!(said.count(), 1, "once in the activity log, not with every status");
}
