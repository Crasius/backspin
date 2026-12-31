//! The add-ons in the app, with the host played by the test (`host::fake`): their pages in the
//! navigation, the Add-ons page and an add-on's own, the questions they ask, the command search and
//! the first start. With `BSP_SHOTS` set it writes each of them in the dark and the light look, at
//! a large and the smallest window.

use std::cell::{Cell, RefCell};

use backspin_contract::clip::Span;
use backspin_contract::drawing::{Color, Drawing, Shape};
use backspin_contract::layer::Layer;
use backspin_contract::link::{AddonState, FromHost, JobState, ToHost};
use backspin_contract::op::{ClipOp, Op, SheetKind, Target};
use backspin_contract::package::{self, Package, SettingValue};
use backspin_contract::place::{Contribution, Place};
use backspin_contract::view::{Kind, Node, Picture, TextStyle, Weight};
use bsp_draw::reel::Reader;
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::{LayerLook, Place as Stood};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{OverlaySettings, Theme};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2, vec2};
use egui_kittest::kittest::Queryable;
use ui_settings::GameTab;
use ui_theme::test_support::shots;
use ui_view::{Pictures, Shown, form};

use super::viewer_walkthrough::viewer_shown;
use super::{Clip, FakeRecorder, Stage, World, shots_on};
use crate::app::exports::layers::{ForClip, NoLayers};
use crate::app::host::fake::{self, FakeHost};
use crate::app::link::LinkState;
use crate::app::nav::{Page, Section};
use crate::app::ui_state::UiState;
use crate::app::{App, MINIMUM_WINDOW, host};

pub(super) const LARGE: Vec2 = vec2(1440.0, 900.0);
pub(super) const SMALL: Vec2 = vec2(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1]);

pub(super) fn words(text: &str) -> Node {
    Kind::text(text, TextStyle::default()).into()
}

fn host() -> FakeHost {
    FakeHost::new(fake::addons())
        .with_view("matches/matches", words("Three wins today"))
        .with_view("aim/page", words("Your best run"))
        .with_view("aim/status", words("Gold"))
}

/// The app on `host` with a few clips.
pub(super) fn start(name: &str, host: &FakeHost, left: &UiState) -> Stage {
    let clips = [Clip::new(1), Clip::new(2).days_ago(1), Clip::new(3).days_ago(1)];
    start_with(name, host, left, &clips)
}

/// The app on `host` with `clips`.
pub(super) fn start_with(name: &str, host: &FakeHost, left: &UiState, clips: &[Clip]) -> Stage {
    let world = World::new(name);
    world.recorder.serve();
    world.write_clips(clips);
    world.write_ui_state(left);
    let mut parts = world.parts();
    parts.host = host.parts();
    let mut stage = world.start_with(parts);
    stage.settle();
    stage
}

pub(super) fn click(stage: &mut Stage, role: Role, name: &str) {
    stage.harness.get_by_role_and_label(role, name).click();
    stage.settle();
}

fn switch(stage: &mut Stage, name: &str) {
    click(stage, Role::Switch, name);
}

pub(super) fn press(stage: &mut Stage, modifiers: Modifiers, key: Key) {
    stage.harness.key_press_modifiers(modifiers, key);
    stage.settle();
}

#[test]
fn an_add_ons_page_stands_beside_the_clips_until_it_is_switched_off() {
    let host = host();
    let mut stage = start("host-pages", &host, &UiState::default());
    click(&mut stage, Role::Tab, "Match history");
    assert!(matches!(stage.page(), Page::Own(_)));
    assert!(stage.harness.query_by_label("Three wins today").is_some(), "its view is the page");
    assert!(stage.harness.query_by_label("Search clips or tags").is_none(), "nothing of the wall");

    stage.open(Page::Addons);
    switch(&mut stage, "Matches");
    // Others need it, and the question says so.
    click(&mut stage, Role::Button, "Switch off");
    let told = host.take_told();
    let off = ToHost::Switch { addon: "matches".to_owned(), is_on: false };
    assert!(told.contains(&off), "{told:?}");
    stage.open(Page::Library);
    assert!(stage.harness.query_by_role_and_label(Role::Tab, "Match history").is_none());
    assert!(stage.harness.query_by_role_and_label(Role::Tab, "Aim training").is_some());
    for _ in ["Add-ons", "Settings", "its page"] {
        press(&mut stage, Modifiers::ALT, Key::ArrowLeft);
    }
    assert_eq!(stage.page(), Page::Library, "the way back to its page leads home");
}

/// The pages of add-ons in the settings stand in the sidebar by their own titles.
#[test]
fn the_settings_sidebar_has_every_page_of_an_add_on_by_its_title() {
    let mut addons = fake::addons();
    let page = |id: &str, title: &str| Contribution::new(id, Place::Settings, title);
    let aim = addons.iter_mut().find(|addon| addon.package.id == "aim").unwrap();
    aim.package.setup.contributions.extend([page("goals", "Goals"), page("runs", "Runs")]);
    aim.condition = backspin_contract::link::Condition::Working;
    let host = FakeHost::new(addons)
        .with_view("aim/goals", words("No goal yet"))
        .with_view("aim/runs", words("No run yet"));
    let mut stage = start("host-sidebar", &host, &UiState::default());
    stage.open(Page::Settings(Section::General));
    assert!(stage.harness.query_by_label("Runs").is_some());
    click(&mut stage, Role::Button, "Goals");
    assert!(matches!(stage.page(), Page::OwnSettings(_)));
    assert!(stage.harness.query_by_role_and_label(Role::Heading, "Goals").is_some());
    assert!(stage.harness.query_by_label("No goal yet").is_some());
}

/// The settings of an add-on that brings no page for them stand behind "Open", and "Add-ons" stays
/// lit in the sidebar.
#[test]
fn open_leads_to_the_settings_of_an_add_on_without_a_page_of_its_own() {
    let host = host();
    let mut stage = start("host-form", &host, &UiState::default());
    stage.open(Page::Addons);
    click(&mut stage, Role::Button, "Details of Highlights");
    click(&mut stage, Role::Button, "Open");
    assert!(matches!(stage.page(), Page::OneAddon(_)));
    assert!(stage.harness.query_by_role_and_label(Role::Heading, "Highlights").is_some());
    let more = stage.harness.query_all_by_label("Raise At most").count();
    assert_eq!(more, 2, "two settings of one name under two headings stay two");
    switch(&mut stage, "Make a film after each evening");
    let saved =
        |told: &ToHost| matches!(told, ToHost::SaveSettings { addon, .. } if addon == "highlights");
    assert!(host.take_told().iter().any(saved));
    stage.audit("the settings of an add-on");
    stage.open(Page::Addons);
    switch(&mut stage, "Highlights");
    assert!(stage.harness.query_by_role_and_label(Role::Button, "Open").is_none(), "it is off");
}

