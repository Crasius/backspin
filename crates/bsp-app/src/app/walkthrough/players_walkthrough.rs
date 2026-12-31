//! Clips that play in a view of an add-on (`host::players`), against the host in memory: nothing opens
//! before the user has it play, one plays at a time, and it ends with its view.

use std::sync::Arc;

use backspin_contract::clip::{ClipId, millis, secs};
use backspin_contract::link::ToHost;
use backspin_contract::view::{
    Button, Effect, Gesture, Hand, Kind, Live, LiveValue, MenuEntry, Node, Played, PlayerPart,
    Value, Weight,
};
use bsp_model::ids;
use bsp_model::settings::Theme;
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use egui::accesskit::Role;
use egui::{Key, PointerButton};
use egui_kittest::kittest::Queryable;
use ui_library::Action;
use ui_player::{Player, PlayerState};
use ui_theme::test_support::shots;
use ui_theme::theme::activate;

use super::addon_stage_walkthrough::opens;
use super::clips::NOW_MS;
use super::host_walkthrough::{click, words};
use super::viewer_walkthrough::{open_viewer, viewer_shown};
use super::{Clip, Stage, World};
use crate::app::App;
use crate::app::actions::run_library_actions;
use crate::app::host::fake::{self, FakeHost};
use crate::app::nav::Page;

/// What the add-on hears of a player.
const TELLS: u32 = 7;
/// The page these stand on.
pub(super) const MATCHES: &str = "matches/matches";

/// What a view says of the player `key` with clip `id`, which lasts three seconds.
pub(super) fn played(key: &str, id: u128, own: Played) -> Live {
    let own = Played { clip: ClipId(id), length: secs(3), ..own };
    let value = LiveValue::Player(Box::new(own));
    Live { key: key.to_owned(), value, ease: None, action: Some(TELLS) }
}

pub(super) fn part(key: &str, id: u128, part: PlayerPart) -> Node {
    Node::from(Kind::Player { clip: ClipId(id), key: key.to_owned(), part })
}

pub(super) fn page(kind: Kind, children: Vec<Node>, lives: Vec<Live>) -> Node {
    let mut page = Node { children, ..Node::from(kind) };
    page.look.lives = lives;
    page
}

/// The app with two real clips, one that is none, and a clock that stands, where an add-on shows `view` as its `piece`.
fn started(name: &str, piece: &str, view: Node) -> (Stage, FakeHost, Arc<ManualClock>) {
    let world = World::new(name);
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real(), Clip::new(3)]);
    started_in(world, piece, view)
}

pub(super) fn started_in(
    world: World,
    piece: &str,
    view: Node,
) -> (Stage, FakeHost, Arc<ManualClock>) {
    let host = FakeHost::new(fake::addons())
        .with_view(piece, view)
        .with_view("matches/round", words("A stage"));
    world.recorder.serve();
    let start = WallTime::from_unix_millis(NOW_MS);
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), start));
    let mut parts = world.parts();
    parts.host = host.parts();
    parts.clock = Arc::clone(&clock) as _;
    let mut stage = world.start_with(parts);
    stage.settle();
    (stage, host, clock)
}

/// The app on the page of an add-on that shows `page`.
pub(super) fn shown(name: &str, page: Node) -> (Stage, FakeHost, Arc<ManualClock>) {
    let mut started = started(name, MATCHES, page);
    click(&mut started.0, Role::Tab, "Match history");
    started
}

/// Clip 1 in the clip viewer, and beside it a view with parts of a player of clip `id`.
pub(super) fn beside_the_viewer(name: &str, id: u128) -> Stage {
    let parts = [PlayerPart::Strip, PlayerPart::Controls].map(|own| part("own", id, own));
    let lives = vec![played("own", id, Played::default())];
    with_panel(name, page(Kind::Column, parts.to_vec(), lives))
}

/// Clip 1 in the clip viewer, and beside it `panel`.
pub(super) fn with_panel(name: &str, panel: Node) -> Stage {
    let (mut stage, ..) = started(name, "matches/panel", panel);
    open_viewer(&mut stage, 1);
    click(&mut stage, Role::Tab, "Match");
    stage
}

pub(super) fn viewers_film(app: &App) -> &Player {
    app.stage.editor().player()
}

pub(super) fn film(app: &App) -> &Player {
    app.players.player()
}

pub(super) fn open(stage: &Stage) -> Option<ids::ClipId> {
    stage.harness.state().players.clip()
}

