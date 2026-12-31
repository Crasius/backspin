//! The first start: the welcome with the language, the key that saves a clip and the codec test at
//! work; this PC with the settings that suit it, taken already, and the presets; the sound, the
//! clips' folder and the app; the games with the one step two of them need; and what the app does. It
//! does not come back once it was finished or skipped; a user who has used Backspin before never
//! sees it, and General shows it again without changing what he chose.

use bsp_i18n::Language;
use bsp_model::clip::VideoCodec;
use bsp_model::control::codec_test::{CodecTests, CodecVerdict};
use bsp_model::control::{CodecSupport, EncodeSupport, GpuInfo};
use bsp_model::settings::{
    BufferStorage, Hotkey, HotkeyAction, LanguageChoice, OutputResolution, RateControl, RatePreset,
    Settings, Theme,
};
use bsp_model::units::ByteSize;
use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::kittest::Queryable;
use ui_base::platform::PickedFolder;
use ui_theme::test_support::shots;

use super::{Stage, World, clips};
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

/// Picks `language` in the welcome's list, whose name in the language in use is `list`.
fn pick_language(stage: &mut Stage, list: &str, language: &str) {
    stage.harness.get_by_role_and_label(Role::ComboBox, list).click();
    stage.settle();
    assert!(shots::save(&stage.harness, &format!("setup-1-list-{list}")).is_ok());
    stage.harness.get_by_role_and_label(Role::MenuItemCheckBox, language).click();
    stage.settle();
}

fn shows(stage: &Stage, label: &str) -> bool {
    stage.harness.query_by_label(label).is_some()
}

#[test]
fn the_first_start_sets_the_app_up_and_ends_in_the_library_for_good() {
    let mut stage = first_start("setup-first");
    assert_eq!(stage.harness.query_all_by_label("Works").count(), 3, "the codec test ran");
    assert!(shots::save(&stage.harness, "setup-1-welcome").is_ok());
    press(&mut stage, SET_UP);
    assert!(shows(&stage, "Your PC"));
    assert!(!shows(&stage, "Use recommended"), "it is as recommended already");
    let recording = &stage.harness.state().settings.settings().recording;
    let rate = RateControl::Preset(RatePreset::Balanced);
    assert_eq!(
        (recording.codec, recording.frame_rate, recording.rate_control),
        (VideoCodec::Hevc, 60, rate)
    );
    let is_held = |stage: &Stage| ui_settings::quick::is_held(&stage.harness.state().settings);
    assert!(!is_held(&stage), "a game runs, yet nothing waits for an Apply the setup has not");
    assert_eq!(recording.buffer_storage, BufferStorage::Memory, "32 GB hold it with ease");
    assert!(shows(&stage, "Processor: AMD Ryzen 7 7800X3D") && shows(&stage, "RAM: 32\u{a0}GB"));
    assert!(stage.harness.query_by_label_contains("Disk: ").is_none(), "one line is full");
    assert!(shots::save(&stage.harness, "setup-2-recording").is_ok());
    press(&mut stage, "Next");
    assert!(shows(&stage, "Hotkeys, sound and clips"));
    assert!(shots::save(&stage.harness, "setup-3-extras").is_ok());
    press(&mut stage, "Next");
    assert!(shows(&stage, "Your games"));
    assert!(shots::save(&stage.harness, "setup-4-games").is_ok());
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
    assert!(shots::save(&stage.harness, "setup-5-tips").is_ok());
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
    let stage = first_start_on("setup-pc", gpus, |parts| parts.machine.refresh_hz = Some(60));
    assert!(shows(&stage, "Failed") && shows(&stage, "Not on this card"));
    assert!(shots::save(&stage.harness, "setup-1-failed").is_ok());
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
    world.recorder.set_gpus(card(ALL_WORK, None));
    world.recorder.serve();
    let mut settings = Settings::default();
    settings.recording.frame_rate = 144;
    world.write_settings(&settings);
    let mut parts = world.parts();
    parts.machine.refresh_hz = Some(60);
    let mut stage = world.start_with(parts);
    stage.until("the recorder's GPUs", |app| app.settings.gpus().is_some());
    stage.settle();
    assert!(!shows(&stage, SET_UP));
    stage.open(Page::Settings(Section::General));
    press(&mut stage, "Start the setup");
    press(&mut stage, SET_UP);
    let rate = |stage: &Stage| stage.harness.state().settings.settings().recording.frame_rate;
    assert_eq!(rate(&stage), 144, "his value stays");
    assert!(shows(&stage, "Recommended: 60.") && shows(&stage, "Recommended: HEVC."));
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
    assert!(shots::save(&stage.harness, "setup-3-dota").is_ok());
    press(&mut stage, "Set up Counter-Strike 2");
    let installed = &stage.harness.state().settings.settings().integrations.installed;
    assert_eq!(installed.len(), 2);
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
        assert!(shots::save(&stage.harness, &format!("setup-small-{step}")).is_ok());
        press(&mut stage, on);
    }
}