#[test]
fn what_the_host_refuses_is_said_with_the_add_ons_name() {
    let host = FakeHost::new(from_elsewhere(fake::addons(), "matches"));
    let mut stage = start("host-refusal", &host, &UiState::default());
    let refused = |addon: &str, text: &str| FromHost::Failed {
        addon: addon.to_owned(),
        what: "open".to_owned(),
        text: text.to_owned(),
        detail: String::new(),
    };
    host.say(refused("matches", "Too many of its pages are open"));
    stage.settle();
    let said = stage.harness.query_by_label_contains("Matches: Too many of its pages are open");
    assert!(said.is_some());
    // One that came with Backspin speaks as Backspin does.
    host.say(refused("cs2", "The match is not there yet"));
    stage.settle();
    assert!(stage.harness.query_by_label("The match is not there yet").is_some());
}

#[test]
fn a_question_names_who_asks_and_the_answer_goes_back() {
    let host = FakeHost::new(from_elsewhere(fake::addons(), "highlights"));
    let mut stage = start("host-asks", &host, &UiState::default());
    host.say(FromHost::AskToSend {
        ask: 7,
        addon: "discord".to_owned(),
        clips: vec![host::contract_id(ClipId::from_u128(1))],
        bytes: 48 << 20,
        to: "discord.com".to_owned(),
        knows_user: false,
    });
    stage.settle();
    assert!(stage.harness.query_by_label("Send to discord.com?").is_some());
    assert!(stage.harness.query_by_label_contains("Discord sends to discord.com").is_some());
    click(&mut stage, Role::Button, "Send");
    assert_eq!(answers(&host, 7), Some(true));

    // Without a clip: a storage before its first one, and who knows something, a storage or not.
    let knows = "It has heard your clips or seen your keys, and may send some of that.";
    let set_up = "Clips go there as you set it up.";
    for (ask, addon, why) in
        [(10, "cloud-s3", set_up), (11, "discord", knows), (12, "cloud-s3", knows)]
    {
        let (addon, to) = (addon.to_owned(), "example.org".to_owned());
        let (clips, knows_user) = (Vec::new(), why == knows);
        host.say(FromHost::AskToSend { ask, addon, clips, bytes: 0, to, knows_user });
        stage.settle();
        assert!(stage.harness.query_by_label_contains(why).is_some(), "{why}");
        press(&mut stage, Modifiers::NONE, Key::Escape);
        assert_eq!(answers(&host, ask), Some(false));
    }
    // With a clip in it the question says both.
    host.say(FromHost::AskToSend {
        ask: 13,
        addon: "discord".to_owned(),
        clips: vec![host::contract_id(ClipId::from_u128(1))],
        bytes: 48 << 20,
        to: "discord.com".to_owned(),
        knows_user: true,
    });
    stage.settle();
    for line in ["leaves this PC", knows] {
        assert!(stage.harness.query_by_label_contains(line).is_some(), "{line}");
    }
    press(&mut stage, Modifiers::NONE, Key::Escape);
    assert_eq!(answers(&host, 13), Some(false));

    let op = Op::Confirm {
        title: "Delete the film?".to_owned(),
        text: "Your clips stay.".to_owned(),
        yes: "Delete".to_owned(),
        is_danger: true,
    };
    host.say(FromHost::Ask { ask: 8, addon: "matches".to_owned(), op });
    stage.settle();
    assert!(stage.harness.query_by_label_contains("From the add-on").is_none(), "it is ours");
    press(&mut stage, Modifiers::NONE, Key::Escape);
    assert_eq!(answers(&host, 8), Some(false), "Escape is a no");

    let op = Op::Confirm {
        title: "Backspin Update".to_owned(),
        text: "It is ready.".to_owned(),
        yes: "Install".to_owned(),
        is_danger: false,
    };
    host.say(FromHost::Ask { ask: 9, addon: "highlights".to_owned(), op });
    stage.settle();
    assert!(stage.harness.query_by_label("From the add-on Highlights").is_some(), "it signs");
    press(&mut stage, Modifiers::NONE, Key::Enter);
    assert_eq!(answers(&host, 9), Some(false), "a stray Enter is a no");
}

/// What the user answered to `ask`, when they did.
fn answers(host: &FakeHost, ask: u64) -> Option<bool> {
    host.take_told().into_iter().find_map(|said| match said {
        ToHost::Answer { ask: own, result } if own == ask => Some(result.is_ok()),
        _ => None,
    })
}

#[test]
fn clips_an_add_on_wants_gone_are_asked_for_and_deleted_as_the_users_own() {
    let host = host();
    let mut stage = start("host-delete", &host, &UiState::default());
    click(&mut stage, Role::Tab, "Match history");
    let delete = |clip| {
        let clips = vec![host::contract_id(ClipId::from_u128(clip))];
        let op = Op::Clips(ClipOp::Delete(clips));
        FromHost::Ask { ask: 7, addon: "highlights".to_owned(), op }
    };
    host.say(delete(2));
    stage.settle();
    press(&mut stage, Modifiers::NONE, Key::Enter);
    assert_eq!(answers(&host, 7), Some(false), "the question starts on Cancel");
    assert_eq!(stage.harness.state().library.entries().len(), 3);

    let video = |stage: &Stage| {
        let entry = stage.harness.state().library.entry(ClipId::from_u128(2)).unwrap();
        entry.video_path.clone()
    };
    let video = video(&stage);
    host.say(delete(2));
    stage.settle();
    click(&mut stage, Role::Button, "Delete");
    assert_eq!(answers(&host, 7), Some(true));
    stage.until("the clip gone", |app| app.library.entries().len() == 2);
    assert!(!video.exists());
}

#[test]
fn a_new_host_begins_with_an_empty_screen() {
    let host = host();
    let mut stage = start("host-again", &host, &UiState::default());
    let job = JobState { id: 1, addon: "highlights".to_owned(), ..JobState::default() };
    host.jobs(vec![job.clone()]);
    let op = Op::Confirm {
        title: "Delete the film?".to_owned(),
        text: String::new(),
        yes: "Delete".to_owned(),
        is_danger: true,
    };
    host.say(FromHost::Ask { ask: 3, addon: "highlights".to_owned(), op });
    stage.settle();
    assert!(stage.harness.state().host.asks.is_open());
    assert_eq!(stage.harness.state().host.places.jobs().len(), 1);

    let addons = stage.harness.state().host.places.addons().as_ref().clone();
    let welcome = FromHost::Welcome { contract: backspin_contract::CONTRACT, addons };
    host.say(welcome.clone());
    stage.settle();
    assert!(!stage.harness.state().host.asks.is_open(), "nobody waits for the answer any more");
    assert_eq!(stage.harness.state().host.places.jobs().len(), 0);
    assert_eq!(answers(&host, 3), None, "and the new host is not told one");

    // The X on a job, and the host is gone before the next pass tells it.
    host.jobs(vec![job.clone()]);
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Cancel export").click();
    stage.harness.step();
    host.say(welcome);
    host.jobs(vec![job]);
    stage.settle();
    let is_cancel = |told: &ToHost| matches!(told, ToHost::CancelJob(_));
    assert!(!host.take_told().iter().any(is_cancel), "the next host's job of the same number");
}

