//! Walkthroughs of Sharper regions: the row's count and Edit, the board's pointer (mark, pick,
//! move, size), its strength steps, Centre, Remove and Clear, the same board made with the keys
//! alone, a game's own regions over the regions of all games with the still of its newest clip, the
//! bound of four, and the note of an encoder that takes none. Every step asserts the settings file;
//! the shots are saved with `BSP_SHOTS` set.

use bsp_ipc::Notice;
use bsp_model::clip::VideoCodec;
use bsp_model::game::GameId;
use bsp_model::settings::{GameField, Settings, SharpRegion, SharpRegions, Sharpness, Theme};
use bsp_model::stats::{HealthIssue, PipelineStats, RecorderState};
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::library::picture::{self, Moment, Stamp};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2, Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::Settle as _;
use super::own::{is_chosen, open_tab, second};
use super::{
    Scratch, State, display_harness, harness, press, rect_of, saved, settle, shows, writes_end,
};
use crate::ui::bind::regions::{CENTRE, CLEAR, DONE, EDIT, PICTURE, REMOVE, UNDO};
use crate::ui::game::note;

const AREA: Vec2 = vec2(1228.0, 916.0);
const ROW: &str = "Sharper regions";
const KEYS: &str = "The arrows move it, Shift and the arrows size it, Delete removes it.";
const FULL: &str = "4 regions are the most. Remove one to mark another.";
const EMPTY: &str = "Nothing is marked: the whole picture gets the same quality.";
const NOTE: &str = "This GPU sharpens no regions in H.264, so the picture is recorded evenly. \
                    Choose another codec.";

const fn region(x: u16, y: u16, width: u16, height: u16, strength: Sharpness) -> SharpRegion {
    SharpRegion { x, y, width, height, strength }
}

fn cs2() -> GameId {
    GameId::new("cs2")
}

fn open_board(harness: &mut Harness<'_, State>) -> Rect {
    press(harness, Role::Button, EDIT);
    harness.run_settled();
    rect_of(harness, Role::Image, PICTURE)
}

fn is_board_open(harness: &Harness<'_, State>) -> bool {
    harness.query_by_role_and_label(Role::Image, PICTURE).is_some()
}

/// The place on the picture at `x` and `y` hundredths of its sides.
fn at(picture: Rect, x: f32, y: f32) -> Pos2 {
    picture.min + vec2(picture.width() * x / 100.0, picture.height() * y / 100.0)
}

/// Presses at `from`, moves to `to` and lets go there.
fn drag(harness: &mut Harness<'_, State>, from: Pos2, to: Pos2) {
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.step();
}

fn click(harness: &mut Harness<'_, State>, at: Pos2) {
    harness.hover_at(at);
    harness.step();
    harness.drag_at(at);
    harness.step();
    harness.drop_at(at);
    harness.run_settled();
}

/// The regions in the settings file, once the page saved.
fn file(harness: &mut Harness<'_, State>, scratch: &Scratch) -> Vec<SharpRegion> {
    settle(harness);
    saved(scratch).recording.sharp_regions.as_slice().to_vec()
}

/// The regions the board shows, by their nodes' names.
fn shown(harness: &Harness<'_, State>) -> Vec<String> {
    let mut names: Vec<String> = harness
        .query_all_by_role(Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|label| label.starts_with("Region "))
        .collect();
    names.sort();
    names
}

fn shot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    let picture = shots::save(harness, name);
    assert!(picture.is_ok(), "{name}: {picture:?}");
}

