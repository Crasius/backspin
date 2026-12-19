//! The full-screen player at 1920 by 1080 on the fixture clips: the chrome shows on entering and
//! with the pointer, rests away while playing and stays while paused, over the dock and with a
//! popup open; a key leaves it hidden and answers with its pill; the Moments popup seeks with the
//! lead-in and Escape closes it before full screen; the keys sheet; Trim in full screen; the end
//! card's countdown; no frame asked for at rest; merged plates.

use bsp_media::test_support::frames;
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use bsp_testkit::Watchdog;
use egui::accesskit::Role;
use egui::{Key, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{EditorAction, Labels, Mode, Neighbour, OpenClip};
use ui_player::PlayerState;
use ui_theme::test_support::repaint_sources;

use crate::DEADLINE;
use crate::fixture;
use crate::moments::plates;
use crate::rig::{Rig, Setup};

/// The full-screen shots' screen.
const SCREEN: Vec2 = Vec2::new(1920.0, 1080.0);

/// A rig at that screen.
fn screen(name: &str) -> Rig {
    Rig::new(name, SCREEN, Setup::labels(Labels::Off))
}

/// Opens `entry` in the Viewer with `next` after it, waits for its frame, its strip and the next
/// clip's first frame, and enters full screen with the Viewer's button.
fn enter(rig: &mut Rig, entry: ClipEntry, next: Option<Neighbour>) {
    let wants_first = next.is_some();
    rig.editor().enter(Mode::Viewer);
    let title = "Mirage".to_owned();
    rig.editor().open(OpenClip { entry, title, previous: None, next, place: Some((2, 3)) });
    rig.settle("the clip, its strip and the next clip's first frame", |shell| {
        let editor = shell.editor();
        editor.player().shown().is_some()
            && editor.frame_count().is_some()
            && editor.held_strips() > 0
            && (!wants_first || editor.held_first_frames() == 1)
    });
    rig.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    rig.harness.run_steps(2);
    assert!(rig.shell().editor().is_fullscreen(), "the Viewer's button enters full screen");
}

/// "Round 4", the clip after the open one.
fn round_four(rig: &Rig) -> Neighbour {
    let entry = fixture::clip_entry(rig.dir.path(), "Round 4", 8);
    Neighbour { entry, here: true, title: "Round 4".to_owned() }
}

fn has_button(rig: &Rig, name: &str) -> bool {
    rig.harness.query_by_role_and_label(Role::Button, name).is_some()
}

/// Clicks the button `name` and draws the frames that show what it opened: the stage applies a
/// click after the frame that took it, and egui sizes a new area unseen in its first frame.
fn open(rig: &mut Rig, name: &str) {
    rig.harness.get_by_role_and_label(Role::Button, name).click();
    rig.harness.run_steps(2);
}

/// Presses `key` and draws the frame after the one that took it, which no longer shows what the
/// key closed.
fn press_through(rig: &mut Rig, key: Key) {
    rig.press(key);
    rig.harness.step();
}

/// Whether the dock shows: its Moments button stands.
fn dock_shows(rig: &Rig) -> bool {
    has_button(rig, "Moments")
}

/// Whether the title row shows: its More button stands.
fn title_shows(rig: &Rig) -> bool {
    has_button(rig, "More")
}

/// Moves the pointer to the middle of the picture and draws the frame that sees it.
fn rest_on_picture(rig: &mut Rig) {
    let centre = rig.places().picture.center();
    rig.harness.hover_at(centre);
    rig.harness.step();
}

/// Plays the open clip to the kept part's end: the Viewer stops on its last frame.
fn play_to_end(rig: &mut Rig) {
    rig.press(Key::Space);
    run_to_end(rig);
}

/// Lets the playing clip run to the kept part's end, where the Viewer stops on its last frame.
fn run_to_end(rig: &mut Rig) {
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Playing, "it plays");
    rig.started();
    rig.clock.advance(TimeSpan::from_secs(4));
    rig.settle("the stop on the kept end", |shell| {
        let player = shell.editor().player();
        player.state() == PlayerState::Ready && player.position() >= frames(89)
    });
    rig.harness.step();
}

