//! Trim and full screen with add-ons around, beside and instead of their parts: the app's own hands
//! work where the parts stand now, there is always a way back, and without an answer everything is
//! where it was.

use backspin_contract::link::Condition;
use backspin_contract::place::{Content, Contribution, Place, Stands};
use backspin_contract::view::{Kind, Node, On, Reaction, TextStyle};
use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::kittest::Queryable;
use ui_editor::{EditorAction, Mode};
use ui_player::PlayerState;
use ui_theme::test_support::clip_audit::{self, MINIMUM_WINDOW, Window};
use ui_theme::test_support::shots;

use crate::added::{Host, column, contribution, open, text};
use crate::areas::{
    assert_the_hands_work, button, grows, line, nothing, original, region, says, switch_on,
};
use crate::fixture::BOARD_KINDS;
use crate::full::{enter, has_button, play_to_end, round_four, screen};
use crate::rig::Rig;
use crate::shots::board;

type Shows = Vec<(Contribution, Content)>;

fn stands(id: &str, stands: Stands, area: &str, view: Node) -> (Contribution, Content) {
    let place = Place::Region(format!("backspin/{area}"));
    (Contribution { stands, ..contribution(id, &place, id) }, Content::View(view))
}

/// The page with the add-on, which the user switched on.
fn with(name: &str, mode: Mode, shows: Shows) -> (Rig, Host, impl Sized + use<>) {
    let host = Host::with(shows);
    let (mut rig, dir) = open(name, mode, &host);
    switch_on(&mut rig);
    (rig, host, dir)
}

/// The details and a word on the left, the clip and its controls beside them.
fn cutter() -> Node {
    let mut left = column(vec![
        text("Keep the best second", TextStyle::Heading),
        grows(region("trim/details")),
    ]);
    left.look.width = Some(300.0);
    let clip =
        vec![grows(region("trim/picture")), region("trim/timeline"), region("trim/controls")];
    Node { children: vec![left, grows(column(clip))], ..Kind::Row.into() }
}

/// A line with a key, which the add-on hears.
fn with_key(words: &str, key: &str) -> Node {
    let opener = Kind::Opener { label: words.to_owned(), key: key.to_owned() };
    Node { on: vec![Reaction { on: On::Click, action: 3 }], ..opener.into() }
}

fn presses(rig: &mut Rig, host: &Host, key: Key) -> usize {
    let before = host.acts();
    rig.press(key);
    rig.harness.run_steps(2);
    host.acts() - before
}

#[test]
fn an_add_on_lays_trim_out_and_the_apps_hands_work_there() {
    let (plain, _dir) = board("trim-areas-plain", Mode::Trim, None, BOARD_KINDS);
    let shows = vec![stands("Cutter", Stands::Instead, "trim", cutter())];
    let (mut rig, host, _dir) = with("trim-areas", Mode::Trim, shows);
    let (places, before) = (rig.places(), plain.places());
    assert!(says(&rig, "Keep the best second") && says(&rig, "Sound tracks"));
    assert!(places.picture.left() > before.picture.left() + 280.0, "beside the words");
    assert_eq!(places.toasts, places.picture, "toasts stand in the picture's room");
    shots::save(&rig.harness, "areas-trim").unwrap();
    assert_the_hands_work(&mut rig);
    button(&rig, &["Save as new clip"]);

    // It stops: the app's own page is there in the frame that hears of it.
    let mut addons = rig.shell().added.as_ref().unwrap().addons().as_ref().clone();
    for own in &mut addons {
        own.condition = Condition::Stopped("it crashed".to_owned());
    }
    host.say(addons);
    rig.harness.step();
    assert_eq!(rig.places(), before);
    assert!(!says(&rig, "Keep the best second"));
}

#[test]
fn an_add_ons_trim_page_works_in_the_smallest_window_and_has_the_apps_way_back() {
    let shows = vec![stands("Cutter", Stands::Instead, "trim", cutter())];
    let (mut rig, _host, _dir) = with("trim-areas-small", Mode::Trim, shows);
    ui_theme::theme::activate(&rig.harness.ctx, Theme::Light);
    let small = Window { size: MINIMUM_WINDOW.into(), pixels_per_point: 1.25 };
    clip_audit::resize(&mut rig.harness, small);
    shots::save(&rig.harness, "areas-trim-small-light").unwrap();
    let places = rig.places();
    let page = rig.harness.ctx.content_rect().with_min_y(places.head.bottom());
    for (name, part) in
        [("picture", places.picture), ("strip", places.strip), ("controls", places.controls)]
    {
        assert!(part.is_positive() && page.contains_rect(part), "{name}: {part:?} in {page:?}");
    }
    assert_the_hands_work(&mut rig);
    let back = button(&rig, &["Back"]);
    assert!(places.head.contains_rect(back));
    rig.click_at(back.center());
    rig.harness.run_steps(2);
    let is_left = rig.took(|action| matches!(action, EditorAction::Close));
    assert!(is_left || rig.shell().editor().mode() == Mode::Viewer);
}