/// An add-on that is off, brings no game and works in the background.
fn working_alone() -> AddonState {
    let mut works = fake::addons().remove(0);
    works.package.id = "works".to_owned();
    works.package.has_code = true;
    works.package.setup.games.clear();
    works.package.setup.works_in_background = true;
    works.is_on = false;
    works
}

/// How often the recorder was told to look at the settings and the add-ons again.
fn looks(recorder: &FakeRecorder) -> usize {
    recorder.commands().iter().filter(|own| **own == bsp_ipc::Command::ReloadSettings).count()
}

/// Opens the page of `game` in the settings.
pub(super) fn of_game(stage: &mut Stage, game: &str) {
    let settings = &mut stage.harness.state_mut().settings;
    ui_settings::quick::open_game(settings, &GameId::new(game), GameTab::Recording);
    stage.settle();
}

/// A game's page has the settings of add-ons a game can have too, says which are the game's own and
/// lets go of them; without any the tab is not there.
#[test]
fn a_games_page_has_the_settings_of_add_ons_for_it() {
    let host = FakeHost::new(fake::addons());
    let mut stage = start("host-per-game", &host, &UiState::default());
    stage.open(Page::Settings(Section::Games));
    of_game(&mut stage, "cs2");
    click(&mut stage, Role::Tab, "Add-ons");
    assert!(stage.harness.query_by_label("Highlights, Each clip").is_some());
    assert!(stage.harness.query_by_label("Order").is_none(), "a setting that is one for all games");
    assert!(stage.harness.query_by_label("Reset At most").is_none(), "nothing of its own yet");
    let longest = |host: &FakeHost| {
        let addons = host.addons();
        let addon = addons.iter().find(|own| own.package.id == "highlights").unwrap();
        let of = |game| form::standing(addon, game, None)["longest_clip"].clone();
        [of(Some("cs2")), of(None)]
    };
    click(&mut stage, Role::Button, "Raise At most");
    assert_eq!(longest(&host), [9.0, 8.0].map(SettingValue::Number), "for this game alone");
    stage.audit("a game's settings of add-ons");
    click(&mut stage, Role::Button, "Reset At most");
    assert_eq!(longest(&host), [8.0, 8.0].map(SettingValue::Number), "the one for all again");
    assert!(stage.harness.query_by_label("Reset At most").is_none());
    stage.open(Page::Addons);
    switch(&mut stage, "Highlights");
    stage.open(Page::Settings(Section::Games));
    of_game(&mut stage, "cs2");
    assert!(stage.harness.query_by_role_and_label(Role::Tab, "Add-ons").is_none(), "none is on");
}

/// Whichever tab of a game's page shows, its name stands in the same place: on the settings of
/// add-ons, on an add-on's own part, which scrolls away under it, and on one that scrolls itself.
#[test]
fn every_tab_of_a_games_page_says_whose_it_is() {
    let mut addons = fake::addons();
    for (id, title) in [("aim", "Runs"), ("discord", "Ids")] {
        let own = addons.iter_mut().find(|own| own.package.id == id).unwrap();
        let part = Contribution::new("part", Place::GameSettings, title);
        own.package.setup.contributions.push(part);
    }
    let lines = |name: &str| {
        let children = (0..60).map(|at| words(&format!("{name} {at}"))).collect();
        Node { children, ..Node::from(Kind::Column) }
    };
    let scrolls = Node { children: vec![lines("Id")], ..Node::from(Kind::Scroll) };
    let host = FakeHost::new(addons)
        .with_view("aim/part", lines("Run"))
        .with_view("discord/part", scrolls);
    let mut stage = start("host-part-name", &host, &UiState::default());
    let name = |stage: &Stage| {
        let name = stage.harness.query_by_role_and_label(Role::Heading, "Counter-Strike 2");
        name.map(|name| name.rect())
    };
    for size in [LARGE, SMALL] {
        stage.harness.set_size(size);
        stage.settle();
        stage.open(Page::Settings(Section::Games));
        of_game(&mut stage, "cs2");
        let place = name(&stage).expect("on the tab Recording");
        for (tab, first) in
            [("Add-ons", "Highlights, Each clip"), ("Runs", "Run 0"), ("Ids", "Id 0")]
        {
            click(&mut stage, Role::Tab, tab);
            assert_eq!(name(&stage), Some(place), "on the tab {tab} at {size:?}");
            let first = stage.harness.get_by_label(first).rect();
            assert!(first.top() > place.bottom() && first.bottom() < size.y, "{tab}: {first:?}");
            stage.check_frame();
        }
        stage.open(Page::Library);
    }
    stage.open(Page::Settings(Section::Games));
    of_game(&mut stage, "cs2");
    let place = name(&stage).expect("on the tab Recording");
    click(&mut stage, Role::Tab, "Runs");
    stage.harness.get_by_label("Run 59").scroll_to_me();
    stage.settle();
    assert!(name(&stage).is_none_or(|at| at.bottom() < place.top()), "it scrolls away");
}

/// The settings' search finds the page of an add-on by its title, and the key of an add-on from
/// elsewhere.
#[test]
fn the_settings_search_finds_the_pages_and_the_keys_of_add_ons() {
    let mut all = fake::addons();
    all.iter_mut().filter(|own| own.package.id == "cloud-s3").for_each(|own| own.is_on = true);
    let host = FakeHost::new(from_elsewhere(all, "highlights"));
    let mut stage = start("host-search", &host, &UiState::default());
    stage.open(Page::Addons);
    let search = |stage: &mut Stage, words: &str| {
        stage.harness.state_mut().settings_query = words.to_owned();
        stage.settle();
    };
    let has = |stage: &Stage, role, name: &str| {
        stage.harness.query_by_role_and_label(role, name).is_some()
    };
    search(&mut stage, "highlight film");
    assert!(has(&stage, Role::Button, "Keys"), "the page with the key");
    assert!(!has(&stage, Role::Button, "Recording"));
    search(&mut stage, "own storage");
    assert!(has(&stage, Role::Button, "Add-ons"), "the item over its pages");
    click(&mut stage, Role::Button, "Your own storage");
    let Page::OwnSettings(slot) = stage.page() else { panic!("its page in the settings") };
    assert_eq!(stage.harness.state().host.name_of(slot), ("cloud-s3", "settings"));
    assert!(stage.harness.state().settings_query.is_empty(), "the search is over");
}

/// `addons` with the one called `id` made by somebody else.
fn from_elsewhere(mut addons: Vec<AddonState>, id: &str) -> Vec<AddonState> {
    addons.iter_mut().filter(|own| own.package.id == id).for_each(|own| own.is_ours = false);
    addons
}

