//! Add-ons that show a part of the app their own way (`ui_view::Pick`), with the host played by the
//! test: the one the user switches on has the player, the next one waits, the choice comes back with
//! the app, and switched off everything is as in Backspin. On the settings' pages and in the quick
//! settings Backspin's own makes room for what stands with it and still works.

use backspin_contract::Blob;
use backspin_contract::link::{AddonState, ToHost};
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::{Contribution, Place, Stands};
use backspin_contract::view::{Arrange, Arranged, Kind, Node};
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect};
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::host_walkthrough::{click, of_game, start, start_with, words};
use super::viewer_walkthrough::open_viewer;
use super::{Clip, Stage, shots_on};
use crate::app::frame::QUICK_SETTINGS;
use crate::app::host::fake::FakeHost;
use crate::app::nav::{Page, Section};
use crate::app::ui_state::UiState;

/// An add-on that is off and has these.
fn with(id: &str, contributions: Vec<Contribution>) -> AddonState {
    let setup = Setup { contributions, ..Setup::default() };
    let package = Package { id: id.to_owned(), name: id.to_owned(), setup, ..Package::default() };
    AddonState { package, ..AddonState::default() }
}

/// What `id` of an add-on is in `area`.
fn stands(id: &str, stands: Stands, area: &str) -> Contribution {
    let own = Contribution::new(id, Place::Region(area.to_owned()), "One of its own");
    Contribution { stands, ..own }
}

/// An add-on that is off and has a player of its own.
fn addon(id: &str) -> AddonState {
    with(id, vec![stands("player", Stands::Instead, "backspin/player")])
}

fn column(children: Vec<Node>) -> Node {
    Node { children, ..Kind::Column.into() }
}

/// Backspin's own page or part, in a view that stands around it or instead.
fn original() -> Node {
    Kind::Original.into()
}

fn rect(stage: &Stage, words: &str) -> Rect {
    stage.harness.get_by_label(words).rect()
}

fn has(stage: &Stage, role: Role, name: &str) -> bool {
    stage.harness.query_by_role_and_label(role, name).is_some()
}

/// How many views the host was told to close since it was asked last.
fn closed(host: &FakeHost) -> usize {
    host.take_told().iter().filter(|told| matches!(told, ToHost::Hide(_))).count()
}

/// The add-on's words over the app's picture and controls.
fn player(says: &str) -> Node {
    let part = |name: &str| -> Node {
        let name = format!("backspin/player/{name}");
        Kind::Region { name, subject: Blob::default() }.into()
    };
    let mut picture = part("picture");
    picture.look.grow = 1.0;
    Node { children: vec![words(says), picture, part("controls")], ..Kind::Column.into() }
}

fn host() -> FakeHost {
    FakeHost::new(vec![addon("coach"), addon("rival")])
        .with_view("coach/player", player("What the coach says"))
        .with_view("rival/player", player("What the rival says"))
}

fn switch(stage: &mut Stage, id: &str, is_on: bool) {
    stage.harness.state().host.places.switch(id, is_on);
    stage.settle();
}

fn says(stage: &Stage, who: &str) -> bool {
    let words =
        if who.contains(' ') { format!("What the {who}") } else { format!("What the {who} says") };
    stage.harness.query_by_label(&words).is_some()
}

#[test]
fn the_player_the_user_switched_on_stays_theirs_after_a_restart() {
    let host = host();
    let clips = [Clip::new(1).real()];
    let mut stage = start_with("areas-pick", &host, &UiState::default(), &clips);
    open_viewer(&mut stage, 1);
    assert!(!says(&stage, "coach") && !says(&stage, "rival"), "both are off");
    switch(&mut stage, "coach", true);
    assert!(says(&stage, "coach"));
    if shots_on() {
        shots::save(&stage.harness, "areas-app").unwrap();
    }
    switch(&mut stage, "rival", true);
    assert!(says(&stage, "coach") && !says(&stage, "rival"), "the second one waits");

    // The app writes its own file and is started again on it.
    let world = stage.into_world();
    let mut parts = world.parts();
    parts.host = host.parts();
    let mut stage = world.start_with(parts);
    stage.settle();
    open_viewer(&mut stage, 1);
    assert!(says(&stage, "coach"), "the choice was kept");

    switch(&mut stage, "coach", false);
    assert!(!says(&stage, "coach") && says(&stage, "rival"), "the one that waited is next");
    switch(&mut stage, "rival", false);
    assert!(!says(&stage, "coach") && !says(&stage, "rival"), "everything as in Backspin");
    assert_eq!(stage.harness.state().ui_state.areas.in_force, [], "nobody has an area any more");
}