#[test]
fn what_stands_around_and_beside_trims_parts_makes_room_for_itself() {
    let (plain, _dir) = board("trim-room-plain", Mode::Trim, None, BOARD_KINDS);
    let around = column(vec![original(), line("Enter saves")]);
    let shows = vec![
        stands("Guide", Stands::Around, "trim/controls", around),
        stands("Again", Stands::Beside, "trim/controls", with_key("Again", "F8")),
        stands("Economy", Stands::Beside, "trim/timeline", line("Full buy")),
        stands("Tips", Stands::Beside, "trim/details", line("Start before the peek")),
        stands("Banner", Stands::Around, "trim", column(vec![line("Ace"), grows(original())])),
    ];
    let (mut rig, host, _dir) = with("trim-room", Mode::Trim, shows);
    shots::save(&rig.harness, "areas-trim-room").unwrap();
    let (places, before) = (rig.places(), plain.places());
    assert!(places.picture.height() < before.picture.height(), "the picture gives it up");
    let at = |words: &str| rig.harness.get_by_label(words).rect();
    let (guide, again) = (at("Enter saves"), at("Again"));
    assert!(guide.top() >= places.controls.bottom() && again.left() >= places.controls.right());
    let economy = at("Full buy");
    assert!(economy.top() >= places.strip.bottom() && economy.bottom() <= places.controls.top());
    assert!(at("Ace").top() >= places.head.bottom() && at("Ace").bottom() <= places.picture.top());
    let size = rig.harness.get_by_label_contains("New size");
    let (tip, size) = (at("Start before the peek"), size.rect());
    assert!(tip.left() > places.picture.right() && tip.bottom() < places.strip.top(), "{tip:?}");
    assert!(size.bottom() <= tip.top(), "below the app's own: {size:?}");
    assert_eq!(presses(&mut rig, &host, Key::F8), 1, "its key");
    assert_the_hands_work(&mut rig);
    for id in ["Guide", "Again", "Economy", "Tips", "Banner"] {
        nothing(&mut rig, &host, id);
    }
    assert_eq!(rig.places(), before, "with nothing to say all is as it was");
}

/// The board with the add-on in full screen, the pointer on the picture.
fn full(name: &str, shows: Shows) -> (Rig, Host, impl Sized + use<>) {
    let (mut rig, host, dir) = with(name, Mode::Viewer, shows);
    rig.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    rig.harness.run_steps(4);
    assert!(rig.shell().editor().is_fullscreen());
    on_picture(&mut rig);
    (rig, host, dir)
}

fn on_picture(rig: &mut Rig) {
    let at = rig.places().picture.center() - vec2(240.0, 60.0);
    rig.harness.hover_at(at);
    rig.harness.step();
}

fn has_dock(rig: &Rig) -> bool {
    rig.harness.query_by_role_and_label(Role::Button, "Moments").is_some()
}

/// Plays until the chrome rested away.
fn rest(rig: &mut Rig) {
    rig.press(Key::Space);
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Playing);
    on_picture(rig);
    rig.harness.run_steps(14);
}

fn rows() -> Shows {
    let guide = column(vec![original(), line("Space plays")]);
    vec![
        stands("Guide", Stands::Around, "full-screen/controls", guide),
        stands("Send", Stands::Beside, "full-screen/controls", with_key("Send", "F8")),
        stands("Live", Stands::Beside, "full-screen/title", line("Round 12")),
    ]
}