/// Regression: beside a text field the smallest window leaves a name little room, and it was cut.
#[test]
fn a_long_name_beside_a_field_goes_on_in_the_next_line() {
    const NAME: &str = "Address of the storage your clips go to";
    let mut addons = fake::addons();
    let discord = addons.iter_mut().find(|own| own.package.id == "discord").unwrap();
    let setting = &mut discord.package.setup.settings[0];
    setting.label = NAME.to_owned();
    setting.kind = package::SettingKind::Text { placeholder: String::new() };
    let host = FakeHost::new(addons);
    let mut stage = start("host-long-name", &host, &UiState::default());
    let id = stage.harness.state_mut().host.slot("discord", "");
    stage.open(Page::Addons);
    let ctx = stage.harness.ctx.clone();
    let app = stage.harness.state_mut();
    crate::app::actions::navigate(app, &ctx, crate::app::nav::Move::Open(Page::OneAddon(id)));
    stage.harness.set_size(SMALL);
    stage.settle();
    stage.harness.get_by_role_and_label(Role::TextInput, NAME).scroll_to_me();
    stage.settle();
    let shapes = &stage.harness.output().shapes;
    let named = shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.job.text == NAME => Some(&text.galley),
        _ => None,
    });
    let named = named.expect("the name is painted");
    assert!(named.rows.len() > 1 && !named.elided, "{} lines", named.rows.len());
}

/// Regression: only games counted, so the first add-on that works in the background left the
/// recorder without its host until the settings were saved.
#[test]
fn the_recorder_looks_again_when_an_add_on_without_a_game_needs_its_host() {
    let host = FakeHost::new(vec![working_alone()]);
    let mut stage = start("host-needs", &host, &UiState::default());
    stage.until("the recorder", |app| app.link.status().is_some());
    stage.open(Page::Addons);
    for times in [1, 2] {
        // On, then off.
        switch(&mut stage, "Matches");
        stage.until_recorder("the recorder looks again", |recorder| looks(recorder) == times);
    }
}

/// Regression: the switch counted as soon as the user pressed it, so with another notice in between
/// the recorder read the old choices, and nothing followed once the host had kept the new one.
#[test]
fn the_recorder_looks_again_once_the_host_confirmed_the_switch() {
    let host = FakeHost::new(vec![working_alone()]);
    let mut stage = start("host-needs-confirmed", &host, &UiState::default());
    stage.until("the recorder", |app| app.link.status().is_some());
    stage.open(Page::Addons);
    host.hold();
    switch(&mut stage, "Matches");
    host.jobs(Vec::new());
    stage.settle();
    assert!(stage.harness.state().host.places.addons()[0].is_on, "the user sees it at once");
    assert_eq!(looks(&stage.world.recorder), 0, "the host has not kept it yet");
    host.confirm();
    stage.harness.ctx.request_repaint();
    stage.until_recorder("the recorder looks again", |recorder| looks(recorder) == 1);
}

/// Regression: the recorder kept the tray entries of the package before, whose picks the host no
/// longer takes.
#[test]
fn the_recorder_looks_again_when_another_package_has_an_entry_of_the_tray() {
    let mut lamp = working_alone();
    lamp.is_on = true;
    lamp.stamp = 1;
    lamp.package.setup.contributions = vec![Contribution::new("on", Place::Tray, "Light up")];
    let host = FakeHost::new(vec![lamp.clone()]);
    let mut stage = start("host-tray", &host, &UiState::default());
    stage.until("the recorder", |app| app.link.status().is_some());
    stage.settle();
    assert_eq!(looks(&stage.world.recorder), 0, "it read this one itself");
    lamp.stamp = 2;
    host.say(FromHost::Addons(vec![lamp]));
    stage.until_recorder("the recorder looks again", |recorder| looks(recorder) == 1);
}

/// The recorder starts no host for a game no add-on reads, so the app says that it has one: a video
/// nobody waits for has to wait for that game too. It says so again to a new recorder and for a new
/// host, and once to each.
#[test]
fn the_recorder_hears_of_every_host_the_app_has() {
    let told = |recorder: &FakeRecorder| {
        recorder.commands().iter().filter(|own| **own == bsp_ipc::Command::HostRuns).count()
    };
    let host = FakeHost::new(fake::addons());
    let mut stage = start("host-told", &host, &UiState::default());
    stage.until_recorder("the recorder hears of the host", |recorder| told(recorder) == 1);
    // The next one was there before the app saw the first one go.
    host.is_another();
    stage.harness.ctx.request_repaint();
    stage.until_recorder("the recorder hears of the next host", |recorder| told(recorder) == 2);
    let addons = stage.harness.state().host.places.addons().as_ref().clone();
    host.say(FromHost::Welcome { contract: backspin_contract::CONTRACT, addons });

    stage.world.recorder.stop();
    stage.until("it to be gone", |app| *app.link.state() == LinkState::Offline);
    let before = told(&stage.world.recorder);
    stage.harness.state_mut().link.start_recorder();
    stage.until_recorder("the next recorder hears of it", |recorder| told(recorder) == before + 1);
    stage.settle();
    assert_eq!(told(&stage.world.recorder), before + 1, "once");
}

/// Regression: the word went out once, so a recorder that was away in that moment never heard it.
#[test]
fn a_recorder_that_was_away_looks_again_once_it_is_back() {
    let host = FakeHost::new(vec![working_alone()]);
    let mut stage = start("host-needs-later", &host, &UiState::default());
    stage.until("the recorder", |app| app.link.status().is_some());
    stage.world.recorder.stop();
    stage.until("it to be gone", |app| *app.link.state() == LinkState::Offline);
    stage.open(Page::Addons);
    switch(&mut stage, "Matches");
    stage.until("the add-on to be on", |app| app.host.places.addons()[0].is_on);
    assert_eq!(looks(&stage.world.recorder), 0);
    stage.harness.state_mut().link.start_recorder();
    stage.until_recorder("the recorder looks again", |recorder| looks(recorder) == 1);
    stage.settle();
    assert_eq!(looks(&stage.world.recorder), 1, "it is told once");
}

/// Regression: each name an add-on made up stayed for good, and so did each game it once drew.
#[test]
fn what_an_add_on_names_once_is_not_kept_for_good() {
    let art = |game: &str| Kind::Picture(Picture::Game(game.to_owned())).into();
    let host = FakeHost::new(fake::addons()).with_view("matches/matches", art("no-such-game"));
    let mut stage = start("host-names", &host, &UiState::default());
    let slots = stage.harness.state().host.slots();
    for ask in 0..3 {
        let op = Op::Open(Target::Page(format!("matches/none-{ask}")));
        host.say(FromHost::Ask { ask, addon: "matches".to_owned(), op });
        stage.settle();
    }
    assert_eq!(stage.harness.state().host.slots(), slots, "a page nobody has");

    click(&mut stage, Role::Tab, "Match history");
    assert_eq!(stage.harness.state().pictures.games(), 1);
    stage.open(Page::Library);
    for _ in 0..100 {
        stage.harness.step();
    }
    assert_eq!(stage.harness.state().pictures.games(), 0, "nobody draws it any more");
}