#[test]
fn the_chrome_shows_on_entering_rests_away_while_playing_and_a_key_answers_with_a_pill() {
    let _watchdog = Watchdog::new("full chrome", DEADLINE);
    let mut rig = screen("full-chrome");
    let entry = rig.entry.clone();
    enter(&mut rig, entry, None);
    assert!(dock_shows(&rig) && title_shows(&rig), "entering shows the chrome");
    rest_on_picture(&mut rig);
    rig.press(Key::Space);
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Playing);
    rig.harness.run_steps(6);
    assert!(dock_shows(&rig), "2 s after the pointer's move the chrome still stands");
    rig.harness.run_steps(4);
    assert!(!dock_shows(&rig) && !title_shows(&rig), "2.5 s of rest while playing hides it");

    rig.press(Key::M);
    assert!(rig.harness.query_by_label("Muted").is_some(), "M answers with its pill");
    assert!(!dock_shows(&rig), "a key never brings the chrome back");
    rig.press(Key::Space);
    assert!(!dock_shows(&rig), "nor does Space, which pauses");

    let moved = rig.places().picture.center() + vec2(40.0, 0.0);
    rig.harness.hover_at(moved);
    rig.harness.step();
    assert!(dock_shows(&rig) && title_shows(&rig), "a pointer move shows it again");
}

#[test]
fn the_chrome_stays_while_paused_over_the_dock_and_with_a_popup_open() {
    let _watchdog = Watchdog::new("full chrome holds", DEADLINE);
    let mut rig = screen("full-holds");
    let entry = rig.entry.clone();
    enter(&mut rig, entry, None);
    rest_on_picture(&mut rig);
    rig.harness.run_steps(14);
    assert!(dock_shows(&rig), "paused, it stays");

    rig.press(Key::Space);
    let strip = rig.places().strip.center();
    rig.harness.hover_at(strip);
    rig.harness.step();
    rig.harness.run_steps(14);
    assert!(dock_shows(&rig), "with the pointer over the dock, it stays");

    open(&mut rig, "Moments");
    let kill = "Jump to the kill at 0:01";
    assert!(has_button(&rig, kill), "the Moments popup lists the moments");
    rest_on_picture(&mut rig);
    rig.harness.run_steps(14);
    assert!(dock_shows(&rig) && has_button(&rig, kill), "with a popup open, it stays");
}

/// The Moments popup goes to a moment's landing two seconds before it and closes; Escape closes the
/// popup before it leaves full screen.
#[test]
fn the_moments_popup_seeks_with_the_lead_in_and_escape_closes_it_before_full_screen() {
    let _watchdog = Watchdog::new("full moments", DEADLINE);
    let mut rig = screen("full-moments");
    let entry = fixture::board_clip(rig.dir.path(), 21, None);
    enter(&mut rig, entry, None);
    let headshot = "Jump to the headshot at 0:17";
    open(&mut rig, "Moments");
    rig.harness.get_by_role_and_label(Role::Button, headshot).click();
    rig.settle_on(462);
    assert!(!has_button(&rig, headshot), "the click closed the popup");

    open(&mut rig, "Moments");
    assert!(has_button(&rig, headshot));
    press_through(&mut rig, Key::Escape);
    assert!(!has_button(&rig, headshot), "Escape closes the popup first");
    assert!(rig.shell().editor().is_fullscreen(), "and leaves full screen alone");
    rig.press(Key::Escape);
    assert!(!rig.shell().editor().is_fullscreen(), "the next Escape leaves full screen");
}

#[test]
fn a_question_mark_opens_the_keys_sheet_and_escape_closes_it() {
    let _watchdog = Watchdog::new("full keys sheet", DEADLINE);
    let mut rig = screen("full-sheet");
    let entry = rig.entry.clone();
    enter(&mut rig, entry, None);
    rig.harness.event(egui::Event::Text("?".to_owned()));
    rig.harness.run_steps(3);
    assert!(rig.harness.query_by_label("Show these keys").is_some(), "\"?\" opens the sheet");
    assert!(rig.harness.query_by_label("Set start or end").is_some(), "with Trim's keys");
    press_through(&mut rig, Key::Escape);
    assert!(rig.harness.query_by_label("Show these keys").is_none(), "Escape closes it");
    assert!(rig.shell().editor().is_fullscreen(), "and nothing more");
}

#[test]
fn trim_stays_in_full_screen_and_escape_goes_back_to_the_viewer_there() {
    let _watchdog = Watchdog::new("full trim", DEADLINE);
    let mut rig = screen("full-trim");
    let entry = rig.entry.clone();
    enter(&mut rig, entry, None);
    rig.press(Key::E);
    let editor = rig.shell().editor();
    assert_eq!((editor.mode(), editor.is_fullscreen()), (Mode::Trim, true), "E keeps full screen");
    assert!(has_button(&rig, "Save as new clip"), "the trim bar stands over the kept part");
    rig.press(Key::Escape);
    let editor = rig.shell().editor();
    assert_eq!((editor.mode(), editor.is_fullscreen()), (Mode::Viewer, true), "Escape: the Viewer");
    rig.press(Key::O);
    assert_eq!(rig.shell().editor().mode(), Mode::Trim, "O goes to Trim and sets the end");
}

