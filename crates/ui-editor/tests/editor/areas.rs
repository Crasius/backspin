//! The player with add-ons around, beside and instead of its parts: the app's own hands work where
//! the parts stand now, and without an answer everything is where it was.

use backspin_contract::Blob;
use backspin_contract::link::Condition;
use backspin_contract::place::{Content, Contribution, Mark, Place, Stands};
use backspin_contract::view::{Kind, Node, On, Reaction, Space, TextStyle};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, Rect, pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{EditorAction, Labels, Mode};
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

/// The app's own area `name`, in a view.
pub fn region(name: &str) -> Node {
    Kind::Region { name: format!("backspin/{name}"), subject: Blob::default() }.into()
}

fn part(name: &str) -> Node {
    region(&format!("player/{name}"))
}

pub fn grows(mut node: Node) -> Node {
    node.look.grow = 1.0;
    node
}

fn spaced(mut node: Node, gap: Space) -> Node {
    node.look.gap = Some(gap);
    node
}

pub fn original() -> Node {
    Kind::Original.into()
}

pub fn line(words: &str) -> Node {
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
    switch_on(&mut rig);
    (rig, host, dir)
}

pub fn switch_on(rig: &mut Rig) {
    let places = rig.shell().added.as_ref().expect("the add-on's places");
    places.switch("matches", true);
    rig.harness.run_steps(4);
}

pub fn says(rig: &Rig, words: &str) -> bool {
    rig.harness.query_by_label(words).is_some()
}

fn shot(rig: &mut Rig, name: &str) {
    shots::save(&rig.harness, name).unwrap();
}

/// The add-on has nothing to say, so every part is as it was.
pub fn nothing(rig: &mut Rig, host: &Host, id: &str) {
    host.now_shows(id, Content::Nothing);
    rig.harness.run_steps(2);
}

/// Where the button is whose name starts with one of these.
pub fn button(rig: &Rig, starts: &[&str]) -> Rect {
    let is_it = |name: String| starts.iter().any(|own| name.starts_with(own));
    let mut buttons = rig.harness.get_all_by_role(Role::Button);
    let button = buttons.find(|node| node.accesskit_node().label().is_some_and(is_it));
    button.expect("the button").rect()
}