#[test]
fn a_clip_an_add_on_changed_is_read_again_and_not_the_library() {
    let host = host();
    let mut stage = start("host-changed", &host, &UiState::default());
    let clip = ClipId::from_u128(2);
    let entry = stage.harness.state().library.entry(clip).unwrap().clone();
    bsp_store::library::set_tags(&stage.library(), &entry, &["ace".to_owned()]).unwrap();
    // Nobody named this one: only a look at the whole folder would find it.
    Clip::new(9).seed(&stage.harness.state().sources.paths, None, |_| {});
    host.say(FromHost::ClipsChanged(vec![host::contract_id(clip)]));
    stage.until("the new tag", |app| app.library.entry(clip).unwrap().sidecar.tags == ["ace"]);
    stage.settle();
    assert_eq!(stage.harness.state().library.entries().len(), 3, "the folder was left alone");
}

/// Regression: an add-on's `open_clip_at` opened the clip at its start.
#[test]
fn a_clip_an_add_on_opens_at_a_time_stands_there() {
    let host = host();
    let clips = [Clip::new(1).real()];
    let mut stage = start_with("host-clip-at", &host, &UiState::default(), &clips);
    let clip = host::contract_id(ClipId::from_u128(1));
    let open = |at| {
        let op = Op::Open(Target::Clip { clip, at: Some(Span(at)) });
        host.say(FromHost::Ask { ask: 3, addon: "matches".to_owned(), op });
    };
    open(400);
    viewer_shown(&mut stage);
    let at = |app: &App| app.stage.editor().player().position().as_millis();
    assert_eq!(at(stage.harness.state()), 400);
    open(200);
    stage.until("the clip, which is open, to go there", |app| at(app) == 200);
}

#[test]
fn a_picture_an_add_on_keeps_anew_is_drawn_anew_under_its_old_name() {
    let host = host();
    let mut stage = start("host-picture", &host, &UiState::default());
    let file = stage.world.scratch.paths().kept_picture_file("matches", "map");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let keep = |width, height| {
        let picture = image::RgbImage::new(width, height);
        picture.save_with_format(&file, image::ImageFormat::Png).unwrap();
    };
    let ctx = stage.harness.ctx.clone();
    let size = move |app: &App| {
        let picture = Picture::Kept("map".to_owned());
        match app.pictures.clone().picture(&ctx, "matches", &picture, vec2(40.0, 40.0)) {
            Shown::Ready(_, size) => Some(size),
            _ => None,
        }
    };
    keep(40, 40);
    stage.until("the first one", |app| size(app) == Some(vec2(40.0, 40.0)));
    keep(40, 20);
    host.say(FromHost::PictureKept { addon: "matches".to_owned(), name: "map".to_owned() });
    stage.settle();
    stage.until("the new one", |app| size(app) == Some(vec2(40.0, 20.0)));
}

#[test]
fn a_small_dialog_goes_with_a_quick_click_beside_it() {
    let host = host().with_view("matches/tags", words("Your tags"));
    let mut stage = start("host-popup", &host, &UiState::default());
    // The user picked it at a button.
    let gear = stage.harness.get_by_role_and_label(Role::Button, "Settings");
    gear.focus();
    let own = gear.rect();
    stage.settle();
    let from = stage.harness.ctx.memory(egui::Memory::focused);
    assert!(from.is_some());
    stage.harness.state().host.places.picked_at(own, from);
    let op = Op::Sheet {
        id: "tags".to_owned(),
        title: "Tags of 1 clip".to_owned(),
        subject: backspin_contract::Blob::default(),
        kind: SheetKind::Popup,
    };
    host.say(FromHost::Ask { ask: 2, addon: "matches".to_owned(), op: op.clone() });
    stage.settle();
    let words = stage.harness.get_by_label("Your tags").rect();
    let below = own.bottom()..own.bottom() + 60.0;
    assert!(below.contains(&words.top()), "it opens under it: {words:?} {own:?}");
    press(&mut stage, Modifiers::NONE, Key::Escape);
    assert_eq!(answers(&host, 2), Some(true), "Escape closes it");
    let focused = stage.harness.ctx.memory(egui::Memory::focused);
    assert_eq!(focused, from, "and what it was picked at has the keyboard again");
    host.say(FromHost::Ask { ask: 3, addon: "matches".to_owned(), op });
    stage.settle();
    assert!(stage.harness.query_by_label("Your tags").is_some());
    // Down and up in one frame.
    let at = egui::pos2(900.0, 700.0);
    for pressed in [true, false] {
        let button = egui::PointerButton::Primary;
        let modifiers = Modifiers::NONE;
        stage.harness.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
    }
    stage.settle();
    assert!(stage.harness.query_by_label("Your tags").is_none());
    assert_eq!(answers(&host, 3), Some(true), "the add-on hears that it closed");
}

#[test]
fn two_add_ons_that_want_one_key_are_told_apart_on_the_page_keys() {
    let mut addons = fake::addons();
    for (at, id) in [(0, "first"), (1, "second")] {
        let mut act = Contribution::new(id, Place::Command, format!("Do the {id}"));
        act.key = Some("Ctrl+Shift+M".to_owned());
        addons[at].is_on = true;
        addons[at].is_ours = false;
        addons[at].package.setup.contributions.push(act);
    }
    let host = FakeHost::new(addons);
    let mut stage = start("host-keys", &host, &UiState::default());
    let ran = |host: &FakeHost| {
        let told = host.take_told();
        let ran = told.into_iter().filter_map(|told| match told {
            ToHost::Run(own) => Some(own.contribution),
            _ => None,
        });
        ran.collect::<Vec<_>>()
    };
    // As Windows says it: Ctrl is both.
    let both = Modifiers::COMMAND | Modifiers::CTRL | Modifiers::SHIFT;
    press(&mut stage, both, Key::M);
    assert_eq!(ran(&host), ["first"]);

    stage.open(Page::Settings(Section::Keys));
    let used = |stage: &Stage, name: &str| {
        stage.harness.query_by_label_contains(&format!("{name} uses Ctrl+Shift+M")).is_some()
    };
    assert!(used(&stage, "Do the first"), "the second one says who has its key");
    if shots_on() {
        stage.harness.set_size(LARGE);
        stage.settle();
        shoot(&mut stage, "host-keys");
    }
    stage.harness.get_by_role_and_label(Role::Button, "Do the second").scroll_to_me();
    stage.settle();
    click(&mut stage, Role::Button, "Do the second");
    press(&mut stage, both, Key::M);
    assert!(used(&stage, "Do the second"), "the user's choice comes first");
    assert_eq!(stage.harness.state().ui_state.addon_keys.len(), 1);
    assert_eq!(ran(&host), Vec::<String>::new(), "a key that is heard for a row runs nothing");

    stage.open(Page::Library);
    press(&mut stage, both, Key::M);
    assert_eq!(ran(&host), ["second"]);
}