#[test]
fn the_full_screen_scissors_toggle_the_editor_without_closing_a_direct_cut() {
    let _watchdog = Watchdog::new("direct cut in full screen", DEADLINE);
    let mut rig = Rig::open("cut-full", Labels::Off);
    rig.press(Key::Period);
    rig.settle_on(1);
    rig.press(Key::I);
    rig.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    rig.harness.run_steps(3);
    for mode in [Mode::Trim, Mode::Viewer] {
        rig.harness.get_by_role_and_label(Role::Button, "Trim").click();
        rig.harness.run_steps(3);
        assert_eq!(rig.shell().editor().mode(), mode);
        assert!(!rig.took(|action| *action == EditorAction::Close));
        assert!(rig.shell().editor().is_fullscreen());
    }
    rig.press(Key::Escape);
    assert!(!rig.shell().editor().is_fullscreen());
    assert_eq!(rig.shell().editor().trim(), Some((frames(1), frames(89))));
}

#[test]
fn the_end_card_counts_down_to_the_next_clip_and_stay_here_stops_it() {
    let _watchdog = Watchdog::new("full end card", DEADLINE);
    let mut rig = screen("full-end");
    let next = round_four(&rig);
    let entry = rig.entry.clone();
    enter(&mut rig, entry, Some(next.clone()));
    play_to_end(&mut rig);
    assert!(has_button(&rig, "Replay") && has_button(&rig, "Play next"), "the end card");
    let asked = |rig: &Rig, from: usize| rig.shell().actions[from..].to_vec();
    let before = rig.shell().actions.len();
    rig.harness.run_steps(16);
    assert!(asked(&rig, before).is_empty(), "4 s in, it still counts");
    rig.harness.run_steps(6);
    assert_eq!(asked(&rig, before), [EditorAction::Open(next.entry.id)], "5 s: the next clip");

    rig.harness.get_by_role_and_label(Role::Button, "Replay").click();
    rig.harness.run_steps(2);
    assert!(!has_button(&rig, "Play next"), "playing again takes the card away");
    run_to_end(&mut rig);
    rig.harness.get_by_role_and_label(Role::Button, "Stay here").click();
    rig.harness.step();
    let before = rig.shell().actions.len();
    rig.harness.run_steps(24);
    assert!(asked(&rig, before).is_empty(), "Stay here stopped the countdown");
    assert!(has_button(&rig, "Replay"), "and the card stays");
}

#[test]
fn without_a_next_clip_the_end_card_offers_only_replay() {
    let _watchdog = Watchdog::new("full end alone", DEADLINE);
    let mut rig = screen("full-end-alone");
    let entry = rig.entry.clone();
    enter(&mut rig, entry, None);
    play_to_end(&mut rig);
    assert!(has_button(&rig, "Replay"));
    assert!(!has_button(&rig, "Play next") && !has_button(&rig, "Stay here"));
}

/// UR-03, UR-04: paused with the chrome hidden, nothing asks for a frame.
#[test]
fn paused_with_the_chrome_hidden_asks_for_no_frame() {
    let _watchdog = Watchdog::new("full idle", DEADLINE);
    let mut rig = screen("full-idle");
    let entry = rig.entry.clone();
    enter(&mut rig, entry, None);
    rest_on_picture(&mut rig);
    rig.press(Key::Space);
    rig.harness.run_steps(12);
    assert!(!dock_shows(&rig), "the chrome rested away");
    rig.press(Key::Space);
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Ready, "paused");
    rig.harness.run_steps(4);
    assert!(!dock_shows(&rig), "Space left the chrome hidden");
    rig.harness.run_steps(2);
    assert_eq!(repaint_sources(&rig.harness.ctx), Vec::<String>::new(), "idle");
}

/// Moments at one time share one plate, windowed and in full screen.
#[test]
fn a_merged_plate_stands_once_for_moments_at_one_time() {
    let _watchdog = Watchdog::new("full merged plate", DEADLINE);
    let mut rig = screen("full-merged");
    let entry = fixture::merged_entry(rig.dir.path(), "Merged", 31);
    rig.open_entry(entry.clone());
    rig.harness.step();
    let merged = (1, 1);
    assert_eq!(plates(&rig), merged, "a kill's round plate, then one for the kill and the round");
    enter(&mut rig, entry, None);
    assert_eq!(plates(&rig), merged, "the same in full screen");
}

/// A clip without moments offers no empty Moments popup: its button stands disabled.
#[test]
fn a_clip_without_moments_disables_the_moments_button() {
    let _watchdog = Watchdog::new("full no moments", DEADLINE);
    let mut rig = screen("full-quiet");
    let entry = fixture::quiet_entry(rig.dir.path(), "Quiet", 32);
    enter(&mut rig, entry, None);
    let button = rig.harness.get_by_role_and_label(Role::Button, "Moments");
    assert!(button.accesskit_node().is_disabled(), "nothing to list");
}