#[test]
fn the_pointer_marks_picks_moves_sizes_and_removes_regions() {
    use Sharpness::{High, Medium};

    let scratch = Scratch::new("regions-pointer");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    assert_eq!(
        second(&harness, ROW).as_deref(),
        Some("More of the bitrate for parts of the picture.")
    );
    assert!(shows(&harness, "Off"));
    shot(&mut harness, "regions-row-off");

    let picture = open_board(&mut harness);
    assert!((picture.width() - 720.0).abs() < 0.5 && (picture.height() - 405.0).abs() < 0.5);
    assert!(harness.ctx.content_rect().contains_rect(picture), "the picture fits: {picture:?}");
    assert!(shows(&harness, EMPTY));
    assert!(harness.get_by_role_and_label(Role::Button, CLEAR).accesskit_node().is_disabled());
    shot(&mut harness, "regions-board-empty");

    // A drag on the picture marks a region, from either end.
    drag(&mut harness, at(picture, 40.0, 40.0), at(picture, 10.0, 10.0));
    assert_eq!(file(&mut harness, &scratch), [region(1_000, 1_000, 3_000, 3_000, Medium)]);
    assert_eq!(shown(&harness), ["Region 1, Medium"]);
    assert!(is_chosen(&harness, "Medium"), "the new region is the picked one");

    // Its strength.
    harness.get_by_role_and_label(Role::RadioButton, "High").click();
    harness.run_settled();
    assert_eq!(file(&mut harness, &scratch), [region(1_000, 1_000, 3_000, 3_000, High)]);
    assert_eq!(shown(&harness), ["Region 1, High"]);

    // A drag of the region moves it; it stops at the picture's edge.
    drag(&mut harness, at(picture, 25.0, 25.0), at(picture, 35.0, 25.0));
    assert_eq!(file(&mut harness, &scratch), [region(2_000, 1_000, 3_000, 3_000, High)]);
    drag(&mut harness, at(picture, 35.0, 25.0), at(picture, 35.0, -40.0));
    assert_eq!(file(&mut harness, &scratch), [region(2_000, 0, 3_000, 3_000, High)]);

    // A drag of a corner sizes it against the opposite corner.
    drag(&mut harness, at(picture, 50.0, 30.0), at(picture, 60.0, 50.0));
    assert_eq!(file(&mut harness, &scratch), [region(2_000, 0, 4_000, 5_000, High)]);
    drag(&mut harness, at(picture, 20.0, 0.0), at(picture, 30.0, 10.0));
    assert_eq!(file(&mut harness, &scratch), [region(3_000, 1_000, 3_000, 4_000, High)]);

    // A click beside the regions picks none; a second region, and a click picks the first again.
    click(&mut harness, at(picture, 90.0, 90.0));
    assert!(harness.query_by_role_and_label(Role::Button, REMOVE).is_none(), "none is picked");
    drag(&mut harness, at(picture, 70.0, 60.0), at(picture, 95.0, 95.0));
    let second_region = region(7_000, 6_000, 2_500, 3_500, Medium);
    let first = region(3_000, 1_000, 3_000, 4_000, High);
    assert_eq!(file(&mut harness, &scratch), [first, second_region]);
    assert!(is_chosen(&harness, "Medium"));
    click(&mut harness, at(picture, 45.0, 30.0));
    assert!(is_chosen(&harness, "High"), "the first region is picked");
    shot(&mut harness, "regions-board-two");

    // Remove takes the picked one, Clear the rest.
    press(&mut harness, Role::Button, REMOVE);
    assert_eq!(file(&mut harness, &scratch), [second_region]);
    assert_eq!(shown(&harness), ["Region 1, Medium"]);
    press(&mut harness, Role::Button, CLEAR);
    assert_eq!(file(&mut harness, &scratch), []);
    assert!(shows(&harness, EMPTY));
    // Clear can be taken back until the user marks again.
    press(&mut harness, Role::Button, UNDO);
    assert_eq!(file(&mut harness, &scratch), [second_region]);
    press(&mut harness, Role::Button, CLEAR);
    assert_eq!(file(&mut harness, &scratch), []);

    // Centre marks the middle once: a second press picks the region it made.
    press(&mut harness, Role::Button, CENTRE);
    press(&mut harness, Role::Button, CENTRE);
    assert_eq!(file(&mut harness, &scratch), [SharpRegion::CENTRE]);
    assert!(harness.query_by_role_and_label(Role::Button, UNDO).is_none(), "Clear is back");

    press(&mut harness, Role::Button, DONE);
    harness.run_settled();
    assert!(!is_board_open(&harness));
    assert!(shows(&harness, "1 region"), "the row counts them");
    assert!(harness.state().link.reloads() > 0, "the recorder was told");
    shot(&mut harness, "regions-row-one");
}

#[test]
fn the_keys_alone_make_move_size_and_remove_a_region() {
    let scratch = Scratch::new("regions-keys");
    let mut harness = display_harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    harness.get_by_role_and_label(Role::Button, EDIT).focus();
    harness.key_press(Key::Enter);
    harness.run_settled();
    assert!(is_board_open(&harness));
    assert!(harness.get_by_role_and_label(Role::Button, DONE).is_focused(), "Enter would close");

    // Centre hands the focus to the region it marks.
    harness.get_by_role_and_label(Role::Button, CENTRE).focus();
    harness.key_press(Key::Enter);
    harness.run_settled();
    assert!(harness.get_by_role_and_label(Role::Button, "Region 1, Medium").is_focused());
    harness.key_press(Key::ArrowLeft);
    harness.key_press(Key::ArrowLeft);
    harness.key_press(Key::ArrowUp);
    harness.run_settled();
    assert!(shows(&harness, KEYS), "the line under the picture names the keys");
    assert!(harness.get_by_role_and_label(Role::Button, "Region 1, Medium").is_focused());
    harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    harness.run_settled();
    let moved = region(3_300, 3_400, 2_900, 3_100, Sharpness::Medium);
    assert_eq!(file(&mut harness, &scratch), [moved]);
    shot(&mut harness, "regions-board-keys");

    // Tab reaches the strength of the picked region, and the arrows choose there.
    harness.key_press(Key::Tab);
    harness.run_settled();
    assert!(harness.get_by_role_and_label(Role::RadioButton, "Medium").is_focused());
    harness.key_press(Key::ArrowRight);
    harness.run_settled();
    assert_eq!(file(&mut harness, &scratch), [SharpRegion { strength: Sharpness::High, ..moved }]);

    harness.get_by_role_and_label(Role::Button, "Region 1, High").focus();
    harness.key_press(Key::Delete);
    harness.run_settled();
    assert_eq!(file(&mut harness, &scratch), []);
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(!is_board_open(&harness), "Escape closes the board");
}