/// Plays, seeks and cuts with the mouse and the keyboard where the parts stand now.
pub fn assert_the_hands_work(rig: &mut Rig) {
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

/// Takes the end of the cut and moves it to the left.
fn hold_the_end(rig: &mut Rig) {
    let handle = vec2(ui_theme::theme::tokens::HANDLE_WIDTH / 2.0 - 6.0, 0.0);
    let from = rig.strip_at(1.0) + handle;
    rig.harness.hover_at(from);
    rig.harness.step();
    rig.harness.drag_at(from);
    rig.harness.step();
    for at in [0.9, 0.8, 0.7] {
        let at = rig.strip_at(at) + handle;
        rig.harness.hover_at(at);
        rig.harness.step();
    }
    rig.harness.step();
}

/// While the user drags an end of the cut, the coach's player arrives, which has no timeline. The
/// strip never sees them let go: the drag is over as if Escape had ended it, and does not go on when
/// the strip is back.
#[test]
fn a_drag_ends_where_it_began_when_its_strip_goes_away() {
    let shows = vec![stands("Coach", Stands::Instead, "", Node::default())];
    let (mut rig, host, _dir) = with("areas-drag", shows);
    nothing(&mut rig, &host, "Coach");
    let trim = |rig: &Rig| rig.shell().editor().trim();
    rig.press(Key::I);
    rig.harness.run_steps(2);
    let before = trim(&rig);
    hold_the_end(&mut rig);
    assert_ne!(trim(&rig), before, "the end follows the hand");

    let blind = column(vec![line("No timeline"), grows(part("picture"))]);
    host.now_shows("Coach", Content::View(blind));
    rig.harness.run_steps(2);
    assert!(says(&rig, "No timeline"));
    assert_eq!(trim(&rig), before, "as it was");
    let at = pos2(rig.places().picture.left() + 40.0, rig.places().picture.center().y);
    rig.harness.drop_at(at);
    rig.harness.run_steps(2);

    nothing(&mut rig, &host, "Coach");
    let at = rig.strip_at(0.3);
    rig.harness.hover_at(at);
    rig.harness.run_steps(3);
    assert_eq!(trim(&rig), before, "nobody holds it any more");

    // A wrap that moves the strip under the hand ends it too: the hand is somewhere else on it.
    hold_the_end(&mut rig);
    let moved = Node { children: vec![part("details"), grows(original())], ..Kind::Row.into() };
    let mut moved = column(vec![grows(moved)]);
    moved.children[0].children[0] = line("Beside it");
    host.now_shows("Coach", Content::View(moved));
    rig.harness.run_steps(2);
    assert_eq!(trim(&rig), before, "the strip is elsewhere");
}

/// The user presses Enter to save the cut in the frame in which a wrap moves the strip under their
/// hand: what is saved is what they had before they took the handle, not where it was let go of.
#[test]
fn a_cut_that_is_saved_as_its_strip_goes_away_is_the_one_before_the_drag() {
    let host = Host::with(vec![stands("Coach", Stands::Instead, "", Node::default())]);
    let mut rig = Rig::open("areas-save", Labels::Off);
    rig.settle("the clip's frames", |shell| shell.editor().frame_count().is_some());
    rig.harness.state_mut().added = Some(host.places());
    rig.harness.run_steps(4);
    switch_on(&mut rig);
    nothing(&mut rig, &host, "Coach");
    // Without its first picture it is a part of the clip, which can be saved.
    rig.press(Key::Period);
    rig.settle_on(1);
    rig.press(Key::I);
    rig.harness.run_steps(2);
    let before = rig.shell().editor().trim();
    hold_the_end(&mut rig);
    assert_ne!(rig.shell().editor().trim(), before);
    let blind = column(vec![line("No timeline"), grows(part("picture"))]);
    host.now_shows("Coach", Content::View(blind));
    rig.press(Key::Enter);
    rig.settle("the new clip", |shell| shell.library.len() == 2 && !shell.editor().is_busy());
    let saved = bsp_media::probe(&rig.shell().library[1].video_path).unwrap();
    assert_eq!(saved.frames, 89, "all but the first, as before the drag");
}

/// Who types a new name while a wrap of the details arrives or goes types on.
#[test]
fn a_name_that_is_half_typed_stays_so_when_something_stands_around_its_field() {
    const NAME: &str = "Clip name";
    let shows = vec![stands("Frame", Stands::Around, "/details", Node::default())];
    let (mut rig, host, _dir) = with("areas-rename", shows);
    nothing(&mut rig, &host, "Frame");
    let field = |rig: &Rig| {
        let field = rig.harness.get_by_role_and_label(Role::TextInput, NAME);
        (field.is_focused(), field.accesskit_node().value())
    };
    let (_, name) = field(&rig);
    let actions = rig.shell().actions.len();
    rig.press(Key::F2);
    rig.harness.step();
    let mut so_far = String::new();
    let mut types = |rig: &mut Rig, letter: &str| {
        rig.harness.event(egui::Event::Text(letter.to_owned()));
        rig.harness.run_steps(2);
        so_far.push_str(letter);
        let (is_focused, value) = field(rig);
        assert!(is_focused, "after {letter:?}");
        assert!(value.as_ref().is_some_and(|own| own.contains(&so_far)), "{so_far:?} in {value:?}");
        assert_ne!(value, name);
        assert_eq!(rig.shell().actions.len(), actions, "nothing is written yet");
    };
    types(&mut rig, "x");
    let around = column(vec![line("Around it"), grows(original())]);
    host.now_shows("Frame", Content::View(around));
    rig.harness.run_steps(2);
    assert!(says(&rig, "Around it"));
    types(&mut rig, "y");
    host.now_shows("Frame", Content::Nothing);
    rig.harness.run_steps(2);
    assert!(!says(&rig, "Around it"));
    types(&mut rig, "z");
}

#[test]
fn a_neighbour_as_high_as_a_page_leaves_the_apps_parts_their_room() {
    let lines = || column((0..60).map(|at| line(&format!("Line {at}"))).collect());
    let shows = vec![
        stands("Tall", Stands::Beside, "/controls", lines()),
        stands("Under", Stands::Beside, "/timeline", lines()),
        stands("Send", Stands::Beside, "/actions", lines()),
        stands("Tips", Stands::Beside, "/details", lines()),
    ];
    let (mut rig, _host, _dir) = with("areas-tall", shows);
    let small = Window { size: MINIMUM_WINDOW.into(), pixels_per_point: 1.0 };
    clip_audit::resize(&mut rig.harness, small);
    let places = rig.places();
    let card = places.around.card;
    for (name, part) in
        [("picture", places.picture), ("strip", places.strip), ("controls", places.controls)]
    {
        assert!(part.is_positive() && card.contains_rect(part), "{name}: {part:?} in {card:?}");
    }
    assert!(places.picture.bottom() <= places.strip.top());
    assert!(places.strip.bottom() <= places.controls.top());
    assert_the_hands_work(&mut rig);
}

/// Add-ons for another game change nothing in this clip's player, not even its gaps.
#[test]
fn who_is_there_for_another_game_leaves_the_player_as_it_is() {
    let (plain, _dir) = board("areas-other-plain", Mode::Viewer, None, BOARD_KINDS);
    let all = [
        (Stands::Beside, "/actions"),
        (Stands::Beside, "/details"),
        (Stands::Beside, "/controls"),
        (Stands::Around, ""),
        (Stands::Instead, "/timeline"),
    ];
    let shows = all.into_iter().enumerate().map(|(at, (how, area))| {
        let (own, content) = stands(&format!("own-{at}"), how, area, line("For the league"));
        (Contribution { game: Some("league-of-legends".to_owned()), ..own }, content)
    });
    let (rig, _host, _dir) = with("areas-other", shows.collect());
    assert!(!says(&rig, "For the league"));
    assert_eq!(rig.places(), plain.places());
}

/// A banner that comes after an ace has nothing to say about this clip, or has not answered yet: both
/// arrows are there, and the scrim beside the card closes the player as always.
#[test]
fn a_wrap_with_nothing_to_say_takes_no_click_and_no_arrow() {
    let shows = vec![stands("Banner", Stands::Around, "", Node::default())];
    let (mut rig, host, _dir) = with("areas-silent", shows);
    let arrows = |rig: &Rig| {
        ["Previous clip", "Next clip"].map(|own| {
            let is_it = |name: String| name.starts_with(own);
            let all = rig.harness.query_all_by_role(Role::Button);
            all.filter(|node| node.accesskit_node().label().is_some_and(is_it)).count()
        })
    };
    let banner = column(vec![line("Ace"), grows(original())]);
    for own in [Content::Nothing, Content::View(banner), Content::Nothing] {
        host.now_shows("Banner", own);
        rig.harness.run_steps(2);
        assert_eq!(arrows(&rig), [1, 1]);
    }
    rig.click_at(button(&rig, &["Previous clip"]).center());
    rig.harness.run_steps(2);
    assert!(rig.took(|action| matches!(action, EditorAction::Open(_))));
    let (card, aside) = (rig.places().around.card, rig.places().aside);
    let gutter = pos2(f32::midpoint(card.right(), aside.left()), card.center().y);
    assert!(card.right() < aside.left(), "there is a gap");
    rig.click_at(gutter);
    rig.harness.run_steps(2);
    assert!(rig.took(|action| matches!(action, EditorAction::Close)));
}

/// The tags' key opens their list in the details. The coach's player, which arrives in the frame it
/// is pressed in, has no details: there is no list to open.
#[test]
fn a_key_of_the_details_is_theirs_while_they_are_there() {
    let tags = |id| {
        let opener = Kind::Opener { label: "Add a tag".to_owned(), key: "F8".to_owned() };
        let own = Node { on: vec![Reaction { on: On::Click, action: 3 }], ..opener.into() };
        (contribution(id, &Place::PlayerDetails, id), Content::View(own))
    };
    let shows = vec![tags("Tags"), stands("Coach", Stands::Instead, "", Node::default())];
    let (mut rig, host, _dir) = with("areas-details-key", shows);
    nothing(&mut rig, &host, "Coach");
    let presses = |rig: &mut Rig| {
        let before = host.acts();
        rig.press(Key::F8);
        rig.harness.run_steps(2);
        host.acts() - before
    };
    assert_eq!(presses(&mut rig), 1, "in the app's own player");
    let blind = column(vec![line("No details"), grows(part("picture"))]);
    host.now_shows("Coach", Content::View(blind));
    assert_eq!(presses(&mut rig), 0, "they go in this frame");
    host.now_shows("Coach", Content::View(coach()));
    assert_eq!(presses(&mut rig), 1, "they come in this frame");
}

/// An add-on that could name moments has none for this clip: a strip in the place of the app's
/// leaves nothing of it out.
#[test]
fn who_has_no_marks_on_the_timeline_is_not_left_out_of_another() {
    let kills = (contribution("kills", &Place::Moments, "Kills"), Content::Marks(Vec::new()));
    let strip = stands("Strip", Stands::Instead, "/timeline", line("Another strip"));
    let host = Host::of(vec![("Notes", vec![kills]), ("Matches", vec![strip])]);
    let (mut rig, _dir) = open("areas-no-marks", Mode::Viewer, &host);
    switch_on(&mut rig);
    assert!(says(&rig, "Another strip") && !says(&rig, "More"));
    host.now_shows("kills", Content::Marks(vec![Mark::default()]));
    rig.harness.run_steps(2);
    assert!(says(&rig, "More"), "now it has one");
}
