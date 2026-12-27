//! Walkthroughs of the Codec test row: what it says before, while and after a test, the way out
//! when a codec in use fails (the default's or a game's own), the graphics card it tests, and that
//! nothing on the page moves meanwhile.

use std::sync::{Condvar, Mutex};

use bsp_ipc::{CodecCheck, CodecVerdict};
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{GameField, GpuChoice, Settings};
use egui::accesskit::Role;
use egui::{Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::Settle as _;
use super::own::{cs2, open_tab, status};
use super::{Scratch, State, build, draw, press, rect_of, saved, settle, show_page, shows};
use crate::logic::fields::Field;
use crate::save::When;
use crate::{CodecProbe, Page};

const AREA: Vec2 = vec2(1228.0, 916.0);
const BEFORE: &str = "Records and plays back a short test.";
const FAILED: &str = "HEVC failed. Update the driver.";
const FAILED_IN_CS2: &str = "HEVC failed. Counter-Strike 2 records in it.";
const TEST: &str = "Test the codecs";

/// The page on `settings` in a window of `size` with `probe` behind the row.
fn page(
    scratch: &Scratch,
    settings: Settings,
    size: Vec2,
    probe: CodecProbe,
) -> Harness<'static, State> {
    let frame = move |ui: &mut egui::Ui, state: &mut State| {
        state.check_codec = probe;
        draw(ui, state);
    };
    let mut harness = build(Harness::builder(), scratch, settings, size, frame);
    harness.run_settled();
    harness
}

fn recording_in(codec: VideoCodec) -> Settings {
    let mut settings = super::own::settings();
    settings.recording.codec = codec;
    settings
}

/// AV1 for every game and HEVC as Counter-Strike 2's own codec.
fn hevc_in_cs2() -> Settings {
    let mut settings = recording_in(VideoCodec::Av1);
    let own = recording_in(VideoCodec::Hevc);
    settings.per_game.set(&cs2(), GameField::Codec, &own);
    settings
}

fn test(harness: &mut Harness<'_, State>) {
    press(harness, Role::Button, TEST);
    settle(harness);
    harness.run_settled();
}

/// A driver as a GTX 1660 Super had it: HEVC offered and broken, no AV1 on the card.
#[expect(clippy::unnecessary_wraps, reason = "the probe's shape")]
fn broken_hevc(check: &CodecCheck) -> Option<CodecVerdict> {
    Some(match check.codec {
        VideoCodec::Av1 => CodecVerdict::Missing,
        VideoCodec::Hevc => CodecVerdict::RecordingFailed,
        VideoCodec::H264 => CodecVerdict::Works,
    })
}

#[test]
fn a_codec_in_use_that_fails_is_said_and_one_click_takes_the_one_that_works() {
    let scratch = Scratch::new("codec-check-failed");
    let mut harness = page(&scratch, recording_in(VideoCodec::Hevc), AREA, broken_hevc);
    assert!(shows(&harness, BEFORE));
    test(&mut harness);
    assert!(shows(&harness, FAILED));
    let picture = shots::save(&mut harness, "codec-check-failed");
    assert!(picture.is_ok(), "{picture:?}");

    press(&mut harness, Role::Button, "Use H.264");
    settle(&mut harness);
    assert_eq!(saved(&scratch).recording.codec, VideoCodec::H264);
    assert!(shows(&harness, "Failed: HEVC. Works: H.264. Not on this card: AV1."));
}

#[test]
fn a_card_whose_codecs_all_work_says_so_without_a_warning() {
    let scratch = Scratch::new("codec-check-works");
    let works: CodecProbe = |_| Some(CodecVerdict::Works);
    let mut harness = page(&scratch, recording_in(VideoCodec::Hevc), AREA, works);
    test(&mut harness);
    assert!(shows(&harness, "Works: AV1, HEVC, H.264."));
    assert!(harness.query_by_label("Use H.264").is_none());
}

#[test]
fn a_test_that_could_not_run_blames_no_codec() {
    let scratch = Scratch::new("codec-check-none");
    let mut harness = page(&scratch, recording_in(VideoCodec::Hevc), AREA, |_| None);
    test(&mut harness);
    assert!(shows(&harness, "The test could not start."));
    assert!(!shows(&harness, FAILED));
}

#[test]
fn another_graphics_card_makes_the_results_void() {
    let scratch = Scratch::new("codec-check-card");
    let mut harness = page(&scratch, recording_in(VideoCodec::Hevc), AREA, broken_hevc);
    test(&mut harness);
    assert!(shows(&harness, FAILED));
    let other = GpuChoice { name: Some("Another card".to_owned()), luid: 9 };
    harness.state_mut().page_mut().draft.general.gpu = Some(other);
    harness.run_settled();
    assert!(!shows(&harness, FAILED), "that was the other card");
    assert!(shows(&harness, BEFORE));
}

