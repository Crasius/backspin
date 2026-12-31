//! The language switched while the app runs: the settings' choice turns the library's head, the
//! settings, an add-on's page in the sidebar and the clip open in the Viewer and in Trim German at
//! once, tells the running storage and the add-ons' host, and English comes back as it was. A start
//! in German says the first word in German.

use std::sync::Arc;

use backspin_contract::link::{AddonState, ToHost};
use bsp_i18n::Language;
use bsp_ipc::storage::message::ToStorage;
use bsp_model::settings::{LanguageChoice, Settings};
use bsp_model::stats::RecorderState;
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::copies_walkthrough::cloud;
use super::viewer_walkthrough::open_viewer;
use super::{Clip, Stage, World, editor_walkthrough};
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::LinkState;
use crate::app::host::fake::{FakeHost, private_cloud};
use crate::app::nav::{Page, Section};

const ID: &str = "cloud-s3";

/// The app on `world` with `settings`, two clips and the storage in memory, once it is ready.
fn start(world: World, settings: &Settings) -> (Stage, Arc<FakeDial>, FakeHost) {
    world.write_settings(settings);
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real()]);
    world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    world.recorder.serve();
    let dial = FakeDial::new(Arc::new(|message: &ToStorage| match message {
        ToStorage::Hello { .. } => fake::hello(ID),
        _ => Vec::new(),
    }));
    let mut parts = world.parts();
    parts.addons = cloud(&dial);
    let host = FakeHost::new(vec![in_german()]);
    parts.host = host.parts();
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.until("the storage to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.settle();
    (stage, dial, host)
}

/// The shipped add-on with a German name and page title.
fn in_german() -> AddonState {
    let mut own = private_cloud(true);
    let words = [("name", "Dein Speicher"), ("contributions.settings.title", "Dein Bucket")];
    let words = words.map(|(place, word)| (place.to_owned(), word.to_owned()));
    own.package.translations.insert("de".to_owned(), words.into());
    own
}

/// The languages the add-ons' host was told since the last look.
fn host_told(host: &FakeHost) -> Vec<String> {
    let tag = |message| match message {
        ToHost::Language(tag) => Some(tag),
        _ => None,
    };
    host.take_told().into_iter().filter_map(tag).collect()
}

/// Chooses the language `tag` as the settings page does.
pub(super) fn choose(stage: &mut Stage, tag: &str) {
    let choice = LanguageChoice::Of(Language::of_tag(tag).unwrap());
    let now = stage.harness.ctx.input(|input| input.time);
    ui_settings::quick::set_language(&mut stage.harness.state_mut().settings, choice, now);
    stage.settle();
}

/// Every name the frame tells a screen reader.
fn names(stage: &Stage) -> Vec<String> {
    let nodes = stage.harness.root().children_recursive();
    nodes.filter_map(|node| node.accesskit_node().label()).collect()
}

#[track_caller]
fn has(stage: &Stage, wanted: &[&str]) {
    let names = names(stage);
    for words in wanted {
        assert!(names.iter().any(|name| name == words), "{words:?} is not in {names:#?}");
    }
}

/// The languages the storage was told, the one of its greeting first.
fn told(dial: &FakeDial) -> Vec<String> {
    let tag = |message: ToStorage| match message {
        ToStorage::Hello { language, .. } => language,
        ToStorage::SetLanguage { tag } => Some(tag),
        _ => None,
    };
    dial.sent().into_iter().filter_map(tag).collect()
}

#[test]
fn the_app_and_its_add_on_follow_the_language_without_a_restart() {
    let (mut stage, dial, host) = start(World::new("language"), &Settings::default());
    let library = names(&stage);
    assert_eq!(stage.state_line(), "Waiting for a game");

    choose(&mut stage, "de");
    assert_eq!(stage.state_line(), "Wartet auf ein Spiel");
    has(&stage, &["Einstellungen", "Schnelleinstellungen"]);
    stage.until_outside("the storage to be told", || told(&dial) == ["en", "de"]);
    stage.check_frame();

    stage.harness.get_by_role_and_label(Role::Button, "Einstellungen").click();
    stage.settle();
    assert_eq!(stage.page(), Page::Settings(Section::Recording));
    has(&stage, &["Zurück zu den Clips", "Dein Bucket"]);
    stage.check_frame();
    stage.harness.get_by_role_and_label(Role::Button, "Zurück zu den Clips").click();
    stage.settle();

    // The clip open in the Viewer, then in Trim, follows where it stands.
    open_viewer(&mut stage, 1);
    has(&stage, &["Vollbild", "Im Ordner anzeigen"]);
    choose(&mut stage, "en");
    has(&stage, &["Full screen", "Show in folder"]);
    choose(&mut stage, "de");
    stage.harness.key_press(Key::Escape);
    stage.settle();
    editor_walkthrough::open(&mut stage, 1);
    has(&stage, &["Als neuen Clip speichern"]);
    choose(&mut stage, "en");
    has(&stage, &["Save as new clip"]);
    stage.harness.get_by_role_and_label(Role::Button, "Back to the clip (Esc)").click();
    stage.settle();
    stage.harness.key_press(Key::Escape);
    stage.settle();

    assert_eq!(names(&stage), library, "English as it was");
    let switches = ["en", "de", "en", "de", "en"];
    stage.until_outside("the storage to be told", || told(&dial) == switches);
    assert_eq!(host_told(&host), switches);
}

#[test]
fn a_start_in_german_greets_the_add_on_in_german() {
    let mut settings = Settings::default();
    settings.general.language = LanguageChoice::Of(Language::of_tag("de").unwrap());
    let (stage, dial, host) = start(World::new("language-start"), &settings);
    has(&stage, &["Einstellungen", "Schnelleinstellungen"]);
    assert_eq!(told(&dial), ["de"]);
    assert_eq!(host_told(&host), ["de"]);
}