/// Regression: the pick of a tab lay in the bounded cache of what views showed last.
#[test]
fn a_tab_the_user_picked_is_theirs_after_a_restart() {
    let mut league = with("league", vec![Contribution::new("page", Place::Page, "Match")]);
    league.package.setup.regions = vec!["match".to_owned()];
    let guest = |id: &str, title: &str| {
        let own = stands("own", Stands::Beside, "league/match");
        with(id, vec![Contribution { title: title.to_owned(), ..own }])
    };
    let mut all = vec![league, guest("notes", "Notes"), guest("tips", "Tips")];
    for own in &mut all {
        own.is_on = true;
    }
    let how = Arranged { how: Arrange::Tabs, ..Arranged::default() };
    let name = "league/match".to_owned();
    let region = Kind::Region { name, subject: Blob::default() };
    let region = Node { children: vec![Kind::Arranged(how).into()], ..region.into() };
    let host = FakeHost::new(all)
        .with_view("league/page", region)
        .with_view("notes/own", words("Ward the river"))
        .with_view("tips/own", words("Buy boots"));
    let mut stage = start("areas-tab", &host, &UiState::default());
    click(&mut stage, Role::Tab, "Match");
    let has = |stage: &Stage, words: &str| stage.harness.query_by_label(words).is_some();
    assert!(has(&stage, "Ward the river") && !has(&stage, "Buy boots"));
    click(&mut stage, Role::Tab, "Tips");
    assert!(has(&stage, "Buy boots"));

    let world = stage.into_world();
    let mut parts = world.parts();
    parts.host = host.parts();
    let mut stage = world.start_with(parts);
    stage.settle();
    click(&mut stage, Role::Tab, "Match");
    assert!(has(&stage, "Buy boots") && !has(&stage, "Ward the river"), "the choice was kept");
}

/// A page is as high as it is with everybody in it, and scrolls so.
#[test]
fn a_settings_page_makes_room_for_what_stands_with_it() {
    let own = vec![
        stands("tip", Stands::Beside, "backspin/settings/recording"),
        stands("check", Stands::Around, "backspin/settings/audio"),
    ];
    let host = FakeHost::new(vec![with("guide", own)])
        .with_view("guide/tip", words("What your card can do"))
        .with_view("guide/check", column(vec![words("Can you hear it?"), original()]));
    let mut stage = start("areas-settings", &host, &UiState::default());
    switch(&mut stage, "guide", true);
    stage.open(Page::Settings(Section::Recording));
    stage.harness.get_by_label("What your card can do").scroll_to_me();
    stage.settle();
    let tip = rect(&stage, "What your card can do");
    let lists = stage.harness.get_all_by_role(Role::ComboBox).map(|own| own.rect().bottom());
    let last = lists.fold(0.0, f32::max);
    assert!(tip.top() > last && tip.top() < last + 160.0, "under the last row: {tip:?}, {last}");
    if shots_on() {
        shots::save(&stage.harness, "areas-settings-recording").unwrap();
    }

    closed(&host);
    stage.open(Page::Settings(Section::Audio));
    assert_eq!(closed(&host), 1, "its view on the page before is closed at once");
    let above = rect(&stage, "Can you hear it?");
    let first = stage.harness.get_all_by_role(Role::Switch).next().expect("a switch").rect();
    assert!(above.bottom() < first.top(), "{above:?} over the page");
    let before = stage.harness.state().settings.settings().clone();
    click(&mut stage, Role::Switch, "Other apps");
    assert_ne!(*stage.harness.state().settings.settings(), before, "the app's hands work there");
    if shots_on() {
        shots::save(&stage.harness, "areas-settings-audio").unwrap();
    }
    stage.open(Page::Library);
    assert_eq!(closed(&host), 1, "with the settings");
}

/// The tabs are of Backspin's page, so they are there where that is; the way back always is.
#[test]
fn a_page_of_a_game_an_add_on_has_its_own_way() {
    let runs = Contribution::new("runs", Place::GameSettings, "Runs");
    let own = vec![stands("game", Stands::Instead, "backspin/settings/games")];
    let host = FakeHost::new(vec![with("guide", own), with("aim", vec![runs])])
        .with_view("guide/game", words("What the guide says of this game"))
        .with_view("aim/runs", words("Your last run"));
    let mut stage = start("areas-game", &host, &UiState::default());
    switch(&mut stage, "aim", true);
    stage.open(Page::Settings(Section::Games));
    of_game(&mut stage, "cs2");
    assert!(has(&stage, Role::Tab, "Recording") && has(&stage, Role::Tab, "Runs"));
    switch(&mut stage, "guide", true);
    assert!(says(&stage, "guide says of this game"));
    assert!(!has(&stage, Role::Tab, "Recording") && !has(&stage, Role::Tab, "Runs"));
    if shots_on() {
        shots::save(&stage.harness, "areas-settings-game").unwrap();
    }
    click(&mut stage, Role::Button, "More");
    click(&mut stage, Role::MenuItem, "Runs");
    assert!(stage.harness.query_by_label("Your last run").is_some(), "what the tab had");
    stage.harness.key_press(Key::Escape);
    stage.settle();

    let both = column(vec![words("What the guide says of this game"), original()]);
    host.now_shows("guide/game", both);
    stage.settle();
    assert!(has(&stage, Role::Tab, "Recording"), "with Backspin's page");
    click(&mut stage, Role::Tab, "Audio");
    assert!(says(&stage, "guide says of this game"), "over each of its tabs");
    click(&mut stage, Role::Link, "Back to Games");
    assert!(!says(&stage, "guide says of this game"), "the gallery is no page of a game");
}

