//! The first start: the welcome with the language, the key that saves a clip and the codec test at
//! work; this PC with the settings that suit it, taken already, and the presets; the sound, the
//! clips' folder and the app; the games with the one step two of them need; and what the app does. It
//! does not come back once it was finished or skipped; a user who has used Backspin before never
//! sees it, and General shows it again without changing what he chose.

use bsp_i18n::Language;
use bsp_model::clip::VideoCodec;
use bsp_model::control::codec_test::{CodecTests, CodecVerdict};
use bsp_model::control::{CodecSupport, EncodeSupport, GpuInfo};
use bsp_model::settings::{BufferStorage, LanguageChoice, OutputResolution, RateControl};
use bsp_model::units::{Bitrate, ByteSize};
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::kittest::Queryable;
use ui_base::platform::PickedFolder;
use ui_theme::test_support::shots;

use super::{Stage, World};
use crate::app::MINIMUM_WINDOW;
use crate::app::nav::{Page, Section};
use crate::app::parts::Parts;
use crate::app::ui_state::UiState;

/// The welcome's way on.
const SET_UP: &str = "Continue";

const ALL_WORK: [Option<CodecVerdict>; 3] = [Some(CodecVerdict::Works); 3];

/// The recorder's list with one card that offers every codec, as its test left them (AV1, HEVC,
/// H.264); `running` is under test now.
fn card([av1, hevc, h264]: [Option<CodecVerdict>; 3], running: Option<VideoCodec>) -> Vec<GpuInfo> {
    vec![GpuInfo {
        luid: 7,
        name: "NVIDIA GeForce RTX 5070".to_owned(),
        dedicated_memory: ByteSize::from_gib(12),
        driver: 7,
        is_default: true,
        encode: EncodeSupport {
            av1: CodecSupport::TenBit,
            hevc: CodecSupport::TenBit,
            h264: CodecSupport::EightBit,
            tests: CodecTests { av1, hevc, h264, running },
            ..EncodeSupport::default()
        },
    }]
}

/// The app on its first start, on a PC as `pc` makes it, whose recorder knows `gpus`.
fn first_start_on(name: &str, gpus: Vec<GpuInfo>, pc: impl FnOnce(&mut Parts)) -> Stage {
    let world = World::new(name);
    world.recorder.set_gpus(gpus);
    world.recorder.serve();
    let mut parts = world.parts();
    parts.ui_state.value.setup_seen = false;
    pc(&mut parts);
    let mut stage = world.start_with(parts);
    stage.until("the recorder's GPUs", |app| app.settings.gpus().is_some());
    stage.settle();
    stage
}

/// The app on its first start, on a card that records every codec.
fn first_start(name: &str) -> Stage {
    first_start_on(name, card(ALL_WORK, None), |_| ())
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
    let mut stage = first_start("setup-first");
    assert_eq!(stage.harness.query_all_by_label("Works").count(), 3, "the codec test ran");
    assert!(shots::save(&mut stage.harness, "setup-1-welcome").is_ok());
    press(&mut stage, SET_UP);
    assert!(shows(&stage, "Your PC"));
    assert!(!shows(&stage, "Use recommended"), "it is as recommended already");
    let recording = &stage.harness.state().settings.settings().recording;
    let rate = RateControl::Bitrate(Bitrate::from_mbps(25));
    assert_eq!(
        (recording.codec, recording.frame_rate, recording.rate_control),
        (VideoCodec::Hevc, 60, rate)
    );
    let is_held = |stage: &Stage| ui_settings::quick::is_held(&stage.harness.state().settings);
    assert!(!is_held(&stage), "a game runs, yet nothing waits for an Apply the setup has not");
    assert_eq!(recording.buffer_storage, BufferStorage::Memory, "32 GB hold it with ease");
    assert!(shows(&stage, "Processor: AMD Ryzen 7 7800X3D") && shows(&stage, "RAM: 32\u{a0}GB"));
    assert!(stage.harness.query_by_label_contains("Disk: ").is_none(), "one line is full");
    assert!(shots::save(&mut stage.harness, "setup-2-recording").is_ok());
    press(&mut stage, "Next");
    assert!(shows(&stage, "Sound, clips and app"));
    assert!(shots::save(&mut stage.harness, "setup-3-extras").is_ok());
    press(&mut stage, "Next");
    assert!(shows(&stage, "Your games"));
    assert!(shots::save(&mut stage.harness, "setup-4-games").is_ok());
    press(&mut stage, "Back");
    press(&mut stage, "Back");
    assert!(shows(&stage, "Your PC"));
    stage.harness.get_by_role_and_label(Role::RadioButton, "120").click();
    stage.settle();
    assert!(is_held(&stage));
    for _ in 0..3 {
        press(&mut stage, "Next");
    }
    assert!(shows(&stage, "What you can do"));
    assert!(shots::save(&mut stage.harness, "setup-5-tips").is_ok());
    press(&mut stage, "Done");
    assert!(!is_held(&stage), "the setup's end applies what the user chose there");
    assert!(!shows(&stage, "What you can do"));
    assert_eq!(stage.page(), Page::Library);
    let mut again = stage.into_world().start();
    again.settle();
    assert!(!shows(&again, SET_UP), "the next start is an ordinary one");
}