/// Whether a picture is on the screen and the clock runs on it.
pub(super) fn runs(app: &App) -> bool {
    let film = film(app);
    film.state() == PlayerState::Playing && !film.waits_for_picture() && film.shown().is_some()
}

/// Lets `steps` tenths of a second play.
fn play_on(stage: &mut Stage, clock: &ManualClock, steps: usize) {
    for _ in 0..steps {
        stage.until("a picture to play", runs);
        clock.advance(TimeSpan::from_millis(100));
        stage.harness.step();
    }
}

pub(super) fn two_beside_each_other() -> Node {
    let lives = vec![played("left", 1, Played::default()), played("right", 2, Played::default())];
    let players = vec![part("left", 1, PlayerPart::Whole), part("right", 2, PlayerPart::Whole)];
    page(Kind::Row, players, lives)
}

/// Presses the play button that stands at `index` from the left.
pub(super) fn play(stage: &mut Stage, index: usize) {
    let buttons = stage.harness.get_all_by_role_and_label(Role::Button, "Play");
    let mut buttons: Vec<_> = buttons.collect();
    buttons.sort_by(|left, right| left.rect().left().total_cmp(&right.rect().left()));
    buttons[index].click();
}

#[test]
fn a_clip_opens_with_the_users_first_play_and_closes_with_its_page() {
    let part_of_it = Some([millis(500), secs(2)]);
    let says = Played { at: secs(1), repeats: part_of_it, tells_rest: true, ..Played::default() };
    let only = part("only", 1, PlayerPart::Whole);
    let (mut stage, _, _) =
        shown("players-one", page(Kind::Column, vec![only], vec![played("only", 1, says)]));
    assert_eq!(open(&stage), None, "nothing a view says opens a clip");
    assert!(stage.harness.query_by_label("0:01 / 0:03").is_some(), "it stands where the view says");
    play(&mut stage, 0);
    stage.until("the film to play", runs);
    assert_eq!(open(&stage), Some(ids::ClipId::from_u128(1)));
    assert!(film(stage.harness.state()).position() >= TimeSpan::from_secs(1), "it goes on there");
    stage.open(Page::Library);
    assert_eq!(open(&stage), None);
    ui_player::test_support::decoders_ended();
}

#[test]
fn one_plays_at_a_time_and_the_one_before_keeps_its_place() {
    let (mut stage, _, clock) = shown("players-two", two_beside_each_other());
    play(&mut stage, 0);
    play_on(&mut stage, &clock, 12);
    assert!(stage.harness.query_by_label("0:01 / 0:03").is_some());
    // The one that plays has a "Pause" in its place.
    play(&mut stage, 0);
    stage.until("the other film", |app| {
        app.players.clip() == Some(ids::ClipId::from_u128(2)) && runs(app)
    });
    assert!(stage.harness.query_by_label("0:01 / 0:03").is_some(), "the first one stands there");
    play(&mut stage, 0);
    stage.until("the first film again", |app| {
        app.players.clip() == Some(ids::ClipId::from_u128(1)) && runs(app)
    });
    assert!(film(stage.harness.state()).position() >= TimeSpan::from_secs(1), "from where it was");
}

#[test]
fn a_part_goes_round_and_the_add_on_hears_what_it_comes_to() {
    let says = Played {
        repeats: Some([millis(500), millis(1500)]),
        reaches: vec![secs(1)],
        ..Played::default()
    };
    let strip = part("only", 1, PlayerPart::Strip);
    let button = part("only", 1, PlayerPart::PlayButton);
    let only = page(Kind::Column, vec![strip, button], vec![played("only", 1, says)]);
    let (mut stage, host, clock) = shown("players-part", only);
    play(&mut stage, 0);
    play_on(&mut stage, &clock, 20);
    let at = film(stage.harness.state()).position();
    let part = TimeSpan::from_millis(500)..=TimeSpan::from_millis(1500);
    assert!(part.contains(&at), "{at:?}");
    let told = host.take_told().into_iter().filter_map(|told| match told {
        ToHost::Act { action: TELLS, value, .. } => Some(value),
        _ => None,
    });
    assert_eq!(told.collect::<Vec<_>>(), [Value::Index(0), Value::Index(0)], "each time");
}