#[test]
fn a_preset_sets_the_picture_and_its_rate_in_one_press() {
    let mut stage = first_start("setup-preset");
    press(&mut stage, SET_UP);
    stage.harness.get_by_role_and_label(Role::RadioButton, "720p, 60 FPS, 8\u{a0}Mbps").click();
    stage.settle();
    let recording = &stage.harness.state().settings.settings().recording;
    let rate = RateControl::Preset(RatePreset::Balanced);
    assert_eq!(
        (recording.resolution, recording.frame_rate, recording.rate_control),
        (OutputResolution::Height(720), 60, rate)
    );
    assert_eq!(recording.codec, VideoCodec::Hevc, "the codec is the user's own matter");
    press(&mut stage, "Use recommended");
    let resolution = stage.harness.state().settings.settings().recording.resolution;
    assert_eq!(resolution, OutputResolution::Native);
}

#[test]
fn the_welcome_asks_for_the_language_and_speaks_it_at_once() {
    let mut stage = first_start("setup-language");
    pick_language(&mut stage, "Language", "Deutsch");
    assert!(shows(&stage, "Erst spielen. Dann clippen."));
    let choice = stage.harness.state().settings.settings().general.language;
    assert_eq!(choice, LanguageChoice::Of(Language::of_tag("de").unwrap()));
    pick_language(&mut stage, "Sprache", "English");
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
    pick_language(&mut stage, "Language", "Español");
    press(&mut stage, "Continuar");
    assert!(shots::save(&stage.harness, "setup-2-codecs-es").is_ok());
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
    assert!(shots::save(&stage.harness, "setup-2-info").is_ok());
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
fn the_ram_says_when_the_buffer_is_better_in_it_and_when_on_the_ssd() {
    let mut stage = first_start("setup-ram");
    press(&mut stage, SET_UP);
    press(&mut stage, "What is this: RAM");
    assert!(shots::save(&stage.harness, "setup-2-ram").is_ok());
    for said in ["RAM is better with 32 GB or more", "The SSD is better with 16 GB or less"] {
        assert!(stage.harness.query_by_label_contains(said).is_some(), "{said}");
    }
}

/// Every step in German, dark and light, for the eye.
#[test]
#[ignore = "shots: draws every step in German, dark and light; run with BSP_SHOTS set and --ignored"]
fn every_step_in_german_in_both_palettes() {
    for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let world = World::new("setup-board");
        let mut settings = Settings::default();
        settings.storage.clips_folder = Some(r"D:\Clips".into());
        world.write_settings(&settings);
        world.recorder.set_gpus(card(ALL_WORK, None));
        world.recorder.serve();
        let mut parts = world.parts();
        parts.ui_state.value.setup_seen = false;
        parts.language = Language::of_tag("de").unwrap();
        let mut stage = world.start_with(parts);
        stage.until("the recorder's GPUs", |app| app.settings.gpus().is_some());
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.settle();
        for step in ["1-welcome", "2-recording", "3-extras", "4-games", "5-tips"] {
            assert!(shots::save(&stage.harness, &format!("de-{name}-{step}")).is_ok());
            press(&mut stage, if step == "5-tips" { "Fertig" } else { "Weiter" });
        }
    }
}

