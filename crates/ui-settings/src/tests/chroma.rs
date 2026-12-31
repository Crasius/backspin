//! Walkthroughs of the 4:4:4 row: it is there only where the recorder names a GPU that records and
//! plays 4:4:4, a codec without it turns the switch off where the user sees it, and a game's page has
//! the row too.

use bsp_ipc::Notice;
use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, EncodeSupport, FullChroma, GpuInfo};
use bsp_model::settings::{GameField, Settings};
use bsp_model::units::ByteSize;
use egui::accesskit::{Role, Toggled};
use egui::{Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::Settle as _;
use super::own::{cs2, open_tab, second, set, settings as with_cs2};
use super::{Scratch, State, choose, harness, rect_of, saved, search, settle, show_page};
use crate::Page;

const AREA: Vec2 = vec2(1228.0, 916.0);
const ROW: &str = "4:4:4 colour";
const HINT: &str = "Sharper coloured text. Plays in Backspin and in few other players.";
const ONLY_HEVC: &str = "Only with HEVC on this graphics card.";
const HEVC_ONLY: FullChroma =
    FullChroma { av1: CodecSupport::No, hevc: CodecSupport::TenBit, h264: CodecSupport::No };

/// A GPU that records and plays `full_chroma`.
fn gpu(full_chroma: FullChroma) -> Notice {
    Notice::Gpus(vec![GpuInfo {
        luid: 1,
        name: "NVIDIA GeForce RTX 5090".to_owned(),
        dedicated_memory: ByteSize::from_gib(32),
        is_default: true,
        encode: EncodeSupport {
            av1: CodecSupport::TenBit,
            hevc: CodecSupport::TenBit,
            h264: CodecSupport::EightBit,
            full_chroma,
            ..EncodeSupport::default()
        },
    }])
}

/// The recorder names the GPU.
fn name_gpu(harness: &mut Harness<'_, State>, full_chroma: FullChroma) {
    harness.state_mut().page_mut().on_notice(&gpu(full_chroma));
    harness.run_settled();
}

fn has_row(harness: &Harness<'_, State>) -> bool {
    harness.query_by_role_and_label(Role::Switch, ROW).is_some()
}

/// The 4:4:4 switch: (on, disabled).
fn switch(harness: &Harness<'_, State>) -> (bool, bool) {
    let node = harness.get_by_role_and_label(Role::Switch, ROW);
    let node = node.accesskit_node();
    (node.toggled() == Some(Toggled::True), node.is_disabled())
}

fn shot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    let picture = shots::save(harness, name);
    assert!(picture.is_ok(), "{name}: {picture:?}");
}

#[test]
fn the_row_shows_where_the_gpu_records_and_plays_it_and_a_codec_without_it_turns_it_off() {
    let scratch = Scratch::new("chroma-offered");
    let mut settings = Settings::default();
    settings.recording.codec = VideoCodec::Hevc;
    let mut harness = harness(&scratch, settings, AREA);
    // No recorder named the GPU yet: nothing is offered on a guess.
    assert!(!has_row(&harness));
    name_gpu(&mut harness, HEVC_ONLY);
    // The row is the Video card's last.
    assert_eq!(switch(&harness), (false, false), "offered, off until the user turns it on");
    let quality = rect_of(&harness, Role::Label, "Quality");
    let row = rect_of(&harness, Role::Label, ROW);
    assert!(row.top() >= quality.bottom(), "{row:?} under {quality:?}");
    assert_eq!(second(&harness, ROW).as_deref(), Some(HINT));
    shot(&mut harness, "chroma-offered");

    set(&mut harness, Role::Switch, ROW);
    settle(&mut harness);
    assert!(saved(&scratch).recording.full_chroma);
    assert_eq!(switch(&harness), (true, false));
    shot(&mut harness, "chroma-on");

    // AV1 has no 4:4:4 on this GPU: the pick turns it off, and the row says where it is.
    choose(&mut harness, "Codec", "AV1");
    settle(&mut harness);
    let file = saved(&scratch);
    assert_eq!((file.recording.codec, file.recording.full_chroma), (VideoCodec::Av1, false));
    assert_eq!(switch(&harness), (false, true), "off and not to be turned on");
    assert_eq!(second(&harness, ROW).as_deref(), Some(ONLY_HEVC));
    shot(&mut harness, "chroma-codec-off");
    // H.264 is encoded in 4:4:4 here but not played: the same.
    choose(&mut harness, "Codec", "H.264");
    assert_eq!(switch(&harness), (false, true), "what would not play is not offered");
    // Back on HEVC the switch is free again and stays off: the user turns it on.
    choose(&mut harness, "Codec", "HEVC");
    assert_eq!(switch(&harness), (false, false));
    assert_eq!(second(&harness, ROW).as_deref(), Some(HINT));

    // The search finds the row while it is offered.
    search(&mut harness, "4:4:4");
    assert!(has_row(&harness));
}

#[test]
fn the_row_is_not_there_where_the_gpu_does_not_have_it() {
    let scratch = Scratch::new("chroma-not-offered");
    // A stored 4:4:4, as a settings file from another computer holds it.
    let mut settings = Settings::default();
    settings.recording.codec = VideoCodec::Hevc;
    settings.recording.full_chroma = true;
    let mut harness = harness(&scratch, settings, AREA);
    name_gpu(&mut harness, FullChroma::default());
    assert!(!has_row(&harness), "not offered: not there, not greyed");
    assert!(harness.query_by_label(ROW).is_none());
    search(&mut harness, "4:4:4");
    assert!(harness.query_by_label(ROW).is_none(), "the search does not find it");
    search(&mut harness, "");
    shot(&mut harness, "chroma-not-offered");
}

#[test]
fn a_games_recording_tab_has_the_row_and_its_own_codec_turns_it_off_for_that_game() {
    let scratch = Scratch::new("chroma-game");
    let mut settings = with_cs2();
    settings.recording.codec = VideoCodec::Hevc;
    settings.recording.full_chroma = true;
    let mut harness = harness(&scratch, settings, AREA);
    name_gpu(&mut harness, HEVC_ONLY);
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    assert_eq!(switch(&harness), (true, false), "the default's 4:4:4");
    shot(&mut harness, "chroma-game");
    // The game's own codec has no 4:4:4: off for this game, the default stays.
    choose(&mut harness, "Codec", "AV1");
    assert_eq!(switch(&harness), (false, true));
    assert_eq!(second(&harness, ROW).as_deref(), Some(ONLY_HEVC));
    let now = harness.state().page().settings();
    assert!(now.recording.full_chroma, "the default stays");
    let own = now.for_game(&cs2()).recording;
    assert_eq!((own.codec, own.full_chroma), (VideoCodec::Av1, false));
    assert!(now.per_game.is_overridden(&cs2(), GameField::FullChroma));
    shot(&mut harness, "chroma-game-codec-off");
    // Without an offer the game's page has no row either.
    show_page(&mut harness, Page::Recording);
    name_gpu(&mut harness, FullChroma::default());
    assert!(!has_row(&harness));
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    assert!(!has_row(&harness));
}