#[test]
fn what_opens_over_the_page_pauses_its_film() {
    let (mut stage, host, _) = shown("players-over", two_beside_each_other());
    let stands = |stage: &Stage| film(stage.harness.state()).state() == PlayerState::Ready;
    play(&mut stage, 0);
    stage.until("the film to play", runs);
    opens(&mut stage, &host, 1, "round");
    assert!(stands(&stage), "a stage of an add-on");
    stage.harness.key_press(Key::Escape);
    stage.settle();
    play(&mut stage, 0);
    stage.until("the film to play on", runs);
    let ctx = stage.harness.ctx.clone();
    let app: &mut App = stage.harness.state_mut();
    app.stage.open(&ctx, &app.library, ids::ClipId::from_u128(2));
    viewer_shown(&mut stage);
    assert!(stands(&stage), "the clip viewer");
}

#[test]
fn a_clip_that_is_deleted_while_it_plays_is_let_go() {
    let (mut stage, _, _) = shown("players-deleted", two_beside_each_other());
    play(&mut stage, 0);
    stage.until("the film to play", runs);
    let ctx = stage.harness.ctx.clone();
    let deleted = Action::Delete(ids::ClipId::from_u128(1));
    run_library_actions(stage.harness.state_mut(), (&ctx, None), vec![deleted]);
    assert_eq!(open(&stage), None);
    ui_player::test_support::decoders_ended();
}

#[test]
fn a_clip_that_does_not_play_says_why_and_can_be_tried_again() {
    let only = part("only", 3, PlayerPart::Whole);
    let page = page(Kind::Column, vec![only], vec![played("only", 3, Played::default())]);
    let (mut stage, ..) = shown("players-fails", page);
    play(&mut stage, 0);
    stage.until("the reason", |app| matches!(film(app).state(), PlayerState::Failed(_)));
    stage.settle();
    let PlayerState::Failed(reason) = film(stage.harness.state()).state() else { return };
    assert!(stage.harness.query_by_label(reason.sentence()).is_some());
    assert!(stage.harness.query_by_role_and_label(Role::Button, "Play").is_some());
}

#[test]
fn how_loud_is_the_same_as_in_the_clip_viewer() {
    let bar = page(
        Kind::Column,
        vec![part("only", 1, PlayerPart::Controls)],
        vec![played("only", 1, Played::default())],
    );
    let (mut stage, _, _) = shown("players-loud", bar);
    click(&mut stage, Role::Button, "Mute");
    assert!(stage.harness.state().stage.editor().playback().muted);
    assert!(stage.harness.query_by_role_and_label(Role::Button, "Unmute").is_some());
}

#[test]
fn beside_the_open_clip_a_view_steers_the_viewers_own_player() {
    let mut stage = beside_the_viewer("players-viewer", 1);
    // The viewer has a row of its own to the left.
    let rows = stage.harness.get_all_by_role_and_label(Role::Slider, "Position in the clip");
    let rows = rows.map(|row| row.rect().center());
    let row = rows.max_by(|one, other| one.x.total_cmp(&other.x)).expect("the view's");
    stage.click_at(row, PointerButton::Primary);
    stage.settle();
    let at = viewers_film(stage.harness.state()).position();
    let middle = TimeSpan::from_millis(1400)..=TimeSpan::from_millis(1600);
    assert!(middle.contains(&at), "{at:?}");
    play(&mut stage, 0);
    stage.until("the viewer to play", |app| viewers_film(app).state() == PlayerState::Playing);
    assert_eq!(open(&stage), None, "there is no second player of the clip");
    for name in ["Pause", "Pause (Space)"] {
        assert!(stage.harness.query_by_role_and_label(Role::Button, name).is_some(), "{name}");
    }
}

#[test]
fn another_clip_that_plays_beside_the_open_one_pauses_that() {
    let mut stage = beside_the_viewer("players-beside", 2);
    stage.harness.key_press(Key::Space);
    stage.until("the viewer to play", |app| viewers_film(app).state() == PlayerState::Playing);
    play(&mut stage, 0);
    stage.until("the other clip to play", runs);
    assert_eq!(open(&stage), Some(ids::ClipId::from_u128(2)));
    assert_eq!(viewers_film(stage.harness.state()).state(), PlayerState::Ready);
}

pub(super) fn clip(id: u128) -> ids::ClipId {
    ids::ClipId::from_u128(id)
}

/// A button that has the players do this; the add-on hears `action`.
pub(super) fn button(label: &str, does: Vec<Effect>, action: Option<u32>) -> Node {
    let (label, weight) = (label.to_owned(), Weight::Normal);
    let mut button = Node::from(Kind::Button { label, icon: None, weight, is_busy: false });
    let what = Gesture::Click(Button::Left);
    button.look.hands = vec![Hand { what, does, action, ..Hand::default() }];
    button
}