/// Regression: the values were worked out for the size a monitor is taken to have before one is known.
#[test]
fn the_values_follow_the_real_monitor_also_when_the_test_ends_on_the_welcome() {
    let mut stage = first_start_on("setup-2160", card([None; 3], Some(VideoCodec::Av1)), |_| ());
    let window = stage.harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default();
    window.monitor_size = Some(vec2(3840.0, 2160.0));
    stage.world.recorder.set_gpus(card(ALL_WORK, None));
    let codec = |app: &crate::app::App| app.settings.settings().recording.codec;
    stage.until("the values", move |app| codec(app) == VideoCodec::Hevc);
    let resolution = stage.harness.state().settings.settings().recording.resolution;
    assert_eq!(resolution, OutputResolution::Height(1440));
}

/// Regression: a value the user chose while the test ran was taken for untouched where it is the default.
#[test]
fn what_the_user_chose_while_the_test_ran_stays() {
    let testing = card([None; 3], Some(VideoCodec::Av1));
    let mut stage = first_start_on("setup-chosen", testing, |_| ());
    press(&mut stage, SET_UP);
    for storage in ["RAM", "SSD"] {
        stage.harness.get_by_role_and_label(Role::RadioButton, storage).click();
        stage.settle();
    }
    stage.world.recorder.set_gpus(card(ALL_WORK, None));
    let codec = |app: &crate::app::App| app.settings.settings().recording.codec;
    stage.until("the values", move |app| codec(app) == VideoCodec::Hevc);
    let storage = stage.harness.state().settings.settings().recording.buffer_storage;
    assert_eq!(storage, BufferStorage::Ssd);
}

/// Regression: the end of a setup opened again applied a change that waited for the user's Apply,
/// which empties the replay buffer of the running game.
#[test]
fn opened_again_it_leaves_a_change_that_waits_for_apply() {
    let world = World::new("setup-again-held");
    world.recorder.set_gpus(card(ALL_WORK, None));
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage.open(Page::Settings(Section::Recording));
    stage.harness.get_by_role_and_label(Role::RadioButton, "120").click();
    stage.settle();
    let is_held = |stage: &Stage| ui_settings::quick::is_held(&stage.harness.state().settings);
    assert!(is_held(&stage));
    stage.open(Page::Settings(Section::General));
    press(&mut stage, "Start the setup");
    press(&mut stage, "Skip");
    assert!(is_held(&stage), "it waits as before");
    assert_eq!(stage.page(), Page::Settings(Section::General));
}

#[test]
fn a_card_that_records_nothing_gets_no_recommendation() {
    let broken = card([Some(CodecVerdict::RecordingFailed); 3], None);
    let mut stage = first_start_on("setup-none", broken, |_| ());
    press(&mut stage, SET_UP);
    assert!(stage.harness.query_by_label_contains("We recommend").is_none());
    assert!(!shows(&stage, "Use recommended"));
    stage.check_frame();
}

