//! The first start: the welcome with the key that saves a clip and the codec test at work, the
//! settings that suit this PC, taken already, and the games with the one step two of them need. It
//! does not come back once it was finished or skipped; a user who has used Backspin before never
//! sees it, and General shows it again without changing what he chose.

use bsp_ipc::CodecVerdict;
use bsp_model::clip::VideoCodec;
use bsp_model::settings::RateControl;
use bsp_model::units::Bitrate;
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::{Stage, World};
use crate::app::MINIMUM_WINDOW;
use crate::app::nav::{Page, Section};
use crate::app::parts::Parts;
use crate::app::ui_state::UiState;

/// The welcome's way on.
const SET_UP: &str = "Set up Backspin";

/// The app on its first start, on a PC as `pc` makes it.
fn first_start(name: &str, pc: impl FnOnce(&mut Parts)) -> Stage {
    let world = World::new(name);
    world.recorder.serve();
    let mut parts = world.parts();
    parts.ui_state.value.setup_seen = false;
    pc(&mut parts);
    let mut stage = world.start_with(parts);
    stage.settle();
    stage
}

fn press(stage: &mut Stage, label: &str) {
    stage.harness.get_by_role_and_label(Role::Button, label).click();
    stage.settle();
}

fn shows(stage: &Stage, label: &str) -> bool {
    stage.harness.query_by_label(label).is_some()
}

#[test]
fn the_first_start_sets_the_app_up_and_ends_in_the_library_for_good() {
    let mut stage = first_start("setup-first", |_| ());
    assert_eq!(stage.harness.query_all_by_label("Works").count(), 3, "the codec test ran");
    assert!(shots::save(&mut stage.harness, "setup-1-welcome").is_ok());
    press(&mut stage, SET_UP);
    assert!(shows(&stage, "Set for this PC"));
    assert!(!shows(&stage, "Use recommended"), "it is as recommended already");
    let recording = &stage.harness.state().settings.settings().recording;
    let rate = RateControl::Bitrate(Bitrate::from_mbps(25));
    assert_eq!(
        (recording.codec, recording.frame_rate, recording.rate_control),
        (VideoCodec::Hevc, 60, rate)
    );
    let is_held = |stage: &Stage| ui_settings::quick::is_held(&stage.harness.state().settings);
    assert!(!is_held(&stage), "a game runs, yet nothing waits for an Apply the setup has not");
    assert!(shots::save(&mut stage.harness, "setup-2-recording").is_ok());
    press(&mut stage, "Next");
    assert!(shows(&stage, "Your games"));
    assert!(shots::save(&mut stage.harness, "setup-3-games").is_ok());
    press(&mut stage, "Back");
    assert!(shows(&stage, "Set for this PC"));
    stage.harness.get_by_role_and_label(Role::RadioButton, "120").click();
    stage.settle();
    assert!(is_held(&stage));
    press(&mut stage, "Next");
    press(&mut stage, "Start playing");
    assert!(!is_held(&stage), "the setup's end applies what the user chose there");
    assert!(!shows(&stage, "Your games"));
    assert_eq!(stage.page(), Page::Library);
    let mut again = stage.into_world().start();
    again.settle();
    assert!(!shows(&again, SET_UP), "the next start is an ordinary one");
}

#[test]
fn skipping_ends_it_for_good() {
    let mut stage = first_start("setup-skip", |_| ());
    press(&mut stage, "Skip");
    assert!(!shows(&stage, SET_UP));
    let mut again = stage.into_world().start();
    again.settle();
    assert!(!shows(&again, SET_UP));
}

#[test]
fn a_driver_that_fails_a_codec_and_a_slow_monitor_get_other_settings_on_their_own() {
    let mut stage = first_start("setup-pc", |parts| {
        parts.refresh_hz = Some(60);
        parts.check_codec = |codec| {
            Some(match codec {
                VideoCodec::Av1 => CodecVerdict::Missing,
                VideoCodec::Hevc => CodecVerdict::RecordingFailed,
                VideoCodec::H264 => CodecVerdict::Works,
            })
        };
    });
    assert!(shows(&stage, "Failed") && shows(&stage, "Not on this card"));
    assert!(shots::save(&mut stage.harness, "setup-1-failed").is_ok());
    let recording = &stage.harness.state().settings.settings().recording;
    assert_eq!((recording.codec, recording.frame_rate), (VideoCodec::H264, 60));
}

#[test]
fn a_state_file_from_before_it_shows_none_and_general_shows_it_without_a_change() {
    // What an earlier version wrote names no setup.
    let old: UiState = serde_json::from_str(r#"{"details_open":true}"#).unwrap();
    assert!(old.setup_seen);
    let world = World::new("setup-again");
    world.recorder.serve();
    let mut parts = world.parts();
    parts.refresh_hz = Some(60);
    let mut stage = world.start_with(parts);
    stage.settle();
    assert!(!shows(&stage, SET_UP));
    stage.open(Page::Settings(Section::General));
    press(&mut stage, "Start the setup");
    press(&mut stage, SET_UP);
    let rate = |stage: &Stage| stage.harness.state().settings.settings().recording.frame_rate;
    assert_eq!(rate(&stage), 144, "his value stays");
    assert!(shows(&stage, "Recommended: 60.") && shows(&stage, "Recommended: 25\u{a0}Mbps."));
    press(&mut stage, "Use recommended");
    assert_eq!(rate(&stage), 60);
    assert!(!shows(&stage, "Use recommended"));
}

#[test]
fn a_game_that_needs_a_step_is_set_up_on_the_page() {
    let mut stage = first_start("setup-games", |_| ());
    press(&mut stage, SET_UP);
    press(&mut stage, "Next");
    press(&mut stage, "Set up Dota 2");
    assert!(shows(&stage, "Your games"), "the page stays");
    assert!(
        shows(
            &stage,
            "Add -gamestateintegration to the Steam launch options, then restart Dota 2."
        ),
        "the step Steam alone can take"
    );
    assert!(shots::save(&mut stage.harness, "setup-3-dota").is_ok());
    press(&mut stage, "Set up Counter-Strike 2");
    let installed = &stage.harness.state().settings.settings().integrations.installed;
    assert_eq!(installed.len(), 2);
}

#[test]
fn every_step_fits_the_smallest_window() {
    let mut stage = first_start("setup-small", |_| ());
    let small = vec2(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1]);
    for (step, on) in [("welcome", SET_UP), ("recording", "Next"), ("games", "Start playing")] {
        stage.audit(&format!("the setup, {step}"));
        stage.harness.set_size(small);
        stage.settle();
        assert!(shots::save(&mut stage.harness, &format!("setup-small-{step}")).is_ok());
        press(&mut stage, on);
    }
}
