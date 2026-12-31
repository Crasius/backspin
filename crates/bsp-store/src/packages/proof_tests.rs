//! Whose a package is, on packages in a temp folder (`super`, rule `testing`): signed by the key of
//! the tests, changed in every way the module doc names, and beside a shipped one of its id.

use std::fs;

use backspin_contract::CONTRACT;
use bsp_signed::testing::{FOREIGN, PUBLISHED, by, put, sign, sign_for, signature};
use bsp_signed::{MOST_FILES, hex, listed};
use semver::Version;

use super::super::{Found, Lies, PACKAGE_FILE, SHIPPED_FOLDER, find, read, sweep};
use super::*;
use crate::scratch::Scratch;

/// A package `id` of `version` in `root`, with a picture; its folder.
fn package(root: &Path, id: &str, version: &str) -> PathBuf {
    let folder = root.join(id);
    fs::create_dir_all(folder.join("pictures")).unwrap();
    let json = format!(
        r#"{{"id":"{id}","name":"{id}","version":"{version}","contract":{CONTRACT},"contributions":[]}}"#
    );
    fs::write(folder.join(PACKAGE_FILE), json).unwrap();
    fs::write(folder.join("addon.wasm"), "code").unwrap();
    fs::write(folder.join("pictures").join("a.png"), "picture").unwrap();
    folder
}

fn stand(found: &Found) -> (bool, Option<&str>) {
    (found.is_ours, found.problem.as_deref())
}

#[test]
fn a_signed_package_is_ours_and_nobodys_once_anything_in_it_is_another() {
    let scratch = Scratch::new("proof-changed");
    let paths = scratch.paths();
    let keys = keys(&paths);
    let root = paths.user_packages_dir();
    let folder = package(&root, "tags", "1.0.0");
    let now = || read(&folder, Lies::WithUser(&keys)).unwrap();
    assert_eq!(stand(&now()), (false, None), "a stranger's");
    let (code, picture) = (folder.join("addon.wasm"), folder.join("pictures").join("a.png"));
    let list = |signs: &str| {
        let proof =
            fs::read_to_string(folder.join(PROOF_FILE)).unwrap().replace("backspin add-on", signs);
        put(&folder, proof.as_bytes(), &signature(proof.as_bytes()));
    };
    let (damaged, unknown) = (t!("package.changed"), t!("package.unknown"));
    let changes: [(&str, &str, &dyn Fn()); 9] = [
        ("one byte of a file", damaged, &|| fs::write(&code, "cade").unwrap()),
        ("a file is missing", damaged, &|| fs::remove_file(&picture).unwrap()),
        ("a file came to it", damaged, &|| fs::write(folder.join("addon.cwasm"), "").unwrap()),
        ("a file in a folder came to it", damaged, &|| {
            fs::write(folder.join("pictures").join("b.png"), "").unwrap();
        }),
        ("another version", damaged, &|| drop(package(&root, "tags", "9.0.0"))),
        ("a proof that says something else", unknown, &|| {
            let proof = fs::read(folder.join(PROOF_FILE)).unwrap();
            fs::write(folder.join(PROOF_FILE), [&proof[..], b" "].concat()).unwrap();
        }),
        ("no signature", damaged, &|| fs::remove_file(folder.join(SIGNATURE_FILE)).unwrap()),
        ("a key that is not ours", unknown, &|| {
            let proof = fs::read(folder.join(PROOF_FILE)).unwrap();
            put(&folder, &proof, &by(&FOREIGN, &proof));
        }),
        ("our signature on something else", t!("package.newer"), &|| list("backspin add-ons")),
    ];
    for (what, why, change) in changes {
        fs::remove_dir_all(&folder).unwrap();
        package(&root, "tags", "1.0.0");
        sign(&folder);
        assert_eq!(stand(&now()), (true, None), "before: {what}");
        change();
        assert_eq!(stand(&now()), (false, Some(why)), "{what}");
    }
}

/// The description is read once: what is understood is what was checked.
#[test]
fn a_proof_holds_for_the_description_that_was_read_and_for_no_other() {
    let scratch = Scratch::new("proof-read-once");
    let paths = scratch.paths();
    let folder = package(&paths.user_packages_dir(), "tags", "1.0.0");
    sign(&folder);
    let read = fs::read(folder.join(PACKAGE_FILE)).unwrap();
    let holds = |description: Option<&[u8]>| {
        super::of(&folder, &keys(&paths), description).unwrap().map(|_| ())
    };
    assert_eq!(holds(Some(&read)), Ok(()));
    let other = String::from_utf8(read).unwrap().replace("1.0.0", "9.0.0");
    assert_eq!(holds(Some(other.as_bytes())), Err(Refusal::Damaged));
    assert_eq!(holds(None), Err(Refusal::Damaged));
}

/// Signing, checking and copying count the same way: what can be signed can be installed.
#[test]
fn as_many_files_as_can_be_signed_can_be_checked() {
    let scratch = Scratch::new("proof-many");
    let paths = scratch.paths();
    let folder = package(&paths.user_packages_dir(), "tags", "1.0.0");
    let there = listed(&folder).unwrap().len();
    for own in there..MOST_FILES {
        fs::write(folder.join("pictures").join(own.to_string()), "").unwrap();
    }
    sign(&folder);
    let now = || read(&folder, Lies::WithUser(&keys(&paths))).unwrap();
    assert_eq!(stand(&now()), (true, None));
    fs::write(folder.join("one more"), "").unwrap();
    assert!(Proof::of(&folder, Version::new(0, 0, 0)).is_err());
    assert_eq!(stand(&now()), (false, Some(t!("package.changed"))));
}

