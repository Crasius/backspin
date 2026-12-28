//! Walkthroughs of what the recorder's codec test shows: each codec's state in the Codec list, the
//! user's own test there, the row's line about a codec that is broken on this card, and that
//! nothing on the page moves meanwhile.

use bsp_ipc::{Command, Notice};
use bsp_model::clip::VideoCodec::{self, Av1, H264, Hevc};
use bsp_model::control::codec_test::CodecTests;
use bsp_model::control::codec_test::CodecVerdict::{self, PlaybackFailed, RecordingFailed, Works};
use bsp_model::control::{CodecSupport, EncodeSupport, GpuInfo};
use bsp_model::settings::{GameField, GpuChoice, Settings};
use bsp_model::units::ByteSize;
use egui::accesskit::Role;
use egui::{Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::Settle as _;
use super::own::{cs2, open_tab};
use super::{Scratch, State, harness, press, rect_of, saved, search, settle, show_page, shows};
use crate::Page;

const AREA: Vec2 = vec2(1228.0, 916.0);
const SMALL: Vec2 = vec2(508.0, 560.0);
const BROKEN: &str = "AV1 is broken here, recording in HEVC.";
const HINT: &str = "AV1 makes the smallest files. H.264 plays everywhere.";
const START: &str = "Test codecs";

fn tests(verdicts: [Option<CodecVerdict>; 3], running: Option<VideoCodec>) -> CodecTests {
    let [av1, hevc, h264] = verdicts;
    CodecTests { av1, hevc, h264, running }
}

/// The recorder's list with one card that offers every codec, as its test left them.
fn card(tests: CodecTests) -> Notice {
    Notice::Gpus(vec![GpuInfo {
        luid: 1,
        name: "NVIDIA GeForce RTX 5090".to_owned(),
        dedicated_memory: ByteSize::from_gib(32),
        driver: 7,
        is_default: true,
        encode: EncodeSupport {
            av1: CodecSupport::TenBit,
            hevc: CodecSupport::TenBit,
            h264: CodecSupport::EightBit,
            tests,
            ..EncodeSupport::default()
        },
    }])
}

fn hears(harness: &mut Harness<'_, State>, tests: CodecTests) {
    harness.state_mut().page_mut().on_notice(&card(tests));
    harness.run_settled();
}

/// The open list: each codec's word at the right, `None` for one that was not tested.
fn states(harness: &Harness<'_, State>) -> Vec<(String, Option<String>)> {
    let items = harness.query_all_by_role(Role::MenuItemCheckBox);
    let state = |node: egui_kittest::Node<'_>| {
        let node = node.accesskit_node();
        (node.label().unwrap_or_default(), node.description())
    };
    items.map(state).collect()
}

fn said(words: [Option<&str>; 3]) -> Vec<(String, Option<String>)> {
    let codecs = ["AV1", "HEVC", "H.264"].into_iter();
    codecs.zip(words).map(|(codec, word)| (codec.to_owned(), word.map(str::to_owned))).collect()
}

fn shot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    let picture = shots::save(harness, name);
    assert!(picture.is_ok(), "{name}: {picture:?}");
}

/// What the page asked of the recorder's codec test.
fn asked(harness: &Harness<'_, State>) -> Vec<Command> {
    let sent = harness.state().link.sent.borrow();
    sent.iter().filter(|command| matches!(command, Command::TestCodecs { .. })).cloned().collect()
}

/// Nothing on the page moves from the first look through a test to a broken codec, and the list
/// keeps its place and its size while the results come in.
#[test]
fn the_list_tests_and_shows_each_result_without_moving_anything() {
    for (size, name) in [(AREA, "wide"), (SMALL, "small")] {
        let scratch = Scratch::new(&format!("codec-test-list-{name}"));
        let mut harness = harness(&scratch, Settings::default(), size);
        hears(&mut harness, CodecTests::default());
        let places = |harness: &Harness<'_, State>| {
            [(Role::ComboBox, "Codec"), (Role::Label, "Frame rate"), (Role::ComboBox, "Resolution")]
                .map(|(role, label)| rect_of(harness, role, label))
        };
        let first = places(&harness);
        press(&mut harness, Role::ComboBox, "Codec");
        harness.run_settled();
        assert_eq!(states(&harness), said([None, Some("Recommended"), None]));
        let list = |harness: &Harness<'_, State>| -> [Rect; 2] {
            [(Role::MenuItemCheckBox, "AV1"), (Role::MenuItem, START)]
                .map(|(role, label)| rect_of(harness, role, label))
        };
        let open = list(&harness);

        press(&mut harness, Role::MenuItem, START);
        harness.run_settled();
        assert_eq!(asked(&harness), [Command::TestCodecs { gpu: None }]);
        hears(&mut harness, tests([Some(RecordingFailed), None, None], Some(Hevc)));
        assert_eq!(states(&harness), said([Some("broken"), Some("being tested"), None]));
        assert_eq!((places(&harness), list(&harness)), (first, open), "while it runs, {name}");
        shot(&mut harness, &format!("codec-test-running-{name}"));
        // The test under way is not asked for again.
        press(&mut harness, Role::MenuItem, START);
        harness.run_settled();
        assert_eq!(asked(&harness).len(), 1);

        hears(&mut harness, tests([Some(RecordingFailed), Some(Works), Some(Works)], None));
        let wanted = [Some("broken"), Some("Recommended"), Some("works")];
        assert_eq!(states(&harness), said(wanted));
        assert_eq!((places(&harness), list(&harness)), (first, open), "with the results, {name}");
        assert!(shows(&harness, BROKEN), "{name}");
        shot(&mut harness, &format!("codec-test-broken-{name}"));
    }
}

