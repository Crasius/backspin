//! Packages put into a temp folder (`super`, rule `testing`): a stranger's, and one that says it is
//! ours.

use std::path::PathBuf;

use backspin_contract::CONTRACT;
use backspin_contract::package::{Setup, Wish};
use bsp_store::packages::arriving::is_unfinished;
use bsp_store::packages::files::{MOST_FILES, MOST_IN_ALL};

use super::*;
use crate::scratch::Scratch;

fn package(folder: &Path, id: &str, version: &str) {
    may(folder, (id, version), "");
}

/// A package that may do what is in `permissions`.
fn may(folder: &Path, (id, version): (&str, &str), permissions: &str) {
    fs::create_dir_all(folder.join("pictures")).unwrap();
    let json = format!(
        r#"{{"id":"{id}","name":"Tags","version":"{version}","contract":{CONTRACT},"contributions":[],"permissions":[{permissions}]}}"#,
    );
    fs::write(folder.join(PACKAGE_FILE), json).unwrap();
    fs::write(folder.join("pictures").join(format!("{version}.png")), "x").unwrap();
}

/// Backspin's own programs, which `discord` came with.
fn programs(paths: &AppPaths) -> PathBuf {
    let programs = paths.local_dir().join("programs");
    let shipped = programs.join(SHIPPED_FOLDER).join("discord");
    if !shipped.exists() {
        package(&shipped, "discord", "1.2.0");
    }
    programs
}

/// One nobody switched, and that asks for nothing.
fn put_in(from: &Path, paths: &AppPaths) -> Result<Found, String> {
    let before = Before { choice: &Choice::default(), package: None };
    let arrived = bring(from, paths)?;
    place(&arrived, before, None, (paths, &programs(paths))).map_err(|refused| match refused {
        Refused::Because(why) => why,
        Refused::WantsMore { package, more, .. } => format!("{} wants {more:?}", package.version),
    })
}

#[test]
fn a_new_version_takes_the_place_of_the_old_one() {
    let scratch = Scratch::new("install");
    let from = scratch.paths.local_dir().join("from");
    package(&from, "tags", "1");
    put_in(&from, &scratch.paths).unwrap();
    fs::remove_dir_all(&from).unwrap();
    package(&from, "tags", "2");

    let found = put_in(&from.join(PACKAGE_FILE), &scratch.paths).unwrap();

    assert_eq!((found.package.version.as_str(), found.is_ours), ("2", false));
    assert_eq!(fs::read_dir(found.folder.join("pictures")).unwrap().count(), 1);
    // Its own folder is a place to install from: a developer builds right into it.
    assert!(put_in(&found.folder, &scratch.paths).is_ok());

    package(&from, "../tags", "1");
    assert!(put_in(&from, &scratch.paths).is_err());
}

/// Regression: once `s3-storage` was uninstalled, or left out of the setup, a stranger's package with
/// its id was taken and got the credentials that lie under it. `discord` is installed here, the others
/// are not, and the last two are what the programs before Backspin 2 called themselves.
#[test]
fn a_strangers_package_is_refused_under_an_id_of_ours_also_when_ours_is_not_installed() {
    let scratch = Scratch::new("install-ours");
    let (from, user) = (scratch.paths.local_dir().join("from"), scratch.paths.user_packages_dir());
    for ours in ["discord", "s3-storage", "backspin-cloud", "cs2", "cloud-s3", "share"] {
        package(&from, ours, "9.0.0");
        // The same where a developer builds: right in its place.
        package(&user.join(ours), ours, "9.0.0");
        for at in [&from, &user.join(ours)] {
            let said = put_in(at, &scratch.paths).unwrap_err();
            assert!(said.starts_with("Tags comes with Backspin"), "{ours}: {said}");
        }
        let there = packages::one(&scratch.paths, &programs(&scratch.paths), ours);
        assert!(there.is_none_or(|own| own.is_ours), "{ours}");
    }
}

