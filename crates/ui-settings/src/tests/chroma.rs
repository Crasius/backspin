//! Walkthroughs of the 4:4:4 row: it is there only where the GPU records 4:4:4 and the player's
//! hardware decoder plays it, the decoder is asked once and its answer kept in the settings, a
//! codec without 4:4:4 turns the switch off where the user sees it, a game's page has the row too,
//! and a session that records 4:2:0 instead says so.

use bsp_ipc::Notice;
use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, EncodeSupport, FullChroma, GpuInfo, PlaybackSupport};
use bsp_model::settings::{GameField, Settings};
use bsp_model::stats::{FullChromaBlock, HealthIssue, PipelineStats, RecorderState};
use bsp_model::units::ByteSize;
use egui::accesskit::{Role, Toggled};
use egui::{Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::Settle as _;
use super::own::{cs2, open_tab, second, set, settings as with_cs2};
use super::{
    Scratch, State, build, choose, draw, harness, rect_of, saved, search, settle, show_page,
    writes_end,
};
use crate::Page;

const AREA: Vec2 = vec2(1228.0, 916.0);
const ROW: &str = "4:4:4 colour";
const HINT: &str = "Sharper coloured text. Plays in Backspin and in few other players.";
const ONLY_HEVC: &str = "Only with HEVC on this graphics card.";
const GPU: &str = "NVIDIA GeForce RTX 5090";
const DRIVER: u64 = 0x0020_0000_0010_0835;
const HEVC_ONLY: FullChroma =
    FullChroma { av1: CodecSupport::No, hevc: CodecSupport::TenBit, h264: CodecSupport::No };

/// A GPU whose encoder takes 4:4:4 for HEVC and H.264 and not for AV1.
fn gpu() -> Notice {
    Notice::Gpus(vec![GpuInfo {
        luid: 1,
        name: GPU.to_owned(),
        dedicated_memory: ByteSize::from_gib(32),
        driver: DRIVER,
        is_default: true,
        encode: EncodeSupport {
            av1: CodecSupport::TenBit,
            hevc: CodecSupport::TenBit,
            h264: CodecSupport::EightBit,
            full_chroma: FullChroma {
                av1: CodecSupport::No,
                hevc: CodecSupport::TenBit,
                h264: CodecSupport::EightBit,
            },
            ..EncodeSupport::default()
        },
    }])
}

/// The answer of a decoder that plays HEVC 4:4:4, as the settings keep it.
fn plays_hevc() -> PlaybackSupport {
    PlaybackSupport { gpu: GPU.to_owned(), driver: DRIVER, full_chroma: HEVC_ONLY }
}

/// The page with a decoder that answers `probe` when it is asked.
fn page_with(
    scratch: &Scratch,
    settings: Settings,
    probe: crate::PlaybackProbe,
) -> Harness<'static, State> {
    let frame = move |ui: &mut egui::Ui, state: &mut State| {
        state.playback = probe;
        draw(ui, state);
    };
    let mut harness = build(Harness::builder(), scratch, settings, AREA, frame);
    harness.run_settled();
    harness
}