pub(super) fn plays(key: &str) -> Effect {
    Effect::Play(key.to_owned(), true)
}

/// These parts of one player of clip 1.
pub(super) fn only(parts: Vec<Node>, own: Played) -> Node {
    page(Kind::Column, parts, vec![played("only", 1, own)])
}

/// Regression: every picture of a clip that played had the whole page drawn, also one that only asks for the
/// time with a click.
#[test]
fn a_page_is_drawn_while_a_clip_plays_only_where_what_it_shows_changes() {
    let changes = |name: &str, parts: Vec<Node>| {
        let (mut stage, _, clock) = shown(name, only(parts, Played::default()));
        play(&mut stage, 0);
        play_on(&mut stage, &clock, 3);
        film(stage.harness.state()).watched().expect("the page says when it is drawn").at
    };
    let note = button("Note", vec![Effect::Says("only".to_owned())], Some(9));
    let button = part("only", 1, PlayerPart::PlayButton);
    let reads = vec![part("only", 1, PlayerPart::Picture), button, note];
    assert_eq!(changes("players-reads", reads), []);
    let shows = changes("players-shows", vec![part("only", 1, PlayerPart::Controls)]);
    assert_eq!(shows, [TimeSpan::ZERO, TimeSpan::from_secs(1)], "the second it says");
}

/// Regression: a view that said a part once its clip was over had it play again.
#[test]
fn a_clip_that_is_over_stays_so_when_the_view_says_a_part() {
    let whole = |repeats| {
        only(vec![part("only", 1, PlayerPart::Whole)], Played { repeats, ..Played::default() })
    };
    let (mut stage, host, clock) = shown("players-over", whole(None));
    play(&mut stage, 0);
    play_on(&mut stage, &clock, 28);
    clock.advance(TimeSpan::from_secs(1));
    stage.until("the end", |app| film(app).state() == PlayerState::Ended);
    let [from, to] = [500, 1500];
    host.now_shows(MATCHES, whole(Some([millis(from), millis(to)])));
    stage.settle();
    assert_eq!(film(stage.harness.state()).state(), PlayerState::Ended);
    play(&mut stage, 0);
    stage.until("the part", runs);
    let at = film(stage.harness.state()).position();
    assert!((TimeSpan::from_millis(from)..TimeSpan::from_millis(to)).contains(&at), "{at:?}");
}

/// Regression: a player whose parts had gone from their view played on, and kept its decoder.
#[test]
fn a_player_that_is_not_in_its_view_any_more_is_let_go() {
    let (mut stage, host, _) = shown("players-gone", two_beside_each_other());
    play(&mut stage, 0);
    stage.until("the film to play", runs);
    let right = vec![part("right", 2, PlayerPart::Whole)];
    host.now_shows(MATCHES, page(Kind::Row, right, vec![played("right", 2, Played::default())]));
    stage.settle();
    assert_eq!(open(&stage), None);
    ui_player::test_support::decoders_ended();
}

/// Regression: the page of an add-on that had stopped still played, and its buttons still worked.
#[test]
fn an_add_on_that_stopped_has_no_player() {
    let (mut stage, host, _) = shown("players-stopped", two_beside_each_other());
    play(&mut stage, 0);
    stage.until("the film to play", runs);
    host.stop("matches", "It crashed.");
    stage.settle();
    assert_eq!(open(&stage), None);
    ui_player::test_support::decoders_ended();
}

/// Regression: sound began, or went on, in a window that nobody saw.
#[test]
fn a_window_nobody_sees_pauses_the_clip_and_it_stays_so() {
    let (mut stage, _, _) = shown("players-unseen", two_beside_each_other());
    let minimizes = |stage: &mut Stage, is_minimized: bool| {
        let viewports = &mut stage.harness.input_mut().viewports;
        let window = viewports.get_mut(&egui::ViewportId::ROOT).expect("the window");
        window.minimized = Some(is_minimized);
        stage.harness.run_steps(2);
    };
    let stands = |stage: &mut Stage| {
        stage.until("the clip", |app| film(app).shown().is_some());
        film(stage.harness.state()).state() == PlayerState::Ready
    };
    play(&mut stage, 0);
    stage.run_just_until(|stage| film(stage.harness.state()).state() == PlayerState::Loading);
    minimizes(&mut stage, true);
    minimizes(&mut stage, false);
    assert!(stands(&mut stage), "one that was about to begin");
    play(&mut stage, 0);
    stage.until("the film to play", runs);
    minimizes(&mut stage, true);
    assert_eq!(film(stage.harness.state()).state(), PlayerState::Ready);
    minimizes(&mut stage, false);
    assert!(stands(&mut stage), "the user has it go on");
}