/// Regression: only the piece that wishes a key got the one the user gave the action, so the
/// command that does the same outside the library did nothing.
#[test]
fn a_key_of_an_action_works_for_the_piece_that_wishes_none() {
    let mut addons = fake::addons();
    let does = |id: &str, place, key: Option<&str>| {
        let mut act = Contribution::new(id, place, "Send it");
        act.action = Some("send".to_owned());
        act.key = key.map(str::to_owned);
        act
    };
    let pieces = [
        does("send", Place::ClipMenu, Some("Ctrl+Shift+D")),
        does("send-now", Place::Command, None),
    ];
    addons[0].package.setup.contributions.extend(pieces);
    let host = FakeHost::new(addons);
    let left = [("matches/send".to_owned(), "Ctrl+Shift+J".to_owned())];
    let left = UiState { addon_keys: left.into(), ..UiState::default() };
    let mut stage = start("host-shared-key", &host, &left);
    stage.open(Page::Settings(Section::General));
    host.take_told();
    let both = Modifiers::COMMAND | Modifiers::CTRL | Modifiers::SHIFT;
    press(&mut stage, both, Key::J);
    let ran = |told: &ToHost| matches!(told, ToHost::Run(own) if own.contribution == "send-now");
    assert_eq!(host.take_told().iter().filter(|told| ran(told)).count(), 1);
}

#[test]
fn a_page_opens_by_its_key() {
    let mut addons = fake::addons();
    let page = &mut addons[0].package.setup.contributions[0];
    assert_eq!((page.title.as_str(), &page.place), ("Match history", &Place::Page));
    page.key = Some("Ctrl+Shift+A".to_owned());
    addons[0].is_on = true;
    let host = FakeHost::new(addons);
    let mut stage = start("host-page-key", &host, &UiState::default());
    let both = Modifiers::COMMAND | Modifiers::CTRL | Modifiers::SHIFT;
    press(&mut stage, both, Key::A);
    let page = stage.harness.state().history.current();
    let Page::Own(slot) = page else { panic!("{page:?} is open") };
    let host = &stage.harness.state().host;
    assert_eq!(host::pages::added(host, slot).unwrap().contribution.id, "matches");
}

/// Main's rule: Shift held beside one of Backspin's keys changes nothing where no add-on has it.
#[test]
fn backspins_own_keys_work_with_shift_held_too() {
    let mut stage = start("host-shift-held", &host(), &UiState::default());
    press(&mut stage, Modifiers::COMMAND | Modifiers::SHIFT, Key::Comma);
    assert!(matches!(stage.page(), Page::Settings(_)), "{:?}", stage.page());
    press(&mut stage, Modifiers::ALT | Modifiers::SHIFT, Key::ArrowLeft);
    assert_eq!(stage.page(), Page::Library);
}

#[test]
fn ctrl_k_finds_an_action_and_a_page_and_enter_takes_the_first() {
    // Without an add-on from elsewhere that has something to find there is no search.
    let mut stage = start("host-no-commands", &host(), &UiState::default());
    press(&mut stage, Modifiers::COMMAND, Key::K);
    assert!(!stage.harness.state().host.commands.is_open());

    let host = FakeHost::new(from_elsewhere(fake::addons(), "highlights"));
    let mut stage = start("host-commands", &host, &UiState::default());
    press(&mut stage, Modifiers::COMMAND, Key::K);
    stage.harness.event(egui::Event::Text("film".to_owned()));
    stage.settle();
    press(&mut stage, Modifiers::NONE, Key::Enter);
    let ran = |host: &FakeHost| {
        let told = host.take_told();
        told.iter().any(|said| matches!(said, ToHost::Run(own) if own.contribution == "new"))
    };
    assert!(ran(&host));

    press(&mut stage, Modifiers::COMMAND, Key::K);
    stage.harness.event(egui::Event::Text("stor".to_owned()));
    stage.settle();
    press(&mut stage, Modifiers::NONE, Key::Enter);
    assert_eq!(stage.page(), Page::Settings(Section::Storage));

    stage.open(Page::Library);
    press(&mut stage, Modifiers::COMMAND, Key::H);
    assert!(ran(&host), "its key runs it without the search");
}

/// Main has no first start, so without an add-on that asks something nobody sees one.
#[test]
fn a_first_start_shows_the_library_at_once() {
    let host = host();
    let new = UiState { setup_seen: false, ..UiState::default() };
    let mut stage = start("host-first-none", &host, &new);
    assert_eq!(stage.page(), Page::Library);
    assert!(stage.harness.query_by_label("Search clips or tags").is_some());
    assert!(stage.harness.state().ui_state.setup_seen);
    stage.check_frame();
}

#[test]
fn a_first_start_has_the_pages_of_add_ons_that_ask_once() {
    let mut addons = fake::addons();
    for (id, title) in [("matches", "Your matches"), ("discord", "Your channel")] {
        let own = addons.iter_mut().find(|own| own.package.id == id).unwrap();
        own.package.setup.contributions.push(Contribution::new("first", Place::FirstStart, title));
    }
    let host = FakeHost::new(addons)
        .with_view("matches/first", words("Which one do you use?"))
        .with_view("discord/first", words("Which one is yours?"));
    let new = UiState { setup_seen: false, ..UiState::default() };
    let mut stage = start("host-first", &host, &new);
    for (page, way) in [("Which one do you use?", "Continue"), ("Which one is yours?", "Done")] {
        assert!(stage.harness.query_by_label(page).is_some(), "{page}");
        stage.check_frame();
        click(&mut stage, Role::Button, way);
    }
    assert_eq!(stage.page(), Page::Library);
    let world = stage.into_world();
    assert!(world.parts().ui_state.value.setup_seen, "it is through for good");
}

/// With every add-on off no host runs, and none of them stands anywhere.
#[test]
fn a_backspin_with_every_add_on_off_runs_no_host() {
    let mut addons = fake::addons();
    for own in &mut addons {
        own.is_on = false;
    }
    let host = FakeHost::new(addons);
    let mut stage = start("host-all-off", &host, &UiState::default());
    assert_only_records(&stage, &host);
    assert_eq!(host.take_told(), [], "nobody asked for the host");
    stage.open(Page::Addons);
    assert!(host.is_up(), "the list of add-ons is the host's");
    assert!(stage.harness.query_by_role_and_label(Role::Switch, "Discord").is_some());
    stage.open(Page::Library);
    assert_only_records(&stage, &host);
}

/// The smallest Backspin: no host runs, and nothing of an add-on stands anywhere.
fn assert_only_records(stage: &Stage, host: &FakeHost) {
    assert!(!host.is_up(), "no host runs");
    let places = &stage.harness.state().host.places;
    for piece in fake::addons().iter().flat_map(|addon| &addon.package.setup.contributions) {
        let there = places.at_every_game(&piece.place);
        assert!(there.is_empty(), "{:?} shows {:?}", piece.place, there[0].contribution.title);
    }
    assert!(stage.harness.query_by_role(Role::Tab).is_none(), "the library has no navigation");
}

/// The two example themes, as their packages say them, beside the other add-ons.
fn with_themes() -> FakeHost {
    let themes = [
        include_str!("../../../../../addons/examples/theme-hearth/addon.json"),
        include_str!("../../../../../addons/examples/theme-blueprint/addon.json"),
    ];
    let state = |json: &str| AddonState {
        package: serde_json::from_str::<Package>(json).unwrap(),
        is_on: true,
        ..AddonState::default()
    };
    FakeHost::new(fake::addons().into_iter().chain(themes.map(state)).collect())
        .with_view("matches/matches", words("Three wins today"))
}

