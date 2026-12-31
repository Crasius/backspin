//! The page's own player in the views of add-ons on it: whose the keys are, what a tool and a key of the
//! details do to it, and when the page is drawn for them while the clip plays.

use backspin_contract::clip::{ClipId, secs};
use backspin_contract::link::ToHost;
use backspin_contract::place::{Content, Place};
use backspin_contract::view::{
    Behaviour, Button, Effect, Gesture, Hand, Icon, Kind, Live, LiveValue, Node, Played,
    PlayerPart, TextStyle, Value, Walk, Weight,
};
use bsp_media::test_support::TempDir;
use bsp_model::time::TimeSpan;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use ui_editor::{EditorAction, Mode};
use ui_player::PlayerState;

use crate::added::{self, Host, acted, column, contribution, open};
use crate::arranged::pick;
use crate::rig::Rig;

/// What the views call the player of the open clip.
const OWN: &str = "own";

/// `children` in a view that knows the player of `clip`.
fn with_player(clip: ClipId, children: Vec<Node>) -> Node {
    let mut view = column(children);
    let own = Played { clip, length: secs(45), ..Played::default() };
    let value = LiveValue::Player(Box::new(own));
    view.look.lives = vec![Live { key: OWN.to_owned(), value, ease: None, action: None }];
    view
}

fn part(clip: ClipId, part: PlayerPart) -> Node {
    Kind::Player { clip, key: OWN.to_owned(), part }.into()
}

/// A button that does this where `what` is done to it.
fn button(label: &str, what: Gesture, does: Vec<Effect>, action: Option<u32>) -> Node {
    let (label, weight) = (label.to_owned(), Weight::Normal);
    let mut button = Node::from(Kind::Button { label, icon: None, weight, is_busy: false });
    button.look.hands = vec![Hand { what, does, action, ..Hand::default() }];
    button
}

const CLICK: Gesture = Gesture::Click(Button::Left);

fn play(is_on: bool) -> Effect {
    Effect::Play(OWN.to_owned(), is_on)
}

/// What hears the time of the player as `action`.
fn says(action: u32) -> (Vec<Effect>, Option<u32>) {
    (vec![play(false), Effect::Says(OWN.to_owned())], Some(action))
}

/// The sample clip with what `view` makes of its number at `place`.
fn opened(name: &str, place: &Place, view: &dyn Fn(ClipId) -> Node) -> (Rig, Host, TempDir) {
    let nothing = Content::View(column(Vec::new()));
    let host = Host::with(vec![(contribution("coach", place, "Coach"), nothing)]);
    let (mut rig, dir) = open(name, Mode::Viewer, &host);
    if *place == Place::PlayerPanel {
        pick(&mut rig, "Coach");
    }
    let clip = rig.shell().editor().clip().expect("the sample clip").id;
    host.now_shows("coach", Content::View(view(ClipId(clip.as_u128()))));
    rig.harness.run_steps(3);
    acted(&host);
    (rig, host, dir)
}

/// The sample clip with these in the panel beside it.
fn beside(name: &str, children: &dyn Fn(ClipId) -> Vec<Node>) -> (Rig, Host, TempDir) {
    opened(name, &Place::PlayerPanel, &|clip| with_player(clip, children(clip)))
}

fn position(rig: &Rig) -> TimeSpan {
    rig.shell().editor().player().position()
}

fn plays(rig: &Rig) -> bool {
    rig.shell().editor().player().state() == PlayerState::Playing
}

fn opens_another(rig: &Rig) -> bool {
    rig.took(|action| matches!(action, EditorAction::Open(_)))
}