/// Regression: the test took the card from the settings file, which keeps the old one while a
/// running game holds the change back, and showed the old card's results for the new one.
#[test]
fn the_card_on_the_page_is_tested_while_a_game_holds_the_change_back() {
    let only_the_new_card: CodecProbe = |check| {
        let is_new = check.gpu.as_ref().is_some_and(|gpu| gpu.luid == 9);
        is_new.then_some(CodecVerdict::Works)
    };
    let scratch = Scratch::new("codec-check-held");
    let mut harness = page(&scratch, recording_in(VideoCodec::Hevc), AREA, only_the_new_card);
    status(&mut harness, Some(&cs2()));
    let other = GpuChoice { name: Some("New card".to_owned()), luid: 9 };
    let page = harness.state_mut().page_mut();
    page.draft.general.gpu = Some(other);
    page.commit(Field::Gpu, When::Now, 0.0);
    harness.run_settled();
    test(&mut harness);
    assert_eq!(saved(&scratch).general.gpu, None, "the change waits for Apply");
    assert!(shows(&harness, "Works: AV1, HEVC, H.264."));
}

/// Regression: a game with a codec of its own that failed was warned of nowhere.
#[test]
fn a_games_own_codec_that_fails_is_said_on_recording_and_replaced_there() {
    let scratch = Scratch::new("codec-check-own");
    let hevc_only_fails: CodecProbe = |check| {
        let fails = check.codec == VideoCodec::Hevc;
        Some(if fails { CodecVerdict::PlaybackFailed } else { CodecVerdict::Works })
    };
    let mut harness = page(&scratch, hevc_in_cs2(), AREA, hevc_only_fails);
    test(&mut harness);
    assert!(shows(&harness, FAILED_IN_CS2));
    press(&mut harness, Role::Button, "Use AV1");
    settle(&mut harness);
    let own = saved(&scratch).for_game(&cs2());
    assert_eq!(own.recording.codec, VideoCodec::Av1);
    assert!(!shows(&harness, FAILED_IN_CS2));
}

#[test]
fn a_games_page_warns_of_its_own_codec_and_changes_only_that_game() {
    let scratch = Scratch::new("codec-check-game");
    let mut harness = page(&scratch, hevc_in_cs2(), AREA, broken_hevc);
    show_page(&mut harness, Page::Games);
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    test(&mut harness);
    assert!(shows(&harness, FAILED));
    let picture = shots::save(&mut harness, "codec-check-game");
    assert!(picture.is_ok(), "{picture:?}");
    press(&mut harness, Role::Button, "Use H.264");
    settle(&mut harness);
    let settings = saved(&scratch);
    assert_eq!(settings.for_game(&cs2()).recording.codec, VideoCodec::H264);
    assert_eq!(settings.recording.codec, VideoCodec::Av1, "the default stays");
}

/// Where [`gated`] stands: it waits before HEVC until the test lets it go on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gate {
    Closed,
    /// AV1's result is out and the probe waits.
    Reached,
    Open,
}

static GATE: (Mutex<Gate>, Condvar) = (Mutex::new(Gate::Closed), Condvar::new());

fn set_gate(to: Gate) {
    *GATE.0.lock().unwrap() = to;
    GATE.1.notify_all();
}

/// Blocks until the gate stands at `at`.
fn await_gate(at: Gate) {
    let gate = GATE.0.lock().unwrap();
    drop(GATE.1.wait_while(gate, |gate| *gate != at).unwrap());
}

fn gated(check: &CodecCheck) -> Option<CodecVerdict> {
    if check.codec == VideoCodec::Hevc {
        set_gate(Gate::Reached);
        await_gate(Gate::Open);
    }
    broken_hevc(check)
}

/// The rects of the Codec row's list, of Test and of the row under them.
fn places(harness: &Harness<'_, State>) -> [Rect; 3] {
    [(Role::ComboBox, "Codec"), (Role::Button, TEST), (Role::Label, "Frame rate")]
        .map(|(role, label)| rect_of(harness, role, label))
}

/// Test keeps the edges of the list above it, and nothing moves while results come in, a codec in
/// use fails and the way out is taken; the way out stands right beside Test.
#[test]
fn nothing_moves_from_the_first_look_to_the_way_out() {
    for size in [AREA, vec2(508.0, 560.0)] {
        set_gate(Gate::Closed);
        let scratch = Scratch::new("codec-check-still");
        let mut harness = page(&scratch, recording_in(VideoCodec::Hevc), size, gated);
        let first = places(&harness);
        let [codec, button, _] = first;
        assert_eq!((button.left(), button.right()), (codec.left(), codec.right()), "{size:?}");

        press(&mut harness, Role::Button, TEST);
        harness.step();
        await_gate(Gate::Reached);
        harness.step();
        assert!(shows(&harness, "Testing HEVC. Not on this card: AV1."), "{size:?}");
        assert_eq!(places(&harness), first, "while it runs, {size:?}");
        set_gate(Gate::Open);
        harness.run_settled();
        assert!(shows(&harness, FAILED));
        assert_eq!(places(&harness), first, "with the warning, {size:?}");
        let way_out = rect_of(&harness, Role::Button, "Use H.264");
        assert_eq!(way_out.center().y, button.center().y);
        assert!((button.left() - way_out.right() - 12.0).abs() < 0.5, "{way_out:?} {button:?}");

        press(&mut harness, Role::Button, "Use H.264");
        settle(&mut harness);
        assert_eq!(places(&harness), first, "after the way out, {size:?}");
    }
}