/// Regression: the clip viewer and a clip beside it had a decoder each.
#[test]
fn the_viewer_and_a_clip_beside_it_have_one_decoder_by_turns() {
    let mut stage = beside_the_viewer("players-decoder", 2);
    stage.until("the viewer's picture", |app| viewers_film(app).shown().is_some());
    play(&mut stage, 0);
    stage.until("the clip beside it to play", runs);
    let decoders = |stage: &Stage| {
        let app = stage.harness.state();
        [viewers_film(app), film(app)].map(Player::has_decoder)
    };
    let of_the_viewer = viewers_film(stage.harness.state());
    assert!(of_the_viewer.shown().is_some(), "the viewer keeps its picture");
    assert_eq!(decoders(&stage), [false, true]);
    stage.harness.key_press(Key::Space);
    stage.until("the viewer to play", |app| {
        let film = viewers_film(app);
        film.state() == PlayerState::Playing && !film.waits_for_picture()
    });
    assert_eq!(decoders(&stage), [true, false]);
    let film = film(stage.harness.state());
    assert_eq!((film.state(), film.shown().is_some()), (PlayerState::Ready, true));
}

/// Regression: an entry of a menu whose view had gone on since still had its clip play, before the user read
/// that the entry is gone.
#[test]
fn an_entry_of_a_menu_that_is_too_old_plays_nothing() {
    let entry = |label: &str, action| MenuEntry {
        label: label.to_owned(),
        does: vec![plays("only")],
        action,
        ..MenuEntry::default()
    };
    let entries = vec![entry("Play and tell", Some(9)), entry("Just play", None)];
    let more = Node::from(Kind::Menu { label: "More".to_owned(), icon: None, entries });
    let picture = part("only", 1, PlayerPart::Picture);
    let view = only(vec![picture, more], Played::default());
    let (mut stage, host, _) = shown("players-menu", view.clone());
    for label in ["Play and tell", "Just play"] {
        stage.harness.get_by_label("More").click();
        stage.settle();
        for _ in 0..9 {
            host.now_shows(MATCHES, view.clone());
            stage.settle();
        }
        stage.harness.get_by_label(label).click();
        stage.settle();
        assert_eq!(open(&stage), None, "{label}");
    }
    stage.harness.get_by_label("More").click();
    stage.settle();
    stage.harness.get_by_label("Just play").click();
    stage.until("the film to play", runs);
}

/// Regression: a clip that got another file while it was open went on from the old one.
#[test]
fn a_clip_whose_file_changes_is_let_go() {
    let (mut stage, _, _) = shown("players-changed", two_beside_each_other());
    play(&mut stage, 0);
    stage.until("the film to play", runs);
    let library = &mut stage.harness.state_mut().library;
    let mut entry = library.entry(clip(1)).expect("the clip").clone();
    entry.modified = WallTime::from_unix_millis(entry.modified.as_unix_millis() + 1000);
    library.put(entry);
    stage.settle();
    assert_eq!(open(&stage), None);
}

/// Regression: of two players in one click the one the view names last played, and a second "play" took the
/// first one back.
#[test]
fn what_a_click_has_the_players_do_happens_in_its_order() {
    let mut view = two_beside_each_other();
    let last = button("Left at last", vec![plays("right"), plays("left")], None);
    let twice = button("Right twice", vec![plays("right"), plays("right")], None);
    view.children.extend([last, twice]);
    let (mut stage, ..) = shown("players-order", view);
    for (label, id) in [("Left at last", 1), ("Right twice", 2)] {
        stage.harness.get_by_role_and_label(Role::Button, label).click();
        stage.until(label, |app| {
            app.players.clip() == Some(clip(id)) && film(app).state() != PlayerState::Loading
        });
        stage.settle();
        let app = stage.harness.state();
        assert_eq!((app.players.clip(), film(app).state()), (Some(clip(id)), PlayerState::Playing));
    }
}