#[test]
fn the_quick_settings_grow_with_what_stands_around_them() {
    let own = vec![stands("tonight", Stands::Around, "backspin/quick")];
    let around = column(vec![original(), words("Tonight: three wins")]);
    let host = FakeHost::new(vec![with("guide", own)]).with_view("guide/tonight", around);
    let mut stage = start("areas-quick", &host, &UiState::default());
    click(&mut stage, Role::Button, QUICK_SETTINGS.get());
    let link =
        |stage: &Stage| stage.harness.get_by_role_and_label(Role::Button, "All settings").rect();
    let before = link(&stage);
    switch(&mut stage, "guide", true);
    // A view lays out what is in it in whole points, the popover its rows as they come.
    let moved = link(&stage).top() - before.top();
    assert!((0.0..1.0).contains(&moved), "Backspin's own stands where it was, moved by {moved}");
    let words = rect(&stage, "Tonight: three wins");
    assert!(words.top() >= before.bottom() - 0.5, "{words:?} under {before:?}");
    if shots_on() {
        shots::save(&stage.harness, "areas-quick").unwrap();
    }
    closed(&host);
    stage.harness.key_press(Key::Escape);
    stage.settle();
    assert_eq!(closed(&host), 1, "it is closed with them");
}

/// The note comes by itself, so what stands at it is asked once the library has the clip, and goes
/// with the note.
#[test]
fn an_add_on_has_its_part_at_the_note_about_a_saved_clip() {
    let own = vec![stands("share", Stands::Beside, "backspin/saved")];
    let host =
        FakeHost::new(vec![with("guide", own)]).with_view("guide/share", words("Send it on"));
    let mut stage = start("areas-saved", &host, &UiState::default());
    switch(&mut stage, "guide", true);
    let note = |stage: &mut Stage, clip: u128| {
        let now = stage.harness.ctx.input(|input| input.time);
        let app = stage.harness.state_mut();
        app.toasts.saved(now, "Clip saved.", None, ClipId::from_u128(clip));
        stage.harness.step();
        stage.harness.step();
    };
    note(&mut stage, 99);
    let own = |stage: &Stage| stage.harness.query_by_label("Send it on").map(|own| own.rect());
    let _stands_by_itself = rect(&stage, "Clip saved.");
    assert_eq!(own(&stage), None, "the library does not have that clip yet");
    note(&mut stage, 1);
    let (words, part) = (rect(&stage, "Clip saved."), own(&stage).expect("the add-on's part"));
    assert!(words.contains_rect(part), "{part:?} in the note {words:?}");
    if shots_on() {
        shots::save(&stage.harness, "areas-saved").unwrap();
    }
    closed(&host);
    stage.harness.get_by_role_and_label(Role::Button, "Dismiss").click();
    stage.harness.step();
    stage.harness.step();
    assert_eq!((own(&stage), closed(&host)), (None, 1), "it is closed with the note");
}

/// It is there while the user looks at the library, also while that lies under the Viewer, and closed
/// with it.
#[test]
fn a_part_of_the_library_is_closed_as_another_page_opens() {
    let own = vec![
        stands("list", Stands::Beside, "backspin/library/rail"),
        stands("bar", Stands::Beside, "backspin/library/selection"),
    ];
    let host = FakeHost::new(vec![with("guide", own)])
        .with_view("guide/list", words("Where next?"))
        .with_view("guide/bar", words("One of them"));
    let mut stage = start("areas-library", &host, &UiState::default());
    switch(&mut stage, "guide", true);
    let has = |stage: &Stage, words: &str| stage.harness.query_by_label(words).is_some();
    assert!(has(&stage, "Where next?") && !has(&stage, "One of them"));
    stage.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    stage.settle();
    assert!(has(&stage, "One of them"), "in the window's head");
    closed(&host);
    stage.open(Page::Settings(Section::Audio));
    assert_eq!(closed(&host), 2);
}