/// A clip of CS2 made at `made` whose picture is `picture` (its video beside it, never read).
fn clip_of(id: u128, made: WallTime, picture: &std::path::Path) -> crate::LibraryClip {
    crate::LibraryClip {
        id: bsp_model::ids::ClipId::from_u128(id),
        game: cs2(),
        game_name: "Counter-Strike 2".to_owned(),
        title: format!("Clip {id}"),
        created: made,
        duration: TimeSpan::from_secs(30),
        video: picture.with_extension("mp4"),
        is_here: true,
    }
}

/// A picture of 816 by 459 for the board's still: a dark ground with a bright cross in its
/// middle and a bar in a corner, as a HUD has them.
fn still(scratch: &Scratch) -> std::path::PathBuf {
    still_of(scratch, (816, 459), "newest.jpg")
}

/// That picture at `width` by `height`, written as `name`.
fn still_of(scratch: &Scratch, (width, height): (u32, u32), name: &str) -> std::path::PathBuf {
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let is_cross = (x.abs_diff(width / 2) < 2 && y.abs_diff(height / 2) < 14)
                || (y.abs_diff(height / 2) < 2 && x.abs_diff(width / 2) < 14);
            let is_bar = (40..260).contains(&x) && y.abs_diff(height * 9 / 10) < 10;
            let shade = u8::try_from(30 + (x + y) % 40).unwrap_or(u8::MAX);
            let pixel = match (is_cross, is_bar) {
                (true, _) => [240, 60, 60, 255],
                (_, true) => [230, 230, 230, 255],
                _ => [shade, shade.saturating_add(20), shade.saturating_add(40), 255],
            };
            rgba.extend_from_slice(&pixel);
        }
    }
    let moment = Moment { at: TimeSpan::ZERO, earliest: TimeSpan::ZERO };
    let jpeg = picture::encode(width, height, &rgba, Stamp { moment, video_bytes: 1 }).unwrap();
    let file = scratch.root().join(name);
    std::fs::write(&file, jpeg).unwrap();
    file
}

#[test]
fn a_game_has_its_own_regions_on_the_still_of_its_newest_clip_and_at_most_four() {
    let scratch = Scratch::new("regions-game");
    let mut settings = Settings::default();
    settings.integrations.installed.insert(cs2());
    settings.recording.sharp_regions = SharpRegions::from_slice(&[SharpRegion::CENTRE]);
    let mut harness = harness(&scratch, settings, AREA);
    harness.run_settled();
    let newest = still(&scratch);
    let older = scratch.root().join("missing.jpg");
    let at_ms = WallTime::from_unix_millis;
    harness
        .state_mut()
        .page_mut()
        .set_clips(vec![clip_of(1, at_ms(1_000), &older), clip_of(2, at_ms(2_000), &newest)]);

    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    assert!(shows(&harness, "1 region"), "the game follows the regions of all games");
    assert!(!shows(&harness, note::OWN), "a row that follows says nothing");
    let picture = open_board(&mut harness);
    assert!(writes_end(&harness), "the still is read");
    harness.run_settled();
    assert!(!harness.state().page().is_loading());
    assert!(shows(&harness, "Drag on the picture to mark what stays sharp in Counter-Strike 2."));
    assert_eq!(shown(&harness), ["Region 1, Medium"]);

    // A region of its own makes the list the game's; the regions of all games stay.
    drag(&mut harness, at(picture, 5.0, 85.0), at(picture, 32.0, 93.0));
    settle(&mut harness);
    let file = saved(&scratch);
    let hud = region(500, 8_500, 2_700, 800, Sharpness::Medium);
    assert_eq!(file.recording.sharp_regions.as_slice(), [SharpRegion::CENTRE]);
    assert!(file.per_game.is_overridden(&cs2(), GameField::SharpRegions));
    assert_eq!(
        file.for_game(&cs2()).recording.sharp_regions.as_slice(),
        [SharpRegion::CENTRE, hud]
    );
    shot(&mut harness, "regions-board-still");
    ui_theme::theme::activate(&harness.ctx, Theme::Light);
    shot(&mut harness, "regions-board-still-light");
    ui_theme::theme::activate(&harness.ctx, Theme::Dark);

    // Four are the most: the board says so, and a further drag marks nothing.
    drag(&mut harness, at(picture, 80.0, 5.0), at(picture, 95.0, 20.0));
    drag(&mut harness, at(picture, 80.0, 80.0), at(picture, 95.0, 95.0));
    click(&mut harness, at(picture, 50.0, 5.0));
    assert!(shows(&harness, FULL));
    let centre = harness.get_by_role_and_label(Role::Button, CENTRE);
    assert!(!centre.accesskit_node().is_disabled(), "the centre is marked: Centre picks it");
    drag(&mut harness, at(picture, 5.0, 5.0), at(picture, 20.0, 20.0));
    settle(&mut harness);
    assert_eq!(saved(&scratch).for_game(&cs2()).recording.sharp_regions.len(), 4);
    assert_eq!(shown(&harness).len(), 4);
    shot(&mut harness, "regions-board-full");

    press(&mut harness, Role::Button, DONE);
    harness.run_settled();
    assert!(shows(&harness, "4 regions"));
    assert_eq!(second(&harness, ROW).as_deref(), Some(note::OWN));
    shot(&mut harness, "regions-row-game");

    // Reset: the game follows the regions of all games again.
    press(&mut harness, Role::Button, "Reset Sharper regions");
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(!file.per_game.is_overridden(&cs2(), GameField::SharpRegions));
    assert_eq!(file.for_game(&cs2()).recording.sharp_regions.as_slice(), [SharpRegion::CENTRE]);
    assert!(shows(&harness, "1 region"));
}

