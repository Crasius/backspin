//! An add-on of ours that updates alone (rule `testing`), from the click to what the windows see: a
//! shipped one, its update signed with the key of the tests, and the way back.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use backspin_contract::link::{About, AddonState, FromHost, ToHost, Who};
use backspin_contract::package::{Package, Permission, Wish};
use backspin_contract::place::Content;
use backspin_contract::view::Kind;
use backspin_contract::{Blob, encode};
use bsp_host::Seams;
use bsp_store::packages::proof::testing::sign;
use bsp_store::packages::{CODE_FILE, COMPILED_FILE, PACKAGE_FILE, SHIPPED_FOLDER};
use bsp_wasm::{Engine, Limits};
use support::module::{page, showing};
use support::{App, Place};

/// Writes a version of the add-on `own` that shows `size` letters and may do `wishes`.
fn version(folder: &Path, version: &str, size: usize, wishes: &[Permission]) {
    let mut setup = page();
    let reason = || "to tag clips".to_owned();
    setup.permissions =
        wishes.iter().map(|own| Wish { permission: own.clone(), reason: reason() }).collect();
    support::write_package(folder, "own", &showing(size, ""), setup);
    let file = folder.join(PACKAGE_FILE);
    let package: Package = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let package = Package { version: version.to_owned(), ..package };
    fs::write(file, serde_json::to_vec(&package).unwrap()).unwrap();
}

/// The shipped version 1.0.0 and, in a folder of the user, the signed update 1.1.0, which may change
/// clips.
fn with_update(place: &Place) -> PathBuf {
    version(&place.programs.join(SHIPPED_FOLDER).join("own"), "1.0.0", 1, &[]);
    let update = place.paths.local_dir().join("from");
    version(&update, "1.1.0", 2, &[Permission::ChangeClips]);
    // Whoever has our signature has the rights of an add-on, and this would be the host's own code.
    let machine_code = Engine::new().unwrap().compile(&showing(3, "")).unwrap();
    fs::write(update.join(COMPILED_FILE), machine_code).unwrap();
    sign(&update);
    update
}

fn install(app: &App, from: &Path, agreed: Vec<Permission>) {
    app.send(ToHost::Install { path: from.display().to_string(), agreed });
}

/// How many letters the add-on shows in a new view.
fn letters(app: &App, view: u64) -> usize {
    app.show(view, "own", "page", About::None);
    let Content::View(node) = app.shown(view).1 else { panic!("it shows a view") };
    let Kind::Text { text, .. } = node.kind else { panic!("it shows a text") };
    text.len()
}

fn is_version(own: &AddonState, version: &str, came_with: Option<&str>) -> bool {
    own.package.version == version && own.came_with.as_deref() == came_with
}

#[test]
fn an_update_takes_over_after_a_yes_and_the_version_that_came_with_backspin_comes_back() {
    let place = Place::new("update");
    let update = with_update(&place);
    let host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.start("own");
    let none = app.stands("own", |_| true).settings;
    let values = Blob(encode(&BTreeMap::from([("speed", 3)])));
    app.send(ToHost::SaveSettings { addon: "own".to_owned(), game: None, values });
    let kept = app.state("own", |own| own.settings != none).settings;
    assert_eq!(letters(&app, 1), 1);

    install(&app, &update, Vec::new());
    let (path, wishes) = app.until(|notice| match notice {
        FromHost::WantsMore { path, version, wishes, .. } if version == "1.1.0" => {
            Some((path, wishes))
        }
        _ => None,
    });
    assert_eq!(path, update.display().to_string());
    assert_eq!(wishes[0].reason, "to tag clips");
    assert_eq!(letters(&app, 2), 1, "nothing changed yet");

    install(&app, &update, wishes.into_iter().map(|own| own.permission).collect());
    let now = app.state("own", |own| is_version(own, "1.1.0", Some("1.0.0")));
    assert!(now.is_ours && now.is_on);
    assert_eq!(now.settings, kept);
    assert_eq!(letters(&app, 3), 2, "its own code, made on this PC");

    app.send(ToHost::GoBack { addon: "own".to_owned() });
    let now = app.state("own", |own| is_version(own, "1.0.0", None));
    assert!(now.is_ours && now.is_on);
    assert_eq!(now.settings, kept);
    assert_eq!(letters(&app, 4), 1);
    drop((app, host));

    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.state("own", |own| is_version(own, "1.0.0", None));
    assert!(!place.paths.user_packages_dir().join("own").exists());
}

/// A tool of before the pipe learned to ask hears why nothing happened.
#[test]
fn an_older_tool_hears_that_an_update_wants_more() {
    let place = Place::new("update-older-tool");
    let update = with_update(&place);
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.start("own");
    let tool = place.older_tool();
    install(&tool, &update, Vec::new());
    let text = tool.until(|notice| match notice {
        FromHost::Failed { text, .. } => Some(text),
        _ => None,
    });
    assert!(text.contains("wants to do more"), "{text}");
}

#[test]
fn an_update_goes_with_the_version_it_came_for() {
    let place = Place::new("update-removed");
    let update = with_update(&place);
    let host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.state("own", |own| !own.is_on);
    install(&app, &update, Vec::new());
    app.state("own", |own| is_version(own, "1.1.0", Some("1.0.0")));
    app.send(ToHost::Remove { addon: "own".to_owned() });
    app.until(|notice| match notice {
        FromHost::Addons(all) => all.is_empty().then_some(()),
        _ => None,
    });
    drop((app, host));
    let folders = [place.paths.user_packages_dir(), place.programs.join(SHIPPED_FOLDER)];
    let _host = place.host(Limits::default(), Seams::default());
    // It swept before it says a word.
    let app = place.app(Who::App);
    app.until(|notice| matches!(notice, FromHost::Welcome { .. }).then_some(()));
    for folder in folders {
        assert!(!folder.join("own").join(CODE_FILE).exists());
    }
}