#[test]
fn a_theme_is_picked_in_the_settings_worn_at_once_and_kept() {
    let host = with_themes();
    let mut stage = start("host-look", &host, &UiState::default());
    let ground = |stage: &Stage| ui_theme::theme::palette(&stage.harness.ctx).frame;
    let own = ground(&stage);
    stage.open(Page::Settings(Section::General));
    click(&mut stage, Role::ComboBox, "Colours");
    click(&mut stage, Role::MenuItemCheckBox, "Hearth");
    let hearth = ground(&stage);
    assert_ne!(hearth, own);

    // The next start wears it before a host has said a word.
    let world = stage.into_world();
    let mut parts = world.parts();
    parts.host = host::HostParts::none();
    let mut stage = world.start_with(parts);
    stage.settle();
    assert_eq!(ground(&stage), hearth);

    // With the host the choice can be taken back.
    let world = stage.into_world();
    let mut parts = world.parts();
    parts.host = with_themes().parts();
    let mut stage = world.start_with(parts);
    stage.settle();
    stage.open(Page::Settings(Section::General));
    click(&mut stage, Role::ComboBox, "Colours");
    click(&mut stage, Role::MenuItemCheckBox, "Backspin");
    assert_eq!(ground(&stage), own);
}

/// An add-on with colours of its own wears them on its page, and the app around it stays as it is.
#[test]
fn an_add_ons_page_wears_its_own_colours() {
    let mut addons = fake::addons();
    let own = [("frame", "#0a1420"), ("text_primary", "#f0e6d2"), ("accent", "#c8aa6e")];
    let light = [("frame", "#f3ecdc"), ("text_primary", "#2b2110"), ("accent", "#8a6a1f")];
    addons[0].package.setup.look = Some(package::Theme::both(own, light));
    let id = addons[0].package.id.clone();
    let host = FakeHost::new(addons).with_view("matches/matches", history());
    let mut stage = start("host-own-look", &host, &UiState::default());
    click(&mut stage, Role::Tab, "Match history");
    if shots_on() {
        shoot(&mut stage, "own-look");
    }
    assert!(stage.harness.state().host.places.look_of(&id).is_some());
}

/// A layer of the first add-on.
fn a_layer() -> Contribution {
    let mut layer = Contribution::new("keys", Place::Overlay, "Keys");
    layer.layer = Some(Box::new(Layer::default()));
    layer
}

/// Shows the overlay on every clip, the layer `name` in `look`.
fn shows(stage: &mut Stage, name: &str, look: LayerLook) -> InputOverlay {
    let mut overlay = InputOverlay { on: true, ..InputOverlay::default() };
    overlay.layers.insert(name.to_owned(), look);
    let mut all = OverlaySettings::default();
    all.set_for_all(overlay.clone());
    stage.harness.state_mut().settings.set_overlay(all, 0.0);
    overlay
}

/// What an add-on draws over a clip comes to an export as the player shows it: where the user put
/// it, in the colours worn, for the whole clip, and not at all once the add-on is off.
#[test]
fn an_export_gets_the_layers_the_player_shows() {
    let mut addons = fake::addons();
    addons[0].package.setup.contributions.push(a_layer());
    let id = addons[0].package.id.clone();
    let piece = format!("{id}/keys");
    let drawing = Drawing::new(216.0, 108.0).rect([0.0; 2], [216.0, 108.0], 4.0, Color::Text);
    let host = FakeHost::new(addons).with_layer(&piece, &drawing, 30);
    let mut stage = start("host-layers", &host, &UiState::default());

    let folder = stage.world.scratch.paths().local_dir().join("layers");
    let entry = stage.harness.state().library.entries()[0].clone();
    let layers = stage.harness.state().exports.layers();
    let of = |overlay: &InputOverlay| {
        let (clip, source) = (entry.id, entry.video_path.clone());
        ForClip { clip, source, range: None, overlay: overlay.clone() }
    };
    let gathered = |stage: &mut Stage, overlay: &InputOverlay| {
        let (_, asked) = layers.ask(of(overlay));
        let ((tell, told), folder) = (std::sync::mpsc::channel(), folder.clone());
        let ctx = stage.harness.ctx.clone();
        // An export's own thread waits for them.
        let write = std::thread::spawn(move || {
            tell.send(asked.write(&folder)).unwrap();
            ctx.request_repaint();
        });
        let made = Cell::new(None);
        stage.until_outside("the layers are written", || {
            made.set(made.take().or_else(|| told.try_recv().ok()));
            let made_now = made.take();
            let is_made = made_now.is_some();
            made.set(made_now);
            is_made
        });
        write.join().unwrap();
        made.into_inner().unwrap().unwrap()
    };
    assert!(gathered(&mut stage, &InputOverlay::default()).is_none(), "off at first");
    let put = LayerLook::at(Stood { x: 2_500, y: 7_500, height: 2_000 });
    let on = shows(&mut stage, &piece, put);
    let file = gathered(&mut stage, &on).unwrap();
    let mut reader = Reader::new(std::fs::File::open(file.path()).unwrap()).unwrap();
    assert!((reader.reel().size[1] - 1080.0).abs() < f32::EPSILON);
    let last = u64::try_from(entry.sidecar.duration.as_hns() / 10).unwrap() - 1;
    for at in [0, last] {
        let shown = reader.at(at).unwrap();
        let [Some((drawn, stands))] = shown.as_slice() else { panic!("one layer at {at}") };
        assert!(matches!(&drawn.shapes[..], [Shape::Rect { fill: Some(Color::Rgba(..)), .. }]));
        assert!(stands.size.iter().all(|side| (side - 216.0).abs() < 0.01), "{stands:?}");
        assert!((stands.middle[0] - 0.25).abs() < 0.001 && (stands.middle[1] - 0.75).abs() < 0.001);
    }
    drop(reader);
    let path = file.path().to_path_buf();
    drop(file);
    assert!(!path.exists(), "it goes with the export");

    // The same into the file the host names, for a video it has made: a public link's.
    let named = stage.world.scratch.paths().local_dir().join("reel.bin");
    let clip = backspin_contract::clip::ClipId(entry.id.as_u128());
    let yes = || backspin_contract::Blob(backspin_contract::encode(&true));
    let says = |ask| FromHost::Draw { ask, clip, file: named.display().to_string() };
    host.say(says(77));
    let answered = |stage: &mut Stage| {
        let answer = Cell::new(None);
        stage.until_outside("the answer to the host", || {
            answer.set(host.take_told().into_iter().find_map(|told| match told {
                ToHost::Answer { ask, result } => Some((ask, result.is_ok_and(|is| is == yes()))),
                _ => None,
            }));
            answer.get().is_some()
        });
        answer.get()
    };
    assert_eq!(answered(&mut stage), Some((77, true)));
    assert!(Reader::new(std::fs::File::open(&named).unwrap()).is_ok());
    std::fs::remove_file(&named).unwrap();

    let (stop, asked) = layers.ask(of(&on));
    stop.now();
    assert_eq!(asked.write(&folder).err(), Some(NoLayers::Cancelled));

    stage.harness.state().host.places.switch(&id, false);
    stage.settle();
    assert!(gathered(&mut stage, &on).is_none(), "nothing of an add-on that is off");
    host.say(says(78));
    assert_eq!(answered(&mut stage), Some((78, false)));
    assert!(!named.exists());
}