#[test]
fn an_encoder_that_takes_no_regions_is_said_under_the_row() {
    let scratch = Scratch::new("regions-note");
    let mut settings = Settings::default();
    settings.recording.sharp_regions = SharpRegions::from_slice(&[SharpRegion::CENTRE]);
    let mut harness = harness(&scratch, settings, AREA);
    harness.run_settled();
    assert!(!shows(&harness, NOTE));
    harness.state_mut().page_mut().on_notice(&Notice::Status {
        state: RecorderState::WaitingForGame,
        stats: PipelineStats::default(),
        health: vec![HealthIssue::SharpRegionsOff { codec: VideoCodec::H264 }],
        version: "0.1.0".to_owned(),
        running: Vec::new(),
        switched_off: None,
    });
    harness.run_settled();
    assert!(shows(&harness, NOTE));
    shot(&mut harness, "regions-row-note");
}

/// A game recorded wider than 16:9 keeps its shape on the board: black bars above and below,
/// and the regions are parts of the picture, not of the box.
#[test]
fn a_still_of_another_shape_is_letterboxed_and_the_regions_lie_on_the_picture() {
    let scratch = Scratch::new("regions-wide");
    let mut settings = Settings::default();
    settings.integrations.installed.insert(cs2());
    let mut harness = harness(&scratch, settings, AREA);
    harness.run_settled();
    // 21:9, as an ultrawide game's clip.
    let wide = still_of(&scratch, (816, 350), "wide.jpg");
    let clip = clip_of(1, WallTime::from_unix_millis(1), &wide);
    harness.state_mut().page_mut().set_clips(vec![clip]);
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    let board = open_board(&mut harness);
    assert!(writes_end(&harness), "the still is read");
    harness.run_settled();
    assert!(!harness.state().page().is_loading());

    // The picture is 720 wide and 720 * 350 / 816 high in the middle of the 405 high box.
    let height = 720.0 * 350.0 / 816.0;
    let frame = Rect::from_center_size(board.center(), vec2(720.0, height));
    press(&mut harness, Role::Button, CENTRE);
    harness.run_settled();
    let centre = rect_of(&harness, Role::Button, "Region 1, Medium");
    let expected = Rect::from_center_size(frame.center(), frame.size() * 0.3);
    assert!(
        (centre.min - expected.min).length() < 0.6 && (centre.max - expected.max).length() < 0.6,
        "{centre:?} against {expected:?}"
    );
    // A drag from the picture's top left corner to its middle is the top left quarter; the bar
    // above the picture is the picture's edge.
    drag(&mut harness, frame.left_top() - vec2(0.0, 10.0), frame.center());
    settle(&mut harness);
    let quarter = region(0, 0, 5_000, 5_000, Sharpness::Medium);
    let own = saved(&scratch).for_game(&cs2()).recording.sharp_regions;
    assert_eq!(own.as_slice(), [SharpRegion::CENTRE, quarter]);
    shot(&mut harness, "regions-board-wide");
}