#[test]
fn a_package_that_cannot_be_used_leaves_the_version_that_works() {
    let scratch = Scratch::new("judged");
    let from = scratch.paths.local_dir().join("from");
    package(&from, "tags", "1");
    let works = put_in(&from, &scratch.paths).unwrap();
    let refused = |change: &dyn Fn(), why: &str| {
        fs::remove_dir_all(&from).unwrap();
        package(&from, "tags", "2");
        change();
        let said = put_in(&from, &scratch.paths).unwrap_err();
        assert!(said.contains(why), "{said}");
        let there = packages::read(&works.folder, false).unwrap();
        assert_eq!((there.package.version.as_str(), &there.problem), ("1", &None));
        assert!(!is_unfinished(&scratch.paths));
    };

    let description = from.join(PACKAGE_FILE);
    refused(&|| fs::write(&description, "{").unwrap(), "damaged");
    let of_tomorrow = || {
        let own = r#"{"id":"tags","contract":99,"contributions":[]}"#;
        fs::write(&description, own).unwrap();
    };
    refused(&of_tomorrow, "newer Backspin");
    let wide = r#"{"permission":{"Files":"appdata:."},"reason":"x"}"#;
    refused(&|| may(&from, ("tags", "2"), wide), "appdata:.");
    let large = || {
        let file = fs::File::create(from.join("film.bin")).unwrap();
        file.set_len(MOST_IN_ALL + 1).unwrap();
    };
    refused(&large, "too large");
    let many = || {
        for own in 0..=MOST_FILES {
            fs::write(from.join("pictures").join(own.to_string()), "").unwrap();
        }
    };
    refused(&many, "too large");

    // The same where a developer builds: right in its place.
    many();
    for own in fs::read_dir(from.join("pictures")).unwrap() {
        let own = own.unwrap();
        fs::copy(own.path(), works.folder.join("pictures").join(own.file_name())).unwrap();
    }
    let said = put_in(&works.folder, &scratch.paths).unwrap_err();
    assert!(said.contains("too large"), "{said}");
}

const CLIPS: &str = r#"{"permission":"ChangeClips","reason":"to tag"}"#;
const INTERNET: &str = r#"{"permission":{"Internet":"a.example"},"reason":"to ask"}"#;

/// Whether the user is asked goes by what they chose, and by nothing the package says or by how the
/// one before is doing.
#[test]
fn what_a_new_version_wants_beyond_the_one_before_takes_a_yes_when_it_will_be_on() {
    let scratch = Scratch::new("agreed");
    let paths = &scratch.paths;
    let from = paths.local_dir().join("from");
    may(&from, ("tags", "2.0.0"), &format!("{CLIPS},{INTERNET}"));
    let sum = sum(&from).unwrap();
    let [clips, internet] = [Permission::ChangeClips, Permission::Internet("a.example".to_owned())];
    let installed = paths.user_packages_dir().join("tags");
    let wants = |is_on: Option<bool>, may: &[&Permission], agreed: Option<&Agreed>| {
        let _none = fs::remove_dir_all(&installed);
        let choice = Choice { is_on, ..Choice::default() };
        let wish = |own: &&Permission| Wish { permission: (*own).clone(), reason: String::new() };
        let permissions = may.iter().map(wish).collect();
        let setup = Setup { permissions, ..Setup::default() };
        let there = Package { setup, ..Package::default() };
        let before = Before { choice: &choice, package: Some(&there) };
        let arrived = bring(&from, paths).unwrap();
        match place(&arrived, before, agreed, (paths, &programs(paths))) {
            Ok(_) => Vec::new(),
            Err(Refused::WantsMore { package, sum: own, more }) => {
                assert_eq!((package.version.as_str(), &own), ("2.0.0", &sum));
                assert!(!installed.exists(), "nothing changed");
                more
            }
            Err(Refused::Because(why)) => unreachable!("{why}"),
        }
    };
    let yes = |version: &str, sum: &str, permissions: &[&Permission]| Agreed {
        addon: "tags".to_owned(),
        version: version.to_owned(),
        sum: sum.to_owned(),
        permissions: permissions.iter().map(|own| (*own).clone()).collect(),
    };
    let on = Some(true);
    let both = vec![clips.clone(), internet.clone()];
    assert_eq!(wants(on, &[], None), both, "of the one before nothing is left, or it is damaged");
    assert_eq!(wants(on, &[&clips], None), std::slice::from_ref(&internet));
    let to_one = yes("2.0.0", &sum, &[&internet]);
    assert_eq!(wants(on, &[], Some(&to_one)), std::slice::from_ref(&clips));
    let to_both = yes("2.0.0", &sum, &[&clips, &internet]);
    assert_eq!(wants(on, &[], Some(&to_both)), []);
    // The yes was to another package that lay there before.
    for other in [yes("1.9.0", &sum, &[&clips, &internet]), yes("2.0.0", "", &[&clips, &internet])]
    {
        assert_eq!(wants(on, &[], Some(&other)), both);
    }
    for off in [None, Some(false)] {
        assert_eq!(wants(off, &[], None), [], "what it may do stands where it is switched on");
    }

    // The same words with other code are another package.
    fs::write(from.join("addon.wasm"), "code").unwrap();
    assert_ne!(super::sum(&from).unwrap(), sum);

    // What a developer builds lies in its place already, and is asked about all the same.
    may(&installed, ("tags", "1"), CLIPS);
    let choice = Choice { is_on: on, ..Choice::default() };
    let before = Before { choice: &choice, package: None };
    let refused = judge(&bring(&installed, paths).unwrap(), before, None, &programs(paths));
    assert!(matches!(refused, Err(Refused::WantsMore { .. })), "{refused:?}");
}