#[test]
fn the_rows_of_full_screen_make_room_and_come_back_as_they_were() {
    let (mut plain, ..) = full("full-rows-plain", Vec::new());
    let (mut rig, host, _dir) = full("full-rows", rows());
    ui_theme::theme::activate(&rig.harness.ctx, Theme::Light);
    rig.harness.run_steps(2);
    shots::save(&rig.harness, "areas-full-light").unwrap();
    let (places, before) = (rig.places(), plain.places());
    assert_eq!(places.picture, before.picture, "the picture has the whole screen");
    assert!(places.strip.top() < before.strip.top(), "the strip goes up");
    assert_eq!(places.controls.bottom(), before.controls.bottom());
    let at = |rig: &Rig, words: &str| rig.harness.get_by_label(words).rect();
    let all = ["Space plays", "Send", "Round 12"].map(|own| at(&rig, own));
    assert!(places.controls.contains_rect(all[0]) && places.controls.contains_rect(all[1]));
    assert!(places.head.contains_rect(all[2]) && all[2].left() > at(&rig, "More").right());

    rest(&mut rig);
    rest(&mut plain);
    assert!(!has_dock(&rig) && !says(&rig, "Space plays"), "it goes with the row");
    assert_eq!(presses(&mut rig, &host, Key::F8), 1, "its key works on");
    let moved = rig.places().picture.center() + vec2(40.0, 0.0);
    rig.harness.hover_at(moved);
    rig.harness.step();
    assert!(has_dock(&rig));
    assert_eq!(["Space plays", "Send", "Round 12"].map(|own| at(&rig, own)), all, "at once");
}

/// Who writes a word there while the clip plays on does not lose the field under their hands.
#[test]
fn the_rows_stay_while_the_user_types_in_one() {
    let field = Kind::Field {
        text: String::new(),
        placeholder: "Say something".to_owned(),
        is_secret: false,
        lines: 1,
        suggestions: Vec::new(),
        takes_focus: false,
        icon: None,
    };
    let mut field = Node::from(field);
    field.look.name = "Word".to_owned();
    field.look.width = Some(200.0);
    let shows = vec![stands("Say", Stands::Beside, "full-screen/controls", field)];
    let (mut rig, _host, _dir) = full("full-types", shows);
    rig.press(Key::Space);
    let word = rig.harness.get_by_role_and_label(Role::TextInput, "Word").rect();
    rig.click_at(word.center());
    on_picture(&mut rig);
    rig.harness.run_steps(14);
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Playing);
    assert!(has_dock(&rig), "it stays");
}

/// The clip in full screen at its end, with a clip after it that opens by itself.
fn ended(name: &str, shows: Shows) -> (Rig, Host, ClipId) {
    let host = Host::with(shows);
    let mut rig = screen(name);
    rig.harness.state_mut().added = Some(host.places());
    let (entry, next) = (rig.entry.clone(), round_four(&rig));
    let id = next.entry.id;
    enter(&mut rig, entry, Some(next));
    switch_on(&mut rig);
    play_to_end(&mut rig);
    (rig, host, id)
}

#[test]
fn an_end_of_an_add_ons_own_opens_nothing_by_itself() {
    let view = column(vec![text("How was it?", TextStyle::Heading), with_key("Good", "F8")]);
    let shows = vec![stands("Rate", Stands::Instead, "full-screen/end", view)];
    let (mut rig, host, _) = ended("full-end-own", shows);
    shots::save(&rig.harness, "areas-full-end").unwrap();
    assert!(says(&rig, "How was it?") && !has_button(&rig, "Play next"));
    let before = rig.shell().actions.len();
    rig.harness.run_steps(24);
    assert_eq!(rig.shell().actions.len(), before, "nobody said the next clip is about to open");
    assert_eq!(presses(&mut rig, &host, Key::F8), 1, "its key");

    nothing(&mut rig, &host, "Rate");
    assert!(has_button(&rig, "Play next") && has_button(&rig, "Replay"), "the app's own again");
    rig.press(Key::Space);
    rig.harness.run_steps(2);
    assert!(!has_button(&rig, "Replay"), "it plays again");
}

#[test]
fn what_stands_beside_the_end_stands_below_it_and_the_next_clip_opens() {
    let shows = vec![stands("Tips", Stands::Beside, "full-screen/end", line("Watch your flank"))];
    let (mut rig, _host, next) = ended("full-end-beside", shows);
    let tip = rig.harness.get_by_label("Watch your flank").rect();
    let card = button(&rig, &["Play next"]);
    assert!(tip.top() > card.bottom() && tip.bottom() < rig.places().strip.top(), "{tip:?}");
    rig.harness.run_steps(24);
    assert!(rig.took(|action| *action == EditorAction::Open(next)), "after its countdown");
}
