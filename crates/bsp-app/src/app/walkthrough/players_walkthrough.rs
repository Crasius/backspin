//! Clips that play in a view of an add-on (`host::players`), against the host in memory: nothing opens
//! before the user has it play, one plays at a time, and it ends with its view.

use std::sync::Arc;

use backspin_contract::clip::{ClipId, millis, secs};
use backspin_contract::link::ToHost;
use backspin_contract::view::{Kind, Live, LiveValue, Node, Played, PlayerPart, Value};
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

/// What a view says of the player `key` with clip `id`, which lasts three seconds.
fn played(key: &str, id: u128, own: Played) -> Live {
    let own = Played { clip: ClipId(id), length: secs(3), ..own };
    let value = LiveValue::Player(Box::new(own));
    Live { key: key.to_owned(), value, ease: None, action: Some(TELLS) }
}

fn part(key: &str, id: u128, part: PlayerPart) -> Node {
    Node::from(Kind::Player { clip: ClipId(id), key: key.to_owned(), part })
}

fn page(kind: Kind, children: Vec<Node>, lives: Vec<Live>) -> Node {
    let mut page = Node { children, ..Node::from(kind) };
    page.look.lives = lives;
    page
}

/// The app with two real clips, one that is none, and a clock that stands, where an add-on shows `view` as its `piece`.
fn started(name: &str, piece: &str, view: Node) -> (Stage, FakeHost, Arc<ManualClock>) {
    let host = FakeHost::new(fake::addons())
        .with_view(piece, view)
        .with_view("matches/round", words("A stage"));
    let world = World::new(name);
    world.recorder.serve();
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real(), Clip::new(3)]);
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
fn shown(name: &str, page: Node) -> (Stage, FakeHost, Arc<ManualClock>) {
    let mut started = started(name, "matches/matches", page);
    click(&mut started.0, Role::Tab, "Match history");
    started
}

/// Clip 1 in the clip viewer, and beside it a view with parts of a player of clip `id`.
fn beside_the_viewer(name: &str, id: u128) -> Stage {
    let parts = [PlayerPart::Strip, PlayerPart::Controls].map(|own| part("own", id, own));
    let lives = vec![played("own", id, Played::default())];
    let panel = page(Kind::Column, parts.to_vec(), lives);
    let (mut stage, ..) = started(name, "matches/panel", panel);
    open_viewer(&mut stage, 1);
    click(&mut stage, Role::Tab, "Match");
    stage
}

fn viewers_film(app: &App) -> &Player {
    app.stage.editor().player()
}

fn film(app: &App) -> &Player {
    app.players.player()
}

fn open(stage: &Stage) -> Option<ids::ClipId> {
    stage.harness.state().players.clip()
}

/// Whether a picture is on the screen and the clock runs on it.
fn runs(app: &App) -> bool {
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

fn two_beside_each_other() -> Node {
    let lives = vec![played("left", 1, Played::default()), played("right", 2, Played::default())];
    let players = vec![part("left", 1, PlayerPart::Whole), part("right", 2, PlayerPart::Whole)];
    page(Kind::Row, players, lives)
}

/// Presses the play button that stands at `index` from the left.
fn play(stage: &mut Stage, index: usize) {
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