/// Regression: a clip that had failed after it opened stood still with the click that opened it again, and a
/// bar alone did not say why it failed.
#[test]
fn a_clip_that_failed_plays_with_the_next_click_once_its_file_is_whole() {
    let bar = only(vec![part("only", 1, PlayerPart::Controls)], Played::default());
    let (mut stage, ..) = shown("players-again", bar);
    let video = stage.harness.state().library.entry(clip(1)).expect("the clip").video_path.clone();
    let whole = std::fs::read(&video).unwrap();
    let mut broken = whole.clone();
    let pictures = whole.windows(4).position(|own| own == b"mdat").expect("its pictures") + 4;
    let size = <[u8; 4]>::try_from(&whole[pictures - 8..pictures - 4]).unwrap();
    let end = pictures - 8 + usize::try_from(u32::from_be_bytes(size)).unwrap();
    broken[pictures..end].fill(0);
    std::fs::write(&video, broken).unwrap();
    play(&mut stage, 0);
    stage.until("the reason", |app| matches!(film(app).state(), PlayerState::Failed(_)));
    stage.settle();
    assert!(film(stage.harness.state()).clip().is_some(), "it opened");
    let PlayerState::Failed(reason) = film(stage.harness.state()).state() else { return };
    assert!(stage.harness.query_by_label(reason.sentence()).is_some());
    std::fs::write(&video, whole).unwrap();
    play(&mut stage, 0);
    stage.until("the film to play", runs);
}

/// Regression: a step before the clip was open went on by a picture of a clip of sixty a second.
#[test]
fn the_first_step_goes_to_the_clips_own_next_picture() {
    let on = button("On", vec![Effect::Step("only".to_owned(), 1)], None);
    let view = only(vec![part("only", 1, PlayerPart::Picture), on], Played::default());
    let (mut stage, ..) = shown("players-step", view);
    click(&mut stage, Role::Button, "On");
    stage.until("its picture", |app| film(app).shown().is_some());
    let at = film(stage.harness.state()).position();
    assert!((TimeSpan::from_millis(33)..TimeSpan::from_millis(34)).contains(&at), "{at:?}");
}

/// Regression: a hand that held the playhead and did not move had a frame drawn after each frame.
#[test]
fn a_hand_that_rests_on_the_pictures_asks_for_no_frame() {
    let strip = only(vec![part("only", 1, PlayerPart::Strip)], Played::default());
    let (mut stage, ..) = shown("players-rest", strip);
    let row = stage.harness.get_by_role_and_label(Role::Slider, "Position in the clip").rect();
    let at = row.center();
    stage.harness.event(egui::Event::PointerMoved(at));
    let modifiers = egui::Modifiers::NONE;
    let button = PointerButton::Primary;
    stage.harness.event(egui::Event::PointerButton { pos: at, button, pressed: true, modifiers });
    stage.harness.step();
    stage.harness.event(egui::Event::PointerMoved(at + egui::vec2(40.0, 0.0)));
    stage.until("the picture there", |app| film(app).shown().is_some());
    let rests = (0..60).any(|_| {
        stage.harness.step();
        let output = &stage.harness.output().viewport_output[&egui::ViewportId::ROOT];
        !output.repaint_delay.is_zero()
    });
    assert!(rests, "it goes on when the hand does");
}

/// The players in a view, dark and light (`BSP_SHOTS`).
#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_players_shots() {
    if !super::shots_on() {
        return;
    }
    let says = Played { at: millis(1500), ..Played::default() };
    let lives = vec![
        played("left", 1, Played::default()),
        played("right", 2, says),
        played("fails", 3, Played::default()),
    ];
    let bar = |width: f32| {
        let mut bar = part("right", 2, PlayerPart::Controls);
        bar.look.width = Some(width);
        bar
    };
    let top = [("left", 1), ("right", 2), ("fails", 3)];
    let top = top.map(|(key, id)| part(key, id, PlayerPart::Whole)).to_vec();
    let bars = vec![part("left", 1, PlayerPart::PlayButton), bar(560.0), bar(320.0), bar(180.0)];
    let parts = vec![
        Node { children: top, ..Node::from(Kind::Row) },
        part("right", 2, PlayerPart::Strip),
        Node { children: bars, ..Node::from(Kind::Row) },
    ];
    let (mut stage, ..) = shown("players-shots", page(Kind::Column, parts, lives));
    stage.harness.set_size(egui::vec2(1500.0, 920.0));
    stage.settle();
    // The one at the right fails.
    let last = stage.harness.query_all_by_role_and_label(Role::Button, "Play").count() - 1;
    play(&mut stage, last);
    stage.until("the reason", |app| matches!(film(app).state(), PlayerState::Failed(_)));
    for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        activate(&stage.harness.ctx, theme);
        stage.harness.run_steps(3);
        shots::save(&stage.harness, &format!("players-{name}")).unwrap();
    }
}
