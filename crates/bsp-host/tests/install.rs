//! Add-ons from elsewhere that come in a new version (rule `testing`), from the click to what the
//! windows see: the one before works on until the yes, and what the user had stays.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use backspin_contract::link::{About, AddonState, Agreed, Condition, FromHost, ToHost, Who};
use backspin_contract::package::{Permission, Wish};
use backspin_contract::place::Content;
use backspin_contract::view::Kind;
use backspin_contract::{Blob, encode};
use bsp_host::Seams;
use bsp_store::packages::{CODE_FILE, COMPILED_FILE, PACKAGE_FILE};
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
    support::set_version(folder, version);
}

/// The installed version 1.0.0 and, in a folder of the user, version 1.1.0, which may change clips.
fn with_newer(place: &Place) -> PathBuf {
    version(&place.paths.user_packages_dir().join("own"), "1.0.0", 1, &[]);
    let newer = place.paths.local_dir().join("from");
    version(&newer, "1.1.0", 2, &[Permission::ChangeClips]);
    // Machine code has every right of the host: nobody's but our own compiler's is ever loaded.
    let machine_code = Engine::new().unwrap().compile(&showing(3, "")).unwrap();
    fs::write(newer.join(COMPILED_FILE), machine_code).unwrap();
    newer
}

fn install(app: &App, from: &Path, agreed: Option<Agreed>) {
    app.send(ToHost::Install { path: from.display().to_string(), agreed });
}

/// Waits for the question whether a new version may do more; the yes to it.
fn asked(app: &App, from: &Path) -> Agreed {
    app.until(|notice| match notice {
        FromHost::WantsMore { path, addon, version, sum, wishes, .. } => {
            assert_eq!((path, addon.as_str()), (from.display().to_string(), "own"));
            assert!(wishes.iter().all(|own| own.reason == "to tag clips"));
            let permissions = wishes.into_iter().map(|own| own.permission).collect();
            Some(Agreed { addon, version, sum, permissions })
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

fn is_version(own: &AddonState, version: &str) -> bool {
    own.package.version == version
}

#[test]
fn a_new_version_takes_over_after_a_yes_and_keeps_what_the_user_had() {
    let place = Place::new("install");
    let newer = with_newer(&place);
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.start("own");
    let none = app.stands("own", |_| true).settings;
    let values = Blob(encode(&BTreeMap::from([("speed", 3)])));
    app.send(ToHost::SaveSettings { addon: "own".to_owned(), game: None, values });
    let kept = app.state("own", |own| own.settings != none).settings;
    assert_eq!(letters(&app, 1), 1);

    install(&app, &newer, None);
    let yes = asked(&app, &newer);
    assert_eq!(
        (yes.version.as_str(), &yes.permissions[..]),
        ("1.1.0", &[Permission::ChangeClips][..])
    );
    assert_eq!(letters(&app, 2), 1, "nothing changed yet");
    // Another one of the same version lies there by now: the yes was not to that.
    version(&newer, "1.1.0", 2, &[Permission::ChangeClips, Permission::Sound]);
    install(&app, &newer, Some(yes));
    let yes = asked(&app, &newer);
    assert_eq!(yes.permissions, [Permission::ChangeClips, Permission::Sound]);

    install(&app, &newer, Some(yes));
    let now = app.state("own", |own| is_version(own, "1.1.0"));
    assert!(!now.is_ours && now.is_on);
    assert_eq!(now.settings, kept);
    assert_eq!(letters(&app, 3), 2, "its own code, made on this PC");
}

/// A tool of before the pipe learned to ask hears why nothing happened.
#[test]
fn an_older_tool_hears_that_a_new_version_wants_more() {
    let place = Place::new("install-older-tool");
    let newer = with_newer(&place);
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.start("own");
    let tool = place.older_tool();
    install(&tool, &newer, None);
    let text = fails(&tool, "install");
    assert!(text.contains("wants to do more"), "{text}");
}

/// It went while it was on, and comes back in a newer version: it would start by the switch of before,
/// so it asks for all it wants. So does the same one in the place of itself, once that is damaged and
/// did nothing of it any more.
#[test]
fn an_add_on_that_was_on_before_it_went_asks_when_it_comes_back() {
    let place = Place::new("install-back");
    let newer = with_newer(&place);
    let host = place.host(Limits::default(), Seams::default());
    place.app(Who::App).start("own");
    drop(host);
    let installed = place.paths.user_packages_dir().join("own");
    fs::remove_dir_all(&installed).unwrap();
    let host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    install(&app, &newer, None);
    let yes = asked(&app, &newer);
    install(&app, &newer, Some(yes.clone()));
    let now = app.state("own", |own| is_version(own, "1.1.0"));
    assert!(now.is_on, "the user's switch stays");
    drop((app, host));

    fs::write(installed.join(PACKAGE_FILE), "damaged").unwrap();
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.state("own", |own| matches!(own.condition, Condition::Cannot(_)));
    install(&app, &newer, None);
    assert_eq!(asked(&app, &newer), yes);
}

/// Windows holds a file of it: it works on, and goes once nothing holds it.
#[test]
fn an_add_on_that_cannot_go_stays_as_it_is() {
    let place = Place::new("install-held");
    let _newer = with_newer(&place);
    let host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.start("own");
    let installed = place.paths.user_packages_dir().join("own");
    let held = installed.join(PACKAGE_FILE);
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(held).unwrap();
    app.send(ToHost::Remove { addon: "own".to_owned() });
    let text = fails(&app, "uninstall");
    assert!(text.contains("restart Backspin") && !text.contains("os error"), "{text}");
    assert_eq!(letters(&app, 1), 1);
    drop(held);
    app.send(ToHost::Remove { addon: "own".to_owned() });
    app.until(|notice| match notice {
        FromHost::Addons(all) => all.is_empty().then_some(()),
        _ => None,
    });
    drop((app, host));
    let _host = place.host(Limits::default(), Seams::default());
    // It swept before it says a word.
    let app = place.app(Who::App);
    app.until(|notice| matches!(notice, FromHost::Welcome { .. }).then_some(()));
    assert!(!installed.join(CODE_FILE).exists());
}