/// Regression: each host numbers its asks from the start, so what was drawn for a host that is gone
/// answered the next one's ask of the same number, and its public link went out without the layers.
#[test]
fn a_drawing_for_a_lost_host_never_answers_the_next_one() {
    let mut addons = fake::addons();
    addons[0].package.setup.contributions.push(a_layer());
    let id = addons[0].package.id.clone();
    let drawing = Drawing::new(216.0, 108.0).rect([0.0; 2], [216.0, 108.0], 4.0, Color::Text);
    let host = FakeHost::new(addons.clone()).with_layer(&format!("{id}/keys"), &drawing, 30);
    let mut stage = start("host-late-layers", &host, &UiState::default());
    shows(
        &mut stage,
        &format!("{id}/keys"),
        LayerLook::at(Stood { x: 5_000, y: 5_000, height: 2_000 }),
    );
    let clip = |stage: &Stage, at: usize| {
        let id = stage.harness.state().library.entries()[at].id;
        backspin_contract::clip::ClipId(id.as_u128())
    };
    let (old, new) = (clip(&stage, 0), clip(&stage, 1));
    let folder = stage.world.scratch.paths().local_dir().to_path_buf();
    let draw = |clip, name: &str| {
        let file = folder.join(name).display().to_string();
        FromHost::Draw { ask: 77, clip, file }
    };
    let welcome =
        || FromHost::Welcome { contract: backspin_contract::CONTRACT, addons: addons.clone() };
    // The next host asks under the same number, and hears one answer: that its own is drawn.
    let next_host_gets_its_own = |stage: &mut Stage, name: &str| {
        host.take_told();
        host.say(welcome());
        host.say(draw(new, name));
        let answers = RefCell::new(Vec::new());
        let take = || {
            answers.borrow_mut().extend(host.take_told().into_iter().filter_map(
                |told| match told {
                    ToHost::Answer { ask, result } => Some((ask, result.map(|is| is.0))),
                    _ => None,
                },
            ));
            !answers.borrow().is_empty()
        };
        stage.until_outside("the answer to the next host", take);
        stage.settle();
        take();
        assert_eq!(answers.take(), [(77, Ok(backspin_contract::encode(&true)))]);
        let mut reader = Reader::new(std::fs::File::open(folder.join(name)).unwrap()).unwrap();
        assert_eq!(reader.at(0).unwrap().iter().flatten().count(), 1, "its own layer");
    };

    // Drawn, but not told yet, when the host goes: nothing, for the add-on is off.
    stage.harness.state().host.places.switch(&id, false);
    stage.settle();
    host.say(draw(old, "none.bin"));
    stage.run_just_until(|stage| stage.harness.state().exports.layers_taken() == 1);
    stage.harness.state_mut().exports.wait_for_drawing();
    next_host_gets_its_own(&mut stage, "first.bin");

    // Under way when the host goes.
    host.say(draw(old, "lost.bin"));
    stage.harness.step();
    next_host_gets_its_own(&mut stage, "second.bin");
}

/// A page with a title, a card and a few lines of matches.
fn history() -> Node {
    let line = |text: &str, style| Node::from(Kind::text(text, style));
    let row = |name: &str, score: &str| {
        let children = vec![
            line(name, TextStyle::Label),
            Node::from(Kind::Spacer),
            line(score, TextStyle::Body),
        ];
        let row = Node { children, ..Node::from(Kind::Row) };
        Node { children: vec![row], ..Node::from(Kind::Card) }
    };
    let mut button = Node::from(Kind::Button {
        label: "Play the best clip".to_owned(),
        icon: None,
        weight: Weight::Primary,
        is_busy: false,
    });
    button.look.width = Some(180.0);
    let children = vec![
        line("Three wins today", TextStyle::Title),
        row("Ahri, victory", "12 / 3 / 9"),
        row("Orianna, victory", "7 / 2 / 14"),
        row("Ahri, defeat", "4 / 6 / 5"),
        button,
    ];
    Node { children, ..Node::from(Kind::Column) }
}

#[test]
fn a_host_that_does_not_start_says_why_and_the_clips_stay_as_they_were() {
    let host = host().down("access denied");
    let mut stage = start("host-down", &host, &UiState::default());
    assert!(stage.harness.query_by_role_and_label(Role::Tab, "Clips").is_none(), "no navigation");
    stage.open(Page::Addons);
    assert!(stage.harness.query_by_label_contains("It stopped: access denied").is_some());
    click(&mut stage, Role::Button, "Start again");
}

/// Writes `board` in both looks.
fn shoot(stage: &mut Stage, board: &str) {
    for (theme, look) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.settle();
        shots::save(&stage.harness, &format!("{board}-{look}")).unwrap();
    }
    ui_theme::theme::activate(&stage.harness.ctx, Theme::Dark);
    stage.settle();
}

#[test]
fn the_add_ons_render() {
    if !shots_on() {
        return;
    }
    let host = host();
    let mut stage = start("host-shots", &host, &UiState::default());
    for (size, name) in [(LARGE, "large"), (SMALL, "small")] {
        stage.harness.set_size(size);
        stage.settle();
        stage.open(Page::Library);
        shoot(&mut stage, &format!("host-library-{name}"));
        stage.open(Page::Addons);
        shoot(&mut stage, &format!("host-addons-{name}"));
    }
    stage.harness.set_size(LARGE);
    stage.settle();
    for addon in ["Highlights", "Discord", "Matches", "Aim trainers"] {
        stage.open(Page::Addons);
        let about = format!("Details of {addon}");
        stage.harness.get_by_role_and_label(Role::Button, &about).scroll_to_me();
        stage.settle();
        click(&mut stage, Role::Button, &about);
        shoot(&mut stage, &format!("host-about-{}", addon.to_lowercase().replace(' ', "-")));
    }
    stage.open(Page::Library);
    host.jobs(vec![
        JobState {
            id: 1,
            addon: "highlights".to_owned(),
            title: "Friday's film".to_owned(),
            part: Some(0.42),
            text: "12 moments".to_owned(),
        },
        JobState {
            id: 2,
            addon: "discord".to_owned(),
            title: "Triple on Nuke".to_owned(),
            part: Some(0.1),
            text: String::new(),
        },
    ]);
    host.say(FromHost::AskToSend {
        ask: 7,
        addon: "discord".to_owned(),
        clips: vec![host::contract_id(ClipId::from_u128(1))],
        bytes: 48 << 20,
        to: "discord.com".to_owned(),
        knows_user: false,
    });
    stage.settle();
    shoot(&mut stage, "host-send");
}