/// Regression: a card without an encoder counted as one nobody knows, and got the values of a guess.
/// Those a card brings after the setup must not apply what the user has waiting for Apply by then.
#[test]
fn a_card_without_an_encoder_changes_nothing_and_a_late_one_applies_nothing_of_the_user() {
    let mut none = card([None; 3], None);
    none[0].encode = EncodeSupport::default();
    let mut stage = first_start_on("setup-no-encoder", none, |_| ());
    press(&mut stage, SET_UP);
    assert!(!shows(&stage, "Use recommended"));
    assert!(stage.harness.query_by_label_contains("We recommend").is_none());
    press(&mut stage, "Skip");
    let recording = |stage: &Stage| stage.harness.state().settings.settings().recording;
    assert_eq!(recording(&stage), Settings::default().recording);
    stage.open(Page::Settings(Section::Recording));
    stage.harness.get_by_role_and_label(Role::RadioButton, "120").click();
    stage.settle();
    let is_held = |stage: &Stage| ui_settings::quick::is_held(&stage.harness.state().settings);
    assert!(is_held(&stage), "a game runs");
    stage.world.recorder.set_gpus(card(ALL_WORK, None));
    let codec = |app: &crate::app::App| app.settings.settings().recording.codec;
    stage.until("the values", move |app| codec(app) == VideoCodec::Hevc);
    assert!(is_held(&stage), "it waits for the user's Apply");
    assert_eq!(recording(&stage).frame_rate, 120);
}

/// Regression: a setup closed in the middle took its values anew over what the user had chosen, where
/// that is the default.
#[test]
fn a_setup_closed_in_the_middle_begins_again_and_keeps_what_was_chosen() {
    let mut stage = first_start("setup-closed");
    press(&mut stage, SET_UP);
    let world = stage.into_world();
    let mut parts = world.parts();
    let recording = &mut parts.settings.settings.recording;
    let taken = (recording.codec, recording.buffer_storage);
    assert_eq!(taken, (VideoCodec::Hevc, BufferStorage::Memory), "saved so far");
    (recording.codec, recording.buffer_storage) = (VideoCodec::Av1, BufferStorage::Ssd);
    assert_eq!(*recording, Settings::default().recording, "back at every default");
    parts.ui_state.value.setup_seen = false;
    let mut again = world.start_with(parts);
    again.until("the recorder's GPUs", |app| app.settings.gpus().is_some());
    again.settle();
    assert!(shows(&again, SET_UP), "it begins again");
    let recording = again.harness.state().settings.settings().recording;
    assert_eq!(recording, Settings::default().recording, "the defaults, and chosen");
}

#[test]
fn the_setup_takes_other_hotkeys_on_the_welcome_and_on_their_page() {
    let mut stage = first_start("setup-keys");
    let bind = |stage: &mut Stage, name: &str, key: Key| {
        stage.harness.get_by_role_and_label(Role::Button, name).click();
        stage.settle();
        stage.harness.key_press(key);
        stage.settle();
    };
    let label = |stage: &Stage, action: HotkeyAction| {
        let hotkeys = &stage.harness.state().settings.settings().hotkeys;
        hotkeys.binding(action).map(Hotkey::label)
    };
    bind(&mut stage, "Save clip", Key::F9);
    assert!(shows(&stage, "Start or stop recording already uses F9."), "it says why");
    assert!(shots::save(&stage.harness, "setup-1-key-taken").is_ok());
    assert_eq!(label(&stage, HotkeyAction::SaveClip).as_deref(), Some("F8"));
    bind(&mut stage, "Save clip", Key::F6);
    assert_eq!(label(&stage, HotkeyAction::SaveClip).as_deref(), Some("F6"));
    press(&mut stage, SET_UP);
    press(&mut stage, "Next");
    bind(&mut stage, "Bookmark", Key::F7);
    assert_eq!(label(&stage, HotkeyAction::Bookmark).as_deref(), Some("F7"));
}

/// Regression: the bar of what the clips take left no room for the words of its row.
#[test]
fn the_space_the_clips_take_stands_under_the_words_of_its_row() {
    let world = World::new("setup-space");
    world.write_clips(&clips::rounds(1..=3));
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage.open(Page::Settings(Section::General));
    press(&mut stage, "Start the setup");
    press(&mut stage, SET_UP);
    press(&mut stage, "Next");
    assert_eq!(stage.harness.query_all_by_label_contains(" used").count(), 2, "both budgets");
    assert_eq!(stage.harness.query_all_by_role(Role::Meter).count(), 0);
    assert!(shots::save(&stage.harness, "setup-3-space").is_ok());
}
