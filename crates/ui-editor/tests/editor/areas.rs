//! The player with add-ons around, beside and instead of its parts: the app's own hands work where
//! the parts stand now, and without an answer everything is where it was.

use backspin_contract::Blob;
use backspin_contract::link::Condition;
use backspin_contract::place::{Content, Contribution, Place, Stands};
use backspin_contract::view::{Kind, Node, Space, TextStyle};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, Rect, pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{EditorAction, Mode};
use ui_player::PlayerState;
use ui_theme::test_support::clip_audit::{self, MINIMUM_WINDOW, Window};
use ui_theme::test_support::shots;

use crate::added::{Host, column, contribution, open, text};
use crate::fixture::BOARD_KINDS;
use crate::rig::Rig;
use crate::shots::board;

/// Something of the add-on in the area `name` of the player, or in all of it.
pub fn stands(id: &str, stands: Stands, name: &str, view: Node) -> (Contribution, Content) {
    let place = Place::Region(format!("backspin/player{name}"));
    (Contribution { stands, ..contribution(id, &place, id) }, Content::View(view))
}

fn part(name: &str) -> Node {
    let name = format!("backspin/player/{name}");
    Kind::Region { name, subject: Blob::default() }.into()
}

fn grows(mut node: Node) -> Node {
    node.look.grow = 1.0;
    node
}

fn spaced(mut node: Node, gap: Space) -> Node {
    node.look.gap = Some(gap);
    node
}

fn original() -> Node {
    Kind::Original.into()
}

fn line(words: &str) -> Node {
    text(words, TextStyle::Small)
}

/// The notes and the details on the left, the clip beside them, its controls below both.
pub fn coach() -> Node {
    let note = |time: &str, words: &str| {
        let children = vec![text(time, TextStyle::Label), text(words, TextStyle::Body)];
        spaced(Node { children, ..Kind::Row.into() }, Space::Small)
    };
    let notes = column(vec![
        text("Notes of the coach", TextStyle::Heading),
        note("0:17", "Reloaded too early"),
        note("0:26", "Good flash, take the kill"),
    ]);
    let left = vec![spaced(notes, Space::Small), grows(part("details"))];
    let mut left = spaced(column(left), Space::Medium);
    left.look.width = Some(300.0);
    let right = grows(column(vec![grows(part("picture")), part("timeline")]));
    let top = Node { children: vec![left, right], ..Kind::Row.into() };
    column(vec![grows(spaced(top, Space::Medium)), part("controls")])
}

/// The player with the add-on, which the user switched on.
pub fn with(name: &str, shows: Vec<(Contribution, Content)>) -> (Rig, Host, impl Sized + use<>) {
    let host = Host::with(shows);
    let (mut rig, dir) = open(name, Mode::Viewer, &host);
    let places = rig.shell().added.as_ref().expect("the add-on's places");
    places.switch("matches", true);
    rig.harness.run_steps(4);
    (rig, host, dir)
}

fn says(rig: &Rig, words: &str) -> bool {
    rig.harness.query_by_label(words).is_some()
}

fn shot(rig: &mut Rig, name: &str) {
    shots::save(&mut rig.harness, name).unwrap();
}

/// Where the button is whose name starts with one of these.
fn button(rig: &Rig, starts: &[&str]) -> Rect {
    let is_it = |name: String| starts.iter().any(|own| name.starts_with(own));
    let mut buttons = rig.harness.get_all_by_role(Role::Button);
    let button = buttons.find(|node| node.accesskit_node().label().is_some_and(is_it));
    button.expect("the button").rect()
}

/// Plays, seeks and cuts with the mouse and the keyboard where the parts stand now.
fn assert_the_hands_work(rig: &mut Rig) {
    let is_playing = |rig: &Rig| rig.shell().editor().player().state() == PlayerState::Playing;
    let places = rig.places();
    let before = is_playing(rig);
    let play = button(rig, &["Play", "Pause"]);
    assert!(places.controls.contains(play.center()), "{play:?} in the row of controls");
    rig.click_at(play.center());
    rig.harness.run_steps(2);
    assert_ne!(is_playing(rig), before, "the button");
    rig.press(Key::Space);
    rig.harness.run_steps(2);
    assert_eq!(is_playing(rig), before, "its key");

    let at = rig.strip_at(0.5);
    rig.click_at(at);
    rig.harness.run_steps(2);
    let at = rig.shell().editor().player().position().as_secs_f64();
    assert!((at - 28.0).abs() < 1.0, "the strip seeks to the middle of 56 seconds: {at}");
    rig.press(Key::I);
    rig.harness.run_steps(2);
    let cancel = rig.harness.query_by_role_and_label(Role::Button, "Cancel");
    assert!(cancel.is_some(), "the actions of the cut");
}

#[test]
fn an_add_on_lays_the_player_out_and_the_apps_hands_work_there() {
    let (plain, _dir) = board("areas-plain", Mode::Viewer, None, BOARD_KINDS);
    let shows = vec![stands("Coach", Stands::Instead, "", coach())];
    let (mut rig, host, _dir) = with("areas-coach", shows);
    let (places, before) = (rig.places(), plain.places());
    assert!(says(&rig, "Notes of the coach"));
    assert!(places.picture.left() > before.picture.left() + 280.0, "beside the notes");
    assert!(places.controls.width() > before.controls.width(), "below both");
    assert_eq!(places.toasts, places.picture, "toasts stand in the picture's room");
    shot(&mut rig, "areas-coach");
    assert_the_hands_work(&mut rig);
    shot(&mut rig, "areas-coach-cut");

    // It stops: the app's own player is there in the frame that hears of it.
    let mut addons = rig.shell().added.as_ref().unwrap().addons().as_ref().clone();
    for own in &mut addons {
        own.condition = Condition::Stopped("it crashed".to_owned());
    }
    host.say(addons);
    rig.harness.step();
    assert_eq!(rig.places().picture, before.picture);
    assert_eq!(rig.places().strip, before.strip);
    assert!(!says(&rig, "Notes of the coach"));
}

