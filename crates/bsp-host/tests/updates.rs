//! An add-on of ours that updates alone (rule `testing`), from the click to what the windows see: a
//! shipped one, its update signed with the key of the tests, and the way back.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use backspin_contract::link::{About, AddonState, Agreed, Condition, FromHost, ToHost, Who};
use backspin_contract::package::{Opening, Opens, Package, Permission, Wish};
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

fn install(app: &App, from: &Path, agreed: Option<Agreed>) {
    app.send(ToHost::Install { path: from.display().to_string(), agreed });
}

/// Waits for the question whether an update may do more; the yes to it.
fn asked(app: &App, from: &Path) -> Agreed {
    app.until(|notice| match notice {
        FromHost::WantsMore { path, addon, version, sum, wishes, opens, .. } => {
            assert_eq!((path, addon.as_str()), (from.display().to_string(), "own"));
            assert!(wishes.iter().all(|own| own.reason == "to tag clips"));
            let permissions = wishes.into_iter().map(|own| own.permission).collect();
            Some(Agreed { addon, version, sum, permissions, opens })
        }
        _ => None,
    })
}

/// What the user reads when `what` does not work.
fn fails(app: &App, what: &str) -> String {
    app.until(|notice| match notice {
        FromHost::Failed { what: own, text, .. } if own == what => Some(text),
        _ => None,
    })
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

    install(&app, &update, None);
    let yes = asked(&app, &update);
    assert_eq!(
        (yes.version.as_str(), &yes.permissions[..]),
        ("1.1.0", &[Permission::ChangeClips][..])
    );
    assert_eq!(letters(&app, 2), 1, "nothing changed yet");
    // Another one of the same version lies there by now: the yes was not to that.
    version(&update, "1.1.0", 2, &[Permission::ChangeClips, Permission::Sound]);
    sign(&update);
    install(&app, &update, Some(yes));
    let yes = asked(&app, &update);
    assert_eq!(yes.permissions, [Permission::ChangeClips, Permission::Sound]);

    install(&app, &update, Some(yes));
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

/// The new version may do no more than the one before, and Backspin would ask another host for its
/// game.
#[test]
fn an_update_whose_game_reaches_another_host_asks() {
    let place = Place::new("update-host");
    let shipped = place.programs.join(SHIPPED_FOLDER).join("own");
    version(&shipped, "1.0.0", 1, &[]);
    let update = place.paths.local_dir().join("from");
    version(&update, "1.1.0", 2, &[]);
    for (folder, hosts) in
        [(&shipped, r#"["a.example"]"#), (&update, r#"["a.example","b.example"]"#)]
    {
        let file = folder.join(PACKAGE_FILE);
        let mut package: Package = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        package.setup.games = vec![format!(r#"{{"id":"a-game","report":{{"hosts":{hosts}}}}}"#)];
        fs::write(file, serde_json::to_vec(&package).unwrap()).unwrap();
    }
    sign(&update);
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.start("own");

    install(&app, &update, None);
    let yes = asked(&app, &update);
    let what = Opens::Host("b.example".to_owned());
    assert_eq!(yes.opens, [Opening { game: "a-game".to_owned(), what }]);
    assert_eq!(yes.permissions, []);
    assert_eq!(letters(&app, 1), 1, "nothing changed yet");
    install(&app, &update, Some(yes));
    app.state("own", |own| is_version(own, "1.1.0", Some("1.0.0")));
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
    install(&tool, &update, None);
    let text = fails(&tool, "install");
    assert!(text.contains("wants to do more"), "{text}");
}

#[test]
fn an_update_goes_with_the_version_it_came_for() {
    let place = Place::new("update-removed");
    let update = with_update(&place);
    let host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.state("own", |own| !own.is_on);
    install(&app, &update, None);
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

/// The setup took the add-on out while it was on, and the user puts a newer one in by a file: it would
/// start by the switch of before, so it asks for all it wants. So does the same one in the place of
/// itself, once that is damaged and did nothing of it any more.
#[test]
fn an_add_on_that_was_on_before_it_went_asks_when_it_comes_back() {
    let place = Place::new("update-back");
    let update = with_update(&place);
    let host = place.host(Limits::default(), Seams::default());
    place.app(Who::App).start("own");
    drop(host);
    fs::remove_dir_all(place.programs.join(SHIPPED_FOLDER).join("own")).unwrap();
    let host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    install(&app, &update, None);
    let yes = asked(&app, &update);
    install(&app, &update, Some(yes.clone()));
    let now = app.state("own", |own| is_version(own, "1.1.0", None));
    assert!(now.is_on, "the user's switch stays");
    drop((app, host));

    fs::write(place.paths.user_packages_dir().join("own").join(CODE_FILE), "damaged").unwrap();
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.state("own", |own| matches!(own.condition, Condition::Cannot(_)));
    install(&app, &update, None);
    assert_eq!(asked(&app, &update), yes);
}

/// Windows holds a file of the update, or the version it came for is damaged: what works goes on.
#[test]
fn an_update_that_cannot_go_leaves_the_version_it_came_for() {
    let place = Place::new("update-held");
    let update = with_update(&place);
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    install(&app, &update, None);
    app.state("own", |own| is_version(own, "1.1.0", Some("1.0.0")));
    let shipped = place.programs.join(SHIPPED_FOLDER).join("own").join(PACKAGE_FILE);
    let installed = place.paths.user_packages_dir().join("own").join(PACKAGE_FILE);
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(&installed).unwrap();
    app.send(ToHost::Remove { addon: "own".to_owned() });
    let text = fails(&app, "uninstall");
    assert!(text.contains("restart Backspin") && !text.contains("os error"), "{text}");
    assert!(shipped.exists(), "it is there to go back to");
    app.send(ToHost::GoBack { addon: "own".to_owned() });
    assert!(fails(&app, "back").contains("restart Backspin"));
    drop(held);

    let whole = fs::read(&shipped).unwrap();
    fs::write(&shipped, "{").unwrap();
    app.send(ToHost::GoBack { addon: "own".to_owned() });
    assert!(fails(&app, "back").contains("is damaged"));
    assert!(installed.exists());
    fs::write(&shipped, whole).unwrap();
    app.send(ToHost::GoBack { addon: "own".to_owned() });
    app.state("own", |own| is_version(own, "1.0.0", None));
}