#[test]
fn skipping_ends_it_for_good() {
    let mut stage = first_start("setup-skip");
    press(&mut stage, "Skip");
    assert!(!shows(&stage, SET_UP));
    let mut again = stage.into_world().start();
    again.settle();
    assert!(!shows(&again, SET_UP));
}

#[test]
fn a_driver_that_fails_a_codec_and_a_slow_monitor_get_other_settings_on_their_own() {
    use CodecVerdict::{Missing, RecordingFailed, Works};
    let gpus = card([Missing, RecordingFailed, Works].map(Some), None);
    let mut stage = first_start_on("setup-pc", gpus, |parts| parts.machine.refresh_hz = Some(60));
    assert!(shows(&stage, "Failed") && shows(&stage, "Not on this card"));
    assert!(shots::save(&mut stage.harness, "setup-1-failed").is_ok());
    let recording = &stage.harness.state().settings.settings().recording;
    assert_eq!((recording.codec, recording.frame_rate), (VideoCodec::H264, 60));
}

/// The recorder tests by itself, codec by codec; the values follow once the last one is in.
#[test]
fn the_welcome_shows_the_recorders_test_live_and_the_values_wait_for_its_end() {
    let testing = card([None; 3], Some(VideoCodec::Av1));
    let mut stage = first_start_on("setup-live", testing, |_| ());
    let codec = |stage: &Stage| stage.harness.state().settings.settings().recording.codec;
    assert_eq!(stage.harness.query_all_by_label("Testing").count(), 3);
    assert_eq!(codec(&stage), VideoCodec::Av1, "nothing is taken yet");
    let hears = |stage: &mut Stage, gpus: Vec<GpuInfo>| {
        stage.world.recorder.set_gpus(gpus.clone());
        stage.until("the step", move |app| app.settings.gpus() == Some(gpus.as_slice()));
        stage.settle();
    };
    let broken = Some(CodecVerdict::RecordingFailed);
    hears(&mut stage, card([broken, None, None], Some(VideoCodec::Hevc)));
    assert!(shows(&stage, "Failed"));
    assert_eq!(stage.harness.query_all_by_label("Testing").count(), 2);
    assert_eq!(codec(&stage), VideoCodec::Av1);
    let works = Some(CodecVerdict::Works);
    hears(&mut stage, card([broken, works, works], None));
    assert_eq!(codec(&stage), VideoCodec::Hevc);
}

/// The recorder tests nothing beside a game: a first start then takes what the card offers when the
/// setup ends.
#[test]
fn a_first_start_without_a_test_takes_what_the_card_offers_at_its_end() {
    let mut stage = first_start_on("setup-untested", card([None; 3], None), |_| ());
    let codec = |stage: &Stage| stage.harness.state().settings.settings().recording.codec;
    assert_eq!(stage.harness.query_all_by_label("Not tested").count(), 3);
    assert_eq!(codec(&stage), VideoCodec::Av1);
    press(&mut stage, "Skip");
    assert_eq!(codec(&stage), VideoCodec::Hevc);
}