#[test]
fn a_signed_package_is_refused_under_another_name_and_by_a_backspin_that_is_too_old() {
    let scratch = Scratch::new("proof-refused");
    let paths = scratch.paths();
    let root = paths.user_packages_dir();
    let folder = package(&root, "tags", "1.0.0");
    sign(&folder);
    let renamed = root.join("cs2");
    fs::rename(&folder, &renamed).unwrap();
    let found = read(&renamed, Lies::WithUser(&keys(&paths))).unwrap();
    assert_eq!(found.problem.as_deref(), Some(&*t!("package.folder", name = "tags")));

    let folder = package(&root, "tags", "1.0.0");
    sign_for(&folder, "99.1.0");
    let needs = t!("package.needs", version = "99.1.0");
    let now = || read(&folder, Lies::WithUser(&keys(&paths))).unwrap();
    assert_eq!(stand(&now()), (true, Some(&*needs)));
    // It says things nobody knows here, which is no damage.
    fs::write(folder.join(PACKAGE_FILE), r#"{"id":["tags"]}"#).unwrap();
    sign_for(&folder, "99.1.0");
    assert_eq!(stand(&now()), (true, Some(&*needs)));
}

/// The other key said on this PC that the daily one counts no more.
#[test]
fn a_key_that_was_called_back_makes_nothing_ours() {
    let scratch = Scratch::new("proof-called-back");
    let paths = scratch.paths();
    let folder = package(&paths.user_packages_dir(), "tags", "1.0.0");
    sign(&folder);
    let now = || read(&folder, Lies::WithUser(&keys(&paths))).unwrap();
    assert!(now().is_ours);
    let gone = CalledBack { keys: vec![hex(&PUBLISHED.1).to_uppercase()] };
    json_file::save_json(&paths.called_back_file(), &gone).unwrap();
    assert_eq!(stand(&now()), (false, Some(t!("package.called_back"))));
    // Nobody can read what was called back: it may be this one.
    fs::write(paths.called_back_file(), "{").unwrap();
    assert_eq!(stand(&now()), (false, Some(t!("package.called_back"))));
    fs::remove_file(paths.called_back_file()).unwrap();
    assert_eq!(stand(&now()), (true, None));
}

/// Regression: an update that says it is on by default switched itself on.
#[test]
fn an_update_is_on_until_the_user_says_so_as_the_version_it_came_for() {
    let scratch = Scratch::new("proof-starts-on");
    let paths = scratch.paths();
    let (programs, user) = (paths.local_dir().join("programs"), paths.user_packages_dir());
    let says = |folder: &Path, is_on: bool| {
        let file = folder.join(PACKAGE_FILE);
        let own = fs::read_to_string(&file).unwrap();
        let on = format!(r#","enabled_by_default":{is_on}}}"#);
        fs::write(file, own.replace('}', &on)).unwrap();
    };
    for id in ["game", "tags"] {
        says(&package(&programs.join(SHIPPED_FOLDER), id, "1.0.0"), id == "game");
    }
    for id in ["game", "tags", "alone"] {
        let folder = package(&user, id, "2.0.0");
        says(&folder, id != "game");
        sign(&folder);
    }
    let found = find(&paths, &programs);
    let on = |id: &str| {
        let own = found.iter().find(|own| own.package.id == id).unwrap();
        assert_eq!((own.is_ours, own.package.version.as_str()), (true, "2.0.0"));
        super::super::Choices::default().is_on(own)
    };
    assert_eq!((on("game"), on("tags"), on("alone")), (true, false, false));
}

#[test]
fn an_update_counts_while_it_is_newer_and_goes_when_backspin_caught_up() {
    let scratch = Scratch::new("proof-updates");
    let paths = scratch.paths();
    let (programs, user) = (paths.local_dir().join("programs"), paths.user_packages_dir());
    let shipped = programs.join(SHIPPED_FOLDER);
    let now = || -> Vec<(String, String, Option<String>)> {
        let found = find(&paths, &programs).into_iter();
        found.map(|own| (own.package.id, own.package.version, own.came_with)).collect()
    };
    let one = |version: &str, came_with: Option<&str>| {
        vec![("cs2".to_owned(), version.to_owned(), came_with.map(str::to_owned))]
    };
    package(&shipped, "cs2", "1.2.0");
    let update = package(&user, "cs2", "1.10.0");
    assert_eq!(now(), one("1.2.0", None), "a stranger's never does");
    sign(&update);
    assert_eq!(now(), one("1.10.0", Some("1.2.0")));
    assert!(!find(&paths, &programs)[0].is_shipped);
    sign_for(&update, "99.0.0");
    assert_eq!(now(), one("1.2.0", None), "this Backspin cannot use it");
    sweep(&paths, &programs);
    assert!(update.exists(), "the next one may");

    sign(&update);
    fs::write(shipped.join("cs2").join(PACKAGE_FILE), "{").unwrap();
    assert_eq!(now(), one("1.10.0", None), "there is nothing to go back to");
    sweep(&paths, &programs);
    package(&shipped, "cs2", "1.10.0");
    assert_eq!(now(), one("1.10.0", None));
    assert!(find(&paths, &programs)[0].is_shipped);
    assert!(update.exists());
    sweep(&paths, &programs);
    assert!(!update.exists());

    // The setup did not install it: it stands alone, and is ours all the same.
    fs::remove_dir_all(shipped.join("cs2")).unwrap();
    sign(&package(&user, "cs2", "1.3.0"));
    sweep(&paths, &programs);
    assert_eq!(now(), one("1.3.0", None));
    assert!(find(&paths, &programs)[0].is_ours);
}