/// Regression: Right on the pictures of a view opened the next clip, Space on what has a key of its own played,
/// and Escape in a field left the clip.
#[test]
fn what_has_the_keyboard_in_a_view_has_its_keys_before_the_viewer() {
    let mut mark = column(vec![added::text("Mark", TextStyle::Body)]);
    let hears = |what, action| Hand { what, action: Some(action), ..Hand::default() };
    mark.look.hands = vec![hears(Gesture::Key("Space".to_owned()), 5), hears(CLICK, 6)];
    let field = Kind::Field {
        text: String::new(),
        placeholder: "Who".to_owned(),
        is_secret: false,
        lines: 1,
        suggestions: vec!["Teammate".to_owned()],
        takes_focus: false,
        icon: None,
    };
    let all = |clip| vec![part(clip, PlayerPart::Strip), mark.clone(), field.clone().into()];
    let (mut rig, host, _dir) = beside("added-player-keys", &all);
    let rows = rig.harness.get_all_by_role_and_label(Role::Slider, "Position in the clip");
    let own = rows.max_by(|one, other| one.rect().left().total_cmp(&other.rect().left()));
    own.expect("the row of pictures in the view").focus();
    rig.harness.run_steps(2);
    let before = position(&rig);
    rig.press(Key::ArrowRight);
    rig.harness.run_steps(2);
    assert!(!opens_another(&rig), "the arrows are the pictures'");
    assert_eq!(position(&rig), before + TimeSpan::from_secs(1));
    rig.press(Key::M);
    assert!(rig.shell().editor().playback().muted, "what they do not take is the viewer's");

    rig.harness.get_by_role_and_label(Role::Button, "Mark").focus();
    rig.harness.run_steps(2);
    rig.press(Key::Space);
    rig.harness.run_steps(2);
    assert_eq!((acted(&host), plays(&rig)), (vec![5], false));
    rig.press(Key::ArrowRight);
    assert!(opens_another(&rig), "a button has no use for the arrows");

    let closes = |rig: &Rig| rig.took(|action| *action == EditorAction::Close);
    rig.harness.get_by_role_and_label(Role::TextInput, "Who").focus();
    rig.harness.run_steps(2);
    rig.harness.event(egui::Event::Text("te".into()));
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("Teammate").is_some());
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert!(!closes(&rig), "Escape leaves the field first");
    assert!(rig.harness.query_by_label("Teammate").is_none());
    rig.press(Key::Escape);
    assert!(closes(&rig));
}

/// Regression: the key of a part of the details, and its button in the head, had the add-on hear a plain click:
/// no time came with it, and what the click does in the app by itself did not happen.
#[test]
fn a_key_and_a_tool_of_the_details_do_all_that_a_click_does() {
    let tool = |icon: Icon, (hint, key): (&str, &str), (does, action)| {
        let mut tool = button("", CLICK, does, action);
        let weight = Weight::Quiet;
        tool.kind = Kind::Button { label: String::new(), icon: Some(icon), weight, is_busy: false };
        (tool.look.hint, tool.look.key) = (hint.to_owned(), key.to_owned());
        tool
    };
    let tools = [
        tool(Icon::ARROW_COUNTER_CLOCKWISE, ("Note", "Ctrl+Z"), says(2)),
        tool(Icon::PLUS, ("Go on", "Ctrl+Y"), (vec![play(true)], None)),
    ];
    let details = |clip| Node {
        tools: tools.to_vec(),
        ..with_player(clip, vec![added::text("Notes", TextStyle::Heading)])
    };
    let (mut rig, host, _dir) = opened("added-player-details", &Place::PlayerDetails, &details);
    let heard = |host: &Host| {
        let is_it = |told: &ToHost| matches!(told, ToHost::Act { action: 2, value: Value::Number(at), .. } if *at > 0.2);
        host.sent(is_it)
    };
    let play_on = |rig: &mut Rig| {
        rig.started();
        rig.clock.advance(TimeSpan::from_millis(300));
        rig.harness.run_steps(2);
    };
    rig.press_with(Modifiers::CTRL, Key::Y);
    rig.harness.run_steps(2);
    assert!(plays(&rig), "a key of what only does something in the app");
    play_on(&mut rig);
    rig.press_with(Modifiers::CTRL, Key::Z);
    rig.harness.run_steps(2);
    assert_eq!((heard(&host), plays(&rig)), (true, false), "the key");
    assert_eq!(acted(&host), [2]);
    rig.harness.get_by_role_and_label(Role::Button, "Go on").click();
    rig.harness.run_steps(2);
    assert!(plays(&rig));
    play_on(&mut rig);
    rig.harness.get_by_role_and_label(Role::Button, "Note").click();
    rig.harness.run_steps(2);
    assert_eq!((heard(&host), plays(&rig)), (true, false), "the button");
}

/// Regression: a key of a part that did nothing, in a group that cannot be used or of an add-on that had
/// stopped, was gone for the viewer too.
#[test]
fn a_part_that_does_nothing_leaves_its_key_to_the_viewer() {
    let mut stands = button("Stand", CLICK, vec![play(false)], None);
    stands.look.key = "Space".to_owned();
    let details = |clip| {
        let mut group = column(vec![stands.clone()]);
        group.look.disabled_because = Some("Nothing plays".to_owned());
        with_player(clip, vec![group])
    };
    let (mut rig, host, _dir) = opened("added-player-shut", &Place::PlayerDetails, &details);
    let presses = |rig: &mut Rig| {
        rig.press(Key::Space);
        rig.harness.run_steps(2);
        plays(rig)
    };
    assert!(presses(&mut rig), "the group cannot be used");
    let clip = ClipId(rig.shell().editor().clip().expect("the sample clip").id.as_u128());
    let open = |clip| with_player(clip, vec![stands.clone()]);
    host.now_shows("coach", Content::View(open(clip)));
    rig.harness.run_steps(3);
    assert!(!presses(&mut rig), "it is the part's now, which has the clip stand");
    assert!(!presses(&mut rig), "each time");
    host.stops();
    rig.harness.run_steps(3);
    assert!(presses(&mut rig), "the add-on does not run");
}

