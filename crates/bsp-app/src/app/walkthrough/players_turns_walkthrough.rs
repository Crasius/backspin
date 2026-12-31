//! Whose turn it is among the players of the app (`host::players`): what the user did last decides, also over
//! what is still to come of what they began before, and an add-on that does not run has none.

use backspin_contract::view::{Effect, Gesture, Kind, Node, Played, PlayerPart};
use bsp_model::ids;
use bsp_model::time::TimeSpan;
use egui::accesskit::Role;
use egui::{Key, PointerButton};
use egui_kittest::kittest::Queryable;
use ui_player::{Player, PlayerState};

use super::Stage;
use super::host_walkthrough::click;
use super::players_walkthrough::{
    beside_the_viewer, button, clip, film, only, open, page, part, play, played, plays, runs,
    shown, two_beside_each_other, viewers_film, with_panel,
};
use crate::app::App;

fn does(label: &str, does: Vec<Effect>) -> Node {
    button(label, does, None)
}

/// The states of the viewer's player and of the one in the view.
fn states(stage: &Stage) -> [PlayerState; 2] {
    let app = stage.harness.state();
    [viewers_film(app), film(app)].map(Player::state)
}

/// Clicks into the middle of the viewer's own row of pictures, which stands at the left of the view's.
fn seek_in_the_viewer(stage: &mut Stage) {
    let rows = stage.harness.get_all_by_role_and_label(Role::Slider, "Position in the clip");
    let rows = rows.map(|row| row.rect().center());
    let row = rows.min_by(|one, other| one.x.total_cmp(&other.x)).expect("the viewer's");
    stage.click_at(row, PointerButton::Primary);
}

/// Regression: a player that shows no picture played on without one after the window had given its device back:
/// it had a decoder and no picture, and the viewer waited for that decoder for good.
#[test]
fn a_bar_alone_plays_after_the_window_had_no_device() {
    let mut stage = beside_the_viewer("turns-device", 2);
    play(&mut stage, 0);
    stage.until("the clip beside the viewer to play", runs);
    click(&mut stage, Role::Button, "Pause");
    let ctx = stage.harness.ctx.clone();
    let app: &mut App = stage.harness.state_mut();
    ui_shell::App::forget_pictures(app, &ctx);
    play(&mut stage, 0);
    stage.until("it to play again", runs);
    seek_in_the_viewer(&mut stage);
    stage.until("the viewer's picture", |app| viewers_film(app).is_at_rest());
    let app = stage.harness.state();
    assert_eq!([viewers_film(app), film(app)].map(Player::has_decoder), [true, false]);
}

/// Regression: a clip that was still opening played as soon as it could, whatever the user did in the viewer
/// since.
#[test]
fn a_clip_that_opens_does_not_play_once_the_user_went_on_in_the_viewer() {
    let mut stage = beside_the_viewer("turns-late", 2);
    play(&mut stage, 0);
    stage.run_just_until(|stage| film(stage.harness.state()).state() == PlayerState::Loading);
    // At once: with a frame between them the clip may be open.
    stage.harness.state_mut().stage.seek(TimeSpan::from_secs(1));
    stage.until("the clip to be open", |app| film(app).state() != PlayerState::Loading);
    stage.settle();
    assert_eq!(states(&stage), [PlayerState::Ready; 2]);
    let app = stage.harness.state();
    assert_eq!([viewers_film(app), film(app)].map(Player::has_decoder), [true, false]);
}

/// Regression: of the viewer's player and another one in one click the viewer's played, whichever the view
/// named last.
#[test]
fn one_click_for_the_viewer_and_another_clip_happens_in_its_order() {
    let both = |label: &str, first, then| does(label, vec![plays(first), plays(then)]);
    let all = vec![
        both("Other at last", "own", "other"),
        both("Own at last", "other", "own"),
        part("own", 1, PlayerPart::Controls),
        part("other", 2, PlayerPart::Controls),
    ];
    let lives = vec![played("own", 1, Played::default()), played("other", 2, Played::default())];
    let mut stage = with_panel("turns-order", page(Kind::Column, all, lives));
    for (label, plays) in [("Other at last", 1), ("Own at last", 0), ("Other at last", 1)] {
        stage.harness.get_by_role_and_label(Role::Button, label).click();
        stage.until(label, |app| {
            [viewers_film(app), film(app)][plays].state() == PlayerState::Playing
        });
        stage.settle();
        let mut both = [PlayerState::Ready; 2];
        both[plays] = PlayerState::Playing;
        assert_eq!(states(&stage), both, "{label}");
    }
}