#[test]
fn a_state_file_from_before_it_shows_none_and_general_shows_it_without_a_change() {
    // What an earlier version wrote names no setup.
    let old: UiState = serde_json::from_str(r#"{"details_open":true}"#).unwrap();
    assert!(old.setup_seen);
    let world = World::new("setup-again");
    world.recorder.serve();
    let mut parts = world.parts();
    parts.machine.refresh_hz = Some(60);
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
    let mut stage = first_start("setup-games");
    press(&mut stage, SET_UP);
    press(&mut stage, "Next");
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

/// A game's own page stands in the setup: nobody leaves for Settings to choose what it clips, and
/// the way on is where it was.
#[test]
fn a_game_is_configured_inside_the_setup_and_the_setup_goes_on() {
    let mut stage = first_start("setup-game-page");
    press(&mut stage, SET_UP);
    press(&mut stage, "Next");
    press(&mut stage, "Next");
    press(&mut stage, "League of Legends");
    assert!(!shows(&stage, "Your games") && shows(&stage, "4 of 5"), "still the setup");
    assert!(shots::save(&mut stage.harness, "setup-4-game").is_ok());
    stage.audit("a game's page in the setup");
    stage.harness.get_by_role_and_label(Role::Tab, "Recording").click();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::RadioButton, "30").click();
    stage.settle();
    let league = bsp_model::game::GameId::new("league-of-legends");
    let own = |stage: &Stage| {
        let settings = stage.harness.state().settings.settings();
        (settings.for_game(&league).recording.frame_rate, settings.recording.frame_rate)
    };
    assert_eq!(own(&stage), (30, 60), "his own value for this game alone");
    let small = vec2(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1]);
    stage.harness.set_size(small);
    stage.settle();
    assert!(shots::save(&mut stage.harness, "setup-small-game").is_ok());
    press(&mut stage, "Back to your games");
    assert!(shows(&stage, "Your games"));
    press(&mut stage, "Next");
    assert!(shows(&stage, "What you can do"));
    press(&mut stage, "Done");
    assert_eq!(stage.page(), Page::Library);
}

#[test]
fn a_game_is_added_inside_the_setup() {
    let mut stage = first_start("setup-add-game");
    press(&mut stage, SET_UP);
    press(&mut stage, "Next");
    press(&mut stage, "Next");
    press(&mut stage, "Add a game");
    assert!(stage.harness.query_by_role_and_label(Role::Heading, "Add a game").is_some());
    assert!(shots::save(&mut stage.harness, "setup-4-add").is_ok());
    stage.harness.key_press(egui::Key::Escape);
    stage.settle();
    assert!(shows(&stage, "Your games"));
}

/// Starting the setup again begins at its own list, not at the game Settings showed last.
#[test]
fn the_setup_started_again_opens_no_game() {
    let world = World::new("setup-again-games");
    world.recorder.serve();
    let parts = world.parts();
    let mut stage = world.start_with(parts);
    stage.settle();
    let league = bsp_model::game::GameId::new("league-of-legends");
    let settings = &mut stage.harness.state_mut().settings;
    ui_settings::quick::open_game(settings, &league, ui_settings::GameTab::AutoClips);
    crate::app::setup::again(stage.harness.state_mut());
    stage.settle();
    press(&mut stage, SET_UP);
    press(&mut stage, "Next");
    press(&mut stage, "Next");
    assert!(shows(&stage, "Your games"));
}

#[test]
fn every_step_fits_the_smallest_window() {
    let mut stage = first_start("setup-small");
    let small = vec2(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1]);
    let steps = [
        ("welcome", SET_UP),
        ("recording", "Next"),
        ("extras", "Next"),
        ("games", "Next"),
        ("tips", "Done"),
    ];
    for (step, on) in steps {
        stage.audit(&format!("the setup, {step}"));
        stage.harness.set_size(small);
        stage.settle();
        assert!(shots::save(&mut stage.harness, &format!("setup-small-{step}")).is_ok());
        press(&mut stage, on);
    }
}

#[test]
fn a_preset_sets_the_picture_and_its_rate_in_one_press() {
    let mut stage = first_start("setup-preset");
    press(&mut stage, SET_UP);
    stage.harness.get_by_role_and_label(Role::RadioButton, "720p, 30 FPS, 5\u{a0}Mbps").click();
    stage.settle();
    let recording = &stage.harness.state().settings.settings().recording;
    let rate = RateControl::Bitrate(Bitrate::from_mbps(5));
    assert_eq!(
        (recording.resolution, recording.frame_rate, recording.rate_control),
        (OutputResolution::Height(720), 30, rate)
    );
    assert_eq!(recording.codec, VideoCodec::Hevc, "the codec is the user's own matter");
    press(&mut stage, "Use recommended");
    assert_eq!(stage.harness.state().settings.settings().recording.frame_rate, 60);
}

#[test]
fn the_welcome_asks_for_the_language_and_speaks_it_at_once() {
    let mut stage = first_start("setup-language");
    stage.harness.get_by_role_and_label(Role::RadioButton, "Deutsch").click();
    stage.settle();
    assert!(shows(&stage, "Erst spielen. Dann clippen."));
    let choice = stage.harness.state().settings.settings().general.language;
    assert_eq!(choice, LanguageChoice::Of(Language::of_tag("de").unwrap()));
    stage.harness.get_by_role_and_label(Role::RadioButton, "English").click();
    stage.settle();
    assert!(shows(&stage, "Play first. Clip it after."));
}