#[test]
fn a_broken_codec_stays_the_setting_and_its_line_goes_once_a_test_passes() {
    let scratch = Scratch::new("codec-test-line");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    hears(&mut harness, tests([Some(PlaybackFailed), Some(Works), Some(Works)], None));
    assert!(shows(&harness, BROKEN) && !shows(&harness, HINT));
    assert_eq!(harness.state().page().settings().recording.codec, Av1);
    shot(&mut harness, "codec-test-line");
    hears(&mut harness, tests([Some(RecordingFailed); 3], None));
    assert!(shows(&harness, "No codec works. Update the driver."));
    hears(&mut harness, tests([Some(Works); 3], None));
    assert!(shows(&harness, HINT) && !shows(&harness, BROKEN));

    // A codec is still picked from the list, which closes with it.
    press(&mut harness, Role::ComboBox, "Codec");
    harness.run_settled();
    press(&mut harness, Role::MenuItemCheckBox, "H.264");
    settle(&mut harness);
    assert_eq!(saved(&scratch).recording.codec, H264);
    assert_eq!(states(&harness), []);
}

/// Regression: a game with a codec of its own that failed was warned of nowhere.
#[test]
fn a_games_page_says_that_its_own_codec_is_broken() {
    let mut settings = super::own::settings();
    settings.recording.codec = H264;
    let mut own = settings.clone();
    own.recording.codec = Av1;
    settings.per_game.set(&cs2(), GameField::Codec, &own);
    let scratch = Scratch::new("codec-test-own");
    let mut harness = harness(&scratch, settings, AREA);
    hears(&mut harness, tests([Some(RecordingFailed), Some(Works), Some(Works)], None));
    assert!(!shows(&harness, BROKEN), "the default records H.264");
    show_page(&mut harness, Page::Games);
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    assert!(shows(&harness, BROKEN));
    shot(&mut harness, "codec-test-game");
}

/// Regression: the test took the card from the settings file, which keeps the old one while a
/// running game holds the change back.
#[test]
fn the_card_on_the_page_is_tested_and_the_search_finds_the_test() {
    let scratch = Scratch::new("codec-test-card");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    let chosen = GpuChoice { name: Some("NVIDIA GeForce RTX 5090".to_owned()), luid: 1 };
    harness.state_mut().page_mut().draft.general.gpu = Some(chosen.clone());
    hears(&mut harness, CodecTests::default());
    search(&mut harness, "test driver");
    harness.run_settled();
    press(&mut harness, Role::ComboBox, "Codec");
    harness.run_settled();
    press(&mut harness, Role::MenuItem, START);
    harness.run_settled();
    assert_eq!(asked(&harness), [Command::TestCodecs { gpu: Some(chosen) }]);
}

/// Before a recorder named the card there is nobody to test, and the list still offers the codecs.
#[test]
fn without_a_recorder_the_test_cannot_be_started() {
    let scratch = Scratch::new("codec-test-offline");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    press(&mut harness, Role::ComboBox, "Codec");
    harness.run_settled();
    let start = harness.get_by_role_and_label(Role::MenuItem, START);
    assert!(start.accesskit_node().is_disabled());
    assert!(states(&harness).iter().all(|(_, word)| word.is_none()), "no card to recommend for");
}

/// German is the longest: its line and its states fit beside the list.
#[test]
fn the_results_read_in_german() {
    bsp_i18n::set_language(bsp_i18n::Language::of_tag("de").unwrap());
    let scratch = Scratch::new("codec-test-german");
    let mut harness = harness(&scratch, Settings::default(), SMALL);
    hears(&mut harness, tests([Some(RecordingFailed), Some(Works), None], Some(H264)));
    assert!(shows(&harness, "AV1 ist hier defekt, Aufnahme in HEVC."));
    press(&mut harness, Role::ComboBox, "Codec");
    harness.run_settled();
    assert_eq!(
        states(&harness),
        said([Some("defekt"), Some("funktioniert"), Some("wird getestet")])
    );
    shot(&mut harness, "codec-test-german");
}