/// Regression: a pointer that came over a time of another clip opened that, and the viewer stood still. Beside
/// the viewer no view heard of a pointer that only came over it.
#[test]
fn a_pointer_in_passing_opens_no_clip_and_stops_none() {
    let own = |own: fn(String) -> Effect| own("own".to_owned());
    let mut passes =
        does("Passes", vec![own(|key| Effect::Set(key, 1.0)), own(|key| Effect::Step(key, 1))]);
    passes.look.hands[0].what = Gesture::Hover;
    let bar = part("own", 2, PlayerPart::Controls);
    let view = page(Kind::Column, vec![passes, bar], vec![played("own", 2, Played::default())]);
    let mut stage = with_panel("turns-passing", view);
    stage.harness.key_press(Key::Space);
    stage.until("the viewer to play", |app| viewers_film(app).state() == PlayerState::Playing);
    let over = stage.harness.get_by_role_and_label(Role::Button, "Passes").rect().center();
    stage.move_to(over);
    stage.settle();
    assert_eq!((open(&stage), states(&stage)[0]), (None, PlayerState::Playing));
    assert!(stage.harness.query_by_label("0:01 / 0:03").is_some(), "it shows that time");
    play(&mut stage, 0);
    stage.until("the other clip to play", runs);
    assert!(film(stage.harness.state()).position() >= TimeSpan::from_secs(1), "from there");
}

/// Regression: the page of an add-on whose host had ended played on, and its buttons still worked.
#[test]
fn a_host_that_is_gone_has_no_player() {
    let (mut stage, host, _) = shown("turns-host", two_beside_each_other());
    play(&mut stage, 0);
    stage.until("the film to play", runs);
    drop(host.down("The program ended."));
    stage.settle();
    assert_eq!(open(&stage), None);
    ui_player::test_support::decoders_ended();
    play(&mut stage, 0);
    stage.settle();
    assert_eq!(open(&stage), None, "nothing plays what is left on the page");
}

/// Regression: an add-on that stopped while nobody saw the window kept the file of its clip open.
#[test]
fn an_add_on_that_stops_in_a_hidden_window_lets_its_clip_go() {
    let (mut stage, host, _) = shown("turns-hidden", two_beside_each_other());
    play(&mut stage, 0);
    stage.until("the film to play", runs);
    host.stop("matches", "It crashed.");
    let ctx = stage.harness.ctx.clone();
    let app: &mut App = stage.harness.state_mut();
    ui_shell::App::logic(app, &ctx);
    assert_eq!(open(&stage), None, "nothing was drawn");
}

/// Regression: the bar of an add-on that had stopped still set how loud the viewer plays.
#[test]
fn an_add_on_that_stopped_sets_no_sound() {
    let bar = only(vec![part("only", 1, PlayerPart::Controls)], Played::default());
    let (mut stage, host, _) = shown("turns-sound", bar);
    host.stop("matches", "It crashed.");
    stage.settle();
    let mute = stage.harness.get_by_role_and_label(Role::Button, "Mute");
    let at = mute.rect().center();
    stage.click_at(at, PointerButton::Primary);
    assert!(!stage.harness.state().stage.editor().playback().muted);
}

/// Regression: steps before the clip was open were counted together: one back from the start and one on led
/// nowhere, and to the second picture once it was open.
#[test]
fn steps_before_the_clip_is_open_go_one_after_the_other() {
    let step = |by| Effect::Step("only".to_owned(), by);
    let around = does("Back and on", vec![step(-1), step(1)]);
    let view = only(vec![part("only", 1, PlayerPart::Picture), around], Played::default());
    let (mut stage, ..) = shown("turns-steps", view);
    click(&mut stage, Role::Button, "Back and on");
    stage.until("its picture", |app| film(app).shown().is_some_and(|own| own.at > TimeSpan::ZERO));
    let at = film(stage.harness.state()).position();
    assert!((TimeSpan::from_millis(33)..TimeSpan::from_millis(34)).contains(&at), "{at:?}");
}

/// Regression: the viewer opened its clip again without a picture while another player had the decoder.
#[test]
fn a_clip_the_viewer_opens_again_has_its_picture() {
    let mut stage = beside_the_viewer("turns-again", 2);
    let video = |stage: &Stage, id: ids::ClipId| {
        stage.harness.state().library.entry(id).expect("the clip").video_path.clone()
    };
    let (own, gone) = (video(&stage, clip(1)), video(&stage, clip(3)));
    std::fs::remove_file(&gone).unwrap();
    let ctx = stage.harness.ctx.clone();
    let app: &mut App = stage.harness.state_mut();
    app.stage.open(&ctx, &app.library, clip(3));
    stage.until("the reason", |app| matches!(viewers_film(app).state(), PlayerState::Failed(_)));
    stage.settle();
    play(&mut stage, 0);
    stage.until("the clip beside it to play", runs);
    std::fs::copy(own, gone).unwrap();
    click(&mut stage, Role::Button, "Try again");
    stage.until("the viewer's picture", |app| viewers_film(app).shown().is_some());
    assert_eq!(states(&stage), [PlayerState::Ready; 2]);
}