#[test]
fn a_new_clips_folder_and_its_free_space_show_on_the_page_at_once() {
    let folder = std::path::PathBuf::from(r"C:\New clips");
    let picked = folder.clone();
    let mut stage = first_start_on("setup-folder", card(ALL_WORK, None), |parts| {
        parts.pick_folder = Box::new(move |_, _| {
            let (answer, answered) = std::sync::mpsc::channel();
            answer.send(PickedFolder::Chosen(picked.clone())).unwrap();
            answered
        });
        parts.free_space =
            |folder| Ok(ByteSize::from_gib(if folder.ends_with("New clips") { 100 } else { 612 }));
    });
    press(&mut stage, SET_UP);
    press(&mut stage, "Next");
    let free = |stage: &Stage, gb: &str| shows(stage, &format!("{gb} GB free on this drive."));
    assert!(free(&stage, "612"), "the drive of the folder in use is read");
    press(&mut stage, "Change the clips folder");
    stage.settle();
    assert!(shows(&stage, &folder.display().to_string()), "the row names the new folder");
    assert!(free(&stage, "100"), "and the head its drive");
}

#[test]
fn the_codec_row_names_the_other_codecs_that_work() {
    let mut stage = first_start("setup-codecs");
    press(&mut stage, SET_UP);
    assert!(shows(&stage, "Recommended. Also AV1, H.264."));
    press(&mut stage, "Back");
    stage.harness.get_by_role_and_label(Role::RadioButton, "Español").click();
    stage.settle();
    press(&mut stage, "Continuar");
    assert!(shots::save(&mut stage.harness, "setup-2-codecs-es").is_ok());
    assert!(shows(&stage, "Recomendado. También AV1, H.264."));
    let failed = [Some(CodecVerdict::RecordingFailed), ALL_WORK[1], ALL_WORK[2]];
    let mut stage = first_start_on("setup-codecs-one", card(failed, None), |_| ());
    press(&mut stage, SET_UP);
    assert!(shows(&stage, "Recommended. Also H.264."), "a broken one is not offered");
}

#[test]
fn an_info_mark_explains_a_setting_after_a_click() {
    let mut stage = first_start("setup-info");
    press(&mut stage, SET_UP);
    press(&mut stage, "What is this: Codec");
    assert!(shots::save(&mut stage.harness, "setup-2-info").is_ok());
    let says =
        |stage: &Stage| stage.harness.query_by_label_contains("H.264 plays everywhere").is_some();
    assert!(says(&stage));
    press(&mut stage, "What is this: Codec");
    assert!(!says(&stage), "the next click puts it away");
}

#[test]
fn the_disk_fills_the_place_two_columns_leave_empty() {
    // Windows did not name the RAM: three parts.
    let mut stage =
        first_start_on("setup-disk", card(ALL_WORK, None), |parts| parts.machine.memory = None);
    press(&mut stage, SET_UP);
    stage.harness.set_size(egui::vec2(720.0, 480.0));
    stage.settle();
    assert!(stage.harness.query_by_label_contains("Disk: ").is_some());
}

#[test]
fn the_last_page_shows_what_matches_does_only_where_it_is_installed() {
    const PHONE: &str = "Send it to your phone. Scan a code and the video is there.";
    let last = |name: &str, found| {
        let mut stage =
            first_start_on(name, card(ALL_WORK, None), |parts| parts.addons.found = found);
        press(&mut stage, SET_UP);
        for _ in 0..3 {
            press(&mut stage, "Next");
        }
        stage
    };
    assert!(!shows(&last("setup-no-matches", Vec::new()), PHONE));
    let matches = super::addons_walkthrough::found("matches", "Matches", bsp_addon::CONTRACT);
    let mut stage = last("setup-matches", vec![matches]);
    assert!(shows(&stage, PHONE));
    assert!(shots::save(&mut stage.harness, "setup-5-matches").is_ok());
}

#[test]
fn the_ram_says_when_the_buffer_is_better_in_it_and_when_on_the_ssd() {
    let mut stage = first_start("setup-ram");
    press(&mut stage, SET_UP);
    press(&mut stage, "What is this: RAM");
    assert!(shots::save(&mut stage.harness, "setup-2-ram").is_ok());
    for said in ["RAM is better with 32 GB or more", "The SSD is better with 16 GB or less"] {
        assert!(stage.harness.query_by_label_contains(said).is_some(), "{said}");
    }
}