/// Regression: a list that is walked up and down kept Left and Right from the viewer, and one that is walked
/// across Up and Down.
#[test]
fn a_list_keeps_only_the_arrows_it_is_walked_with() {
    let list = |way, label| {
        let mut list = column(vec![button(label, CLICK, Vec::new(), Some(4))]);
        list.look.does = Some(Box::new(Behaviour::Walk { way }));
        list
    };
    let all = |_| vec![list(Walk::Across, "Across"), list(Walk::Down, "Down")];
    let (mut rig, _host, _dir) = beside("added-player-walk", &all);
    let volume = |rig: &Rig| rig.shell().editor().playback().volume;
    let on = |rig: &mut Rig, label: &str, key| {
        rig.harness.get_by_role_and_label(Role::Button, label).focus();
        rig.harness.run_steps(2);
        rig.press(key);
        rig.harness.run_steps(2);
    };
    let before = volume(&rig);
    on(&mut rig, "Down", Key::ArrowDown);
    assert!((volume(&rig) - before).abs() < f32::EPSILON, "the list's");
    on(&mut rig, "Across", Key::ArrowDown);
    assert!(volume(&rig) < before, "the viewer's");
    on(&mut rig, "Across", Key::ArrowRight);
    assert!(!opens_another(&rig), "the list's");
    on(&mut rig, "Down", Key::ArrowRight);
    assert!(opens_another(&rig), "the viewer's");
}

/// Regression: the frame that did not show the row of pictures any more still kept its arrows, and the press
/// was lost.
#[test]
fn a_key_of_what_is_gone_is_the_viewers() {
    let (mut rig, host, _dir) =
        beside("added-player-gone", &|clip| vec![part(clip, PlayerPart::Strip)]);
    let rows = rig.harness.get_all_by_role_and_label(Role::Slider, "Position in the clip");
    let own = rows.max_by(|one, other| one.rect().left().total_cmp(&other.rect().left()));
    own.expect("the row of pictures in the view").focus();
    rig.harness.run_steps(2);
    host.now_shows("coach", Content::View(added::text("Nothing to see", TextStyle::Body)));
    rig.press(Key::ArrowRight);
    rig.harness.run_steps(2);
    assert!(opens_another(&rig));
}

/// Regression: two orders of one click were compared with how the clip stood before the first of them.
#[test]
fn what_a_click_has_the_clip_do_happens_in_its_order() {
    let both = |label: &str, first, then| button(label, CLICK, vec![play(first), play(then)], None);
    let all = |_| vec![both("Stand", true, false), both("Go", false, true)];
    let (mut rig, _host, _dir) = beside("added-player-order", &all);
    let click = |rig: &mut Rig, label: &str| {
        rig.harness.get_by_role_and_label(Role::Button, label).click();
        rig.harness.run_steps(2);
    };
    click(&mut rig, "Stand");
    assert!(!plays(&rig), "it stands at last");
    click(&mut rig, "Go");
    assert!(plays(&rig));
    click(&mut rig, "Stand");
    assert!(!plays(&rig));
}

/// Regression: a view that only asks for the time with a click had the whole page drawn for each picture.
#[test]
fn only_a_view_that_shows_the_time_has_the_page_drawn_while_the_clip_plays() {
    let marks = |name: &str, view: &dyn Fn(ClipId) -> Node| {
        let (mut rig, _host, _dir) = opened(name, &Place::PlayerPanel, view);
        rig.press(Key::Space);
        rig.started();
        rig.clock.advance(TimeSpan::from_millis(300));
        rig.harness.run_steps(2);
        rig.shell().editor().player().watched().expect("the page says when it is drawn")
    };
    let (does, action) = says(2);
    let without = marks("added-player-still", &|_| column(Vec::new()));
    let note = |clip| with_player(clip, vec![button("Note", CLICK, does.clone(), action)]);
    let reads = marks("added-player-reads", &note);
    assert_eq!(reads, without, "it costs nothing while the clip plays");
    let shows = marks("added-player-shows", &|clip| {
        with_player(clip, vec![part(clip, PlayerPart::Controls)])
    });
    let more: Vec<_> = shows.at.iter().filter(|at| !without.at.contains(at)).collect();
    assert_eq!(more, [&TimeSpan::ZERO, &TimeSpan::from_secs(1)], "the second it says");
}