/// Names the GPU and runs frames until the decoder's answer, asked on a worker, is taken.
fn name_gpu(harness: &mut Harness<'_, State>) {
    harness.state_mut().page_mut().on_notice(&gpu());
    harness.run_settled();
    assert!(writes_end(harness), "the decoder was not asked within 10 s");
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
    let mut harness = page_with(&scratch, settings, || Ok((GPU.to_owned(), HEVC_ONLY)));
    // No recorder named the GPU yet: nothing is offered on a guess.
    assert!(!has_row(&harness));
    name_gpu(&mut harness);
    // The decoder answered: the answer is kept, and the row is the Video card's last.
    settle(&mut harness);
    assert_eq!(saved(&scratch).playback, [plays_hevc()], "kept for the recorder");
    assert_eq!(switch(&harness), (false, false), "offered, off until the user turns it on");
    let (hdr, row) = (rect_of(&harness, Role::Label, "HDR"), rect_of(&harness, Role::Label, ROW));
    assert!(row.top() >= hdr.bottom(), "{row:?} under {hdr:?}");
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
    // H.264 is encoded in 4:4:4 here but not played in hardware: the same.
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
fn the_row_is_not_there_where_the_decoder_does_not_play_it() {
    let scratch = Scratch::new("chroma-not-offered");
    // A stored 4:4:4, as a settings file from another computer holds it.
    let mut settings = Settings::default();
    settings.recording.codec = VideoCodec::Hevc;
    settings.recording.full_chroma = true;
    let none = FullChroma::default();
    let mut harness = page_with(&scratch, settings, || Ok((GPU.to_owned(), FullChroma::default())));
    name_gpu(&mut harness);
    settle(&mut harness);
    let kept = PlaybackSupport { gpu: GPU.to_owned(), driver: DRIVER, full_chroma: none };
    assert_eq!(saved(&scratch).playback, [kept], "the no is kept too: asked once");
    assert!(!has_row(&harness), "not offered: not there, not greyed");
    assert!(harness.query_by_label(ROW).is_none());
    search(&mut harness, "4:4:4");
    assert!(harness.query_by_label(ROW).is_none(), "the search does not find it");
    search(&mut harness, "");
    shot(&mut harness, "chroma-not-offered");

    // The recorder records 4:2:0 and says so: once in the activity log.
    let issue = HealthIssue::FullChromaOff { why: FullChromaBlock::Codec(VideoCodec::Hevc) };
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
    let page = harness.state().page();
    let said = page.activity().newest_first().filter(|e| e.text.contains("recorded in 4:2:0"));
    assert_eq!(said.count(), 1);
}

#[test]
fn a_decoder_that_cannot_be_asked_and_a_stored_answer_need_no_question() {
    // No driver: nothing is kept and nothing is offered.
    let scratch = Scratch::new("chroma-no-decoder");
    let mut harness =
        page_with(&scratch, Settings::default(), || Err("nvcuvid.dll is missing".to_owned()));
    name_gpu(&mut harness);
    assert!(!has_row(&harness));
    assert_eq!(harness.state().page().settings().playback, []);

    // An answer for this GPU and driver from an earlier run: the row is there with the GPU's
    // name, and the decoder, which would now say no, is not asked.
    let scratch = Scratch::new("chroma-stored");
    let mut settings = Settings::default();
    settings.recording.codec = VideoCodec::Hevc;
    settings.playback = vec![plays_hevc()];
    let mut harness = page_with(&scratch, settings, || Ok((GPU.to_owned(), FullChroma::default())));
    assert!(!has_row(&harness), "no GPU named yet");
    name_gpu(&mut harness);
    assert_eq!(switch(&harness), (false, false));
    assert_eq!(harness.state().page().settings().playback, [plays_hevc()]);
}

#[test]
fn a_games_recording_tab_has_the_row_and_its_own_codec_turns_it_off_for_that_game() {
    let scratch = Scratch::new("chroma-game");
    let mut settings = with_cs2();
    settings.recording.codec = VideoCodec::Hevc;
    settings.recording.full_chroma = true;
    settings.playback = vec![plays_hevc()];
    let mut harness = harness(&scratch, settings, AREA);
    harness.state_mut().page_mut().on_notice(&gpu());
    harness.run_settled();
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
    let older = Notice::Gpus(vec![GpuInfo {
        luid: 1,
        name: "NVIDIA GeForce RTX 3070".to_owned(),
        dedicated_memory: ByteSize::from_gib(8),
        driver: 1,
        is_default: true,
        encode: EncodeSupport {
            hevc: CodecSupport::TenBit,
            h264: CodecSupport::EightBit,
            ..EncodeSupport::default()
        },
    }]);
    harness.state_mut().page_mut().on_notice(&older);
    harness.run_settled();
    assert!(!has_row(&harness));
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    assert!(!has_row(&harness));
}