#[test]
fn an_add_ons_player_works_in_the_smallest_window_too() {
    let shows = vec![stands("Coach", Stands::Instead, "", coach())];
    let (mut rig, _host, _dir) = with("areas-small", shows);
    ui_theme::theme::activate(&rig.harness.ctx, Theme::Light);
    let small = Window { size: MINIMUM_WINDOW.into(), pixels_per_point: 1.25 };
    clip_audit::resize(&mut rig.harness, small);
    shot(&mut rig, "areas-coach-small-light");
    let places = rig.places();
    let card = places.around.card;
    for (name, part) in
        [("picture", places.picture), ("strip", places.strip), ("controls", places.controls)]
    {
        assert!(part.is_positive() && card.contains_rect(part), "{name}: {part:?} in {card:?}");
    }
    assert_the_hands_work(&mut rig);
}

#[test]
fn a_click_beside_the_parts_of_an_add_ons_player_closes_nothing_and_one_beside_its_card_does() {
    let shows = vec![stands("Coach", Stands::Instead, "", coach())];
    let (mut rig, _host, _dir) = with("areas-ground", shows);
    let is_closed = |rig: &Rig| rig.took(|action| matches!(action, EditorAction::Close));
    let card = rig.places().around.card;
    rig.click_at(card.left_top() + egui::vec2(4.0, 4.0));
    rig.harness.run_steps(2);
    assert!(!is_closed(&rig), "on the card");
    let next = rig.harness.get_by_role_and_label(Role::Button, "Next clip: Round 13 (Right)");
    assert!(next.rect().left() >= card.right(), "the arrow stands beside the card");
    rig.click_at(card.right_top() + egui::vec2(10.0, -10.0));
    rig.harness.run_steps(2);
    assert!(is_closed(&rig), "on the scrim");
}

#[test]
fn a_player_without_a_picture_plays_on() {
    let view = column(vec![line("Only the sound"), part("timeline"), part("controls")]);
    let (mut rig, _host, _dir) =
        with("areas-blind", vec![stands("Sound", Stands::Instead, "", view)]);
    assert!(says(&rig, "Only the sound"));
    assert_eq!(rig.places().picture, rig.places().around.card, "what the app lays over it");
    assert_the_hands_work(&mut rig);
}

#[test]
fn what_stands_around_and_beside_the_parts_makes_room_for_itself() {
    let (plain, _dir) = board("areas-room-plain", Mode::Viewer, None, BOARD_KINDS);
    let again = Kind::Button {
        label: "Again".into(),
        icon: None,
        weight: backspin_contract::view::Weight::Normal,
        is_busy: false,
    };
    let shows = vec![
        stands("Guide", Stands::Around, "/controls", column(vec![original(), line("Space plays")])),
        stands("Again", Stands::Beside, "/controls", again.into()),
        stands("Economy", Stands::Beside, "/timeline", line("Full buy")),
        stands("Coach", Stands::Beside, "/details", text("Ask your coach", TextStyle::Body)),
        stands("Send", Stands::Beside, "/actions", line("Send")),
    ];
    let (mut rig, _host, _dir) = with("areas-room", shows);
    shot(&mut rig, "areas-room");
    let (places, before) = (rig.places(), plain.places());
    assert!(places.picture.height() < before.picture.height(), "the picture gives it up");
    let at = |words: &str| rig.harness.get_by_label(words).rect();
    let (guide, again) = (at("Space plays"), at("Again"));
    assert!(guide.top() >= places.controls.bottom() && again.left() >= places.controls.right());
    let economy = at("Full buy");
    assert!(economy.top() >= places.strip.bottom() && economy.bottom() <= places.controls.top());
    let card = places.around.card;
    assert!(card.contains_rect(guide) && card.contains_rect(economy));
    assert!(places.aside.contains_rect(at("Ask your coach")));
    assert!(places.aside.contains_rect(at("Send")));
    assert_the_hands_work(&mut rig);
}

#[test]
fn a_wrap_around_the_player_leaves_it_whole_and_stands_on_a_card() {
    let (plain, _dir) = board("areas-wrap-plain", Mode::Viewer, None, BOARD_KINDS);
    let over = Node { children: vec![original(), line("Over it")], ..Kind::Stack.into() };
    let (rig, _host, _dir) = with("areas-over", vec![stands("Over", Stands::Around, "", over)]);
    assert!(says(&rig, "Over it"));
    assert_eq!(rig.places(), plain.places(), "nothing moves for what lies over it");

    let banner = column(vec![text("Match point", TextStyle::Heading), grows(original())]);
    let (mut rig, _host, _dir) = with(
        "areas-banner",
        vec![stands("Banner", Stands::Around, "", spaced(banner, Space::Small))],
    );
    shot(&mut rig, "areas-banner");
    let banner = rig.harness.get_by_label("Match point").rect();
    let picture = rig.places().picture;
    assert!(banner.bottom() < picture.top() && picture.is_positive());
    let level = |arrow: &str| button(&rig, &[arrow]).center().y;
    assert_eq!(level("Previous clip"), level("Next clip"), "the arrows");
    let whole: Rect = plain.places().around.card.union(plain.places().aside);
    assert!(whole.contains(pos2(picture.right(), picture.bottom())));
    assert_the_hands_work(&mut rig);
}
