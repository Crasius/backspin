//! The language switched while the app runs: the settings' choice turns the library's head, the
//! settings, an add-on's page in the sidebar and the clip open in the Viewer and in Trim German at
//! once, tells the running add-on, and English comes back as it was. A start in German says the
//! first word in German.

use std::path::PathBuf;
use std::sync::Arc;

use bsp_addon::manifest::{Manifest, ManifestWords};
use bsp_addon::message::{FromAddon, ToAddon};
use bsp_i18n::Language;
use bsp_model::addon::AddonId;
use bsp_model::settings::{LanguageChoice, Settings};
use bsp_model::stats::RecorderState;
use bsp_store::addons::Discovered;
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::viewer_walkthrough::open_viewer;
use super::{Clip, Stage, World, editor_walkthrough};
use crate::app::addons::fake::FakeDial;
use crate::app::addons::link::LinkState;
use crate::app::nav::{Page, Section};
use crate::app::parts::AddonParts;

const ID: &str = "cloud-s3";

/// The shipped manifest with a German name and page title.
fn manifest() -> Manifest {
    let mut manifest: Manifest =
        serde_json::from_str(include_str!("../../../../addon-cloud-s3/addon.json")).unwrap();
    let words = ManifestWords {
        name: Some("Dein Speicher".to_owned()),
        titles: [("settings".to_owned(), "Dein Bucket".to_owned())].into(),
        ..ManifestWords::default()
    };
    manifest.translations.insert("de".to_owned(), words);
    manifest
}

/// The app on `world` with `settings`, two clips and the add-on in memory, once it is ready.
fn start(world: World, mut settings: Settings) -> (Stage, Arc<FakeDial>) {
    settings.addons.set_enabled(AddonId::new(ID).unwrap(), true);
    world.write_settings(&settings);
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real()]);
    world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    world.recorder.serve();
    let dial = FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(manifest()),
        }],
        _ => Vec::new(),
    }));
    let folder = PathBuf::from(format!(r"C:\nowhere\addons\{ID}"));
    let found = vec![Discovered { folder, manifest: Ok(manifest()) }];
    let mut parts = world.parts();
    parts.addons = AddonParts { found, dial: Arc::clone(&dial) as _ };
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.settle();
    (stage, dial)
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

/// The languages the add-on was told, the one of its greeting first.
fn told(dial: &FakeDial) -> Vec<String> {
    let tag = |message: ToAddon| match message {
        ToAddon::Hello { language, .. } => language,
        ToAddon::SetLanguage { tag } => Some(tag),
        _ => None,
    };
    dial.sent().into_iter().filter_map(tag).collect()
}

#[test]
fn the_app_and_its_add_on_follow_the_language_without_a_restart() {
    let (mut stage, dial) = start(World::new("language"), Settings::default());
    let library = names(&stage);
    assert_eq!(stage.state_line(), "Waiting for a game");

    choose(&mut stage, "de");
    assert_eq!(stage.state_line(), "Wartet auf ein Spiel");
    has(&stage, &["Einstellungen", "Schnelleinstellungen"]);
    stage.until_outside("the add-on to be told", || told(&dial) == ["en", "de"]);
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
    stage.until_outside("the add-on to be told", || told(&dial) == switches);
}

#[test]
fn a_start_in_german_greets_the_add_on_in_german() {
    let mut settings = Settings::default();
    settings.general.language = LanguageChoice::Of(Language::of_tag("de").unwrap());
    let (stage, dial) = start(World::new("language-start"), settings);
    has(&stage, &["Einstellungen", "Schnelleinstellungen"]);
    assert_eq!(told(&dial), ["de"]);
}
