//! Packages put into a temp folder (`super`, rule `testing`): a stranger's, and one that says it is
//! ours.

use std::iter;

use backspin_contract::CONTRACT;
use backspin_contract::package::{MOST_FILES, MOST_IN_ALL, Setup, Wish};
use bsp_store::packages::arriving::is_unfinished;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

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

/// One the user has already, and that asks for nothing.
fn put_in(from: &Path, paths: &AppPaths) -> Result<Found, String> {
    let there = Package::default();
    let arrived = bring(from, paths)?;
    let placed = place(&arrived, Before::Works(&there), None, (paths, &programs(paths)));
    placed.map_err(|refused| match refused {
        Refused::Because(why) => why,
        Refused::WantsMore { package, more, .. } => format!("{} wants {more:?}", package.version),
    })
}

/// A zip `tags.bspaddon` beside `folder`, with these files.
fn zipped<'a>(folder: &Path, files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> PathBuf {
    let file = folder.with_file_name(format!("tags.{PACKED}"));
    let mut zip = ZipWriter::new(fs::File::create(&file).unwrap());
    for (name, bytes) in files {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    file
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

/// The file others get, and the folder it was made of, are one package: a yes to one is a yes to the
/// other.
#[test]
fn a_package_in_one_file_is_the_same_as_in_its_folder() {
    let scratch = Scratch::new("one-file");
    let from = scratch.paths.local_dir().join("from");
    package(&from, "tags", "2");
    let json = fs::read(from.join(PACKAGE_FILE)).unwrap();
    // As other zip programs write it, with an entry for a folder.
    let file = zipped(&from, [(PACKAGE_FILE, &json[..]), ("pictures/2.png", b"x")]);

    let sums = [&from, &file].map(|own| bring(own, &scratch.paths).unwrap().sum);
    assert_eq!(sums[0], sums[1]);
    let found = put_in(&file, &scratch.paths).unwrap();
    assert_eq!((found.package.version.as_str(), found.is_ours), ("2", false));
    assert_eq!(fs::read(found.folder.join("pictures/2.png")).unwrap(), b"x");
    assert!(!is_unfinished(&scratch.paths));
}

/// Nobody at Backspin made that file: what it says of itself decides neither where something lands nor
/// how much.
#[test]
fn a_file_anybody_made_writes_nothing_outside_its_package_and_no_more_than_one_may_hold() {
    let scratch = Scratch::new("bad-file");
    let from = scratch.paths.local_dir().join("from");
    package(&from, "tags", "1");
    let works = put_in(&from, &scratch.paths).unwrap();
    package(&from, "tags", "2");
    let json = fs::read(from.join(PACKAGE_FILE)).unwrap();
    let there = |folder: &Path| {
        let mut all = fs::read_dir(folder).unwrap().map(|own| own.unwrap().path());
        let mut all: Vec<_> = all.by_ref().collect();
        all.sort();
        all
    };
    let refused = |file: &Path, why: &str| {
        let before = there(scratch.paths.local_dir());
        let said = put_in(file, &scratch.paths).unwrap_err();
        assert!(said.contains(why), "{said}");
        assert_eq!(there(scratch.paths.local_dir()), before);
        let own = packages::read(&works.folder, false).unwrap();
        assert_eq!((own.package.version.as_str(), &own.problem), ("1", &None));
    };

    let outside = scratch.paths.local_dir().join("out.dll").display().to_string();
    let bad = ["../out.dll", "a/../../out.dll", r"..\out.dll", &outside, "/out.dll", "a//b", "nul"];
    for name in bad.into_iter().chain(["pictures/con.png", "a:b", "end.", "end "]) {
        let files = [(PACKAGE_FILE, &json[..]), (name, &b"x"[..])];
        refused(&zipped(&from, files), "tags is no whole add-on");
    }
    // Zeros pack to nothing: the file itself is small.
    let zeros = vec![0; usize::try_from(MOST_IN_ALL).unwrap()];
    refused(&zipped(&from, [(PACKAGE_FILE, &json[..]), ("film.bin", &zeros)]), "too large");
    let names: Vec<_> = (0..MOST_FILES).map(|own| format!("pictures/{own}")).collect();
    let many = names.iter().map(|own| (own.as_str(), &b""[..]));
    refused(&zipped(&from, iter::once((PACKAGE_FILE, &json[..])).chain(many)), "too large");
    let deep = "a/".repeat(MOST_FILES) + "a";
    refused(&zipped(&from, [(PACKAGE_FILE, &json[..]), (&deep, b"")]), "too large");

    let file = zipped(&from, [("words.txt", &b"x"[..])]);
    refused(&file, "This is no add-on");
    let whole = fs::read(zipped(&from, [(PACKAGE_FILE, &json[..])])).unwrap();
    for bytes in [&b"no zip"[..], &whole[..whole.len() / 2]] {
        fs::write(&file, bytes).unwrap();
        refused(&file, "tags is no whole add-on");
    }
    // A byte of what it holds is another one.
    let mut other = whole;
    let at = other.windows(PACKAGE_FILE.len()).position(|own| own == PACKAGE_FILE.as_bytes());
    let byte = &mut other[at.unwrap() + PACKAGE_FILE.len() + 20];
    *byte = !*byte;
    fs::write(&file, other).unwrap();
    refused(&file, "tags is no whole add-on");
}

const CLIPS: &str = r#"{"permission":"ChangeClips","reason":"to tag"}"#;
const INTERNET: &str = r#"{"permission":{"Internet":"a.example"},"reason":"to ask"}"#;

/// The user is asked about an add-on nobody had yet, whatever it wants, and about what a new version
/// wants beyond the one before.
#[test]
fn a_new_add_on_and_what_a_new_version_wants_beyond_the_one_before_take_a_yes() {
    let scratch = Scratch::new("agreed");
    let paths = &scratch.paths;
    let from = paths.local_dir().join("from");
    may(&from, ("tags", "2.0.0"), &format!("{CLIPS},{INTERNET}"));
    let sum = sum(&from).unwrap();
    let [clips, internet] = [Permission::ChangeClips, Permission::Internet("a.example".to_owned())];
    let installed = paths.user_packages_dir().join("tags");
    let may_do = |may: &[&Permission]| {
        let wish = |own: &&Permission| Wish { permission: (*own).clone(), reason: String::new() };
        let permissions = may.iter().map(wish).collect();
        Package { setup: Setup { permissions, ..Setup::default() }, ..Package::default() }
    };
    let wants = |before: Before<'_>, agreed: Option<&Agreed>| {
        let _none = fs::remove_dir_all(&installed);
        let arrived = bring(&from, paths).unwrap();
        match place(&arrived, before, agreed, (paths, &programs(paths))) {
            Ok(_) => None,
            Err(Refused::WantsMore { package, sum: own, more }) => {
                assert_eq!((package.id.as_str(), own), ("tags", super::sum(&from).unwrap()));
                assert!(!installed.exists(), "nothing changed");
                Some(more)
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
    let both = || Some(vec![clips.clone(), internet.clone()]);
    let (little, clips_only) = (may_do(&[]), may_do(&[&clips]));
    let (little, clips_only) = (Before::Works(&little), Before::Works(&clips_only));
    assert_eq!(wants(clips_only, None), Some(vec![internet.clone()]));
    let to_one = yes("2.0.0", &sum, &[&internet]);
    let to_both = yes("2.0.0", &sum, &[&clips, &internet]);
    // The yes was to another package that lay there before.
    let others = [yes("1.9.0", &sum, &[&clips, &internet]), yes("2.0.0", "", &[&clips, &internet])];
    for before in [Before::Nobody, Before::Damaged, little] {
        assert_eq!(wants(before, None), both(), "{before:?}");
        assert_eq!(wants(before, Some(&to_one)), Some(vec![clips.clone()]));
        assert_eq!(wants(before, Some(&to_both)), None);
        for other in &others {
            assert_eq!(wants(before, Some(other)), both());
        }
    }

    // The same words with other code are another package.
    fs::write(from.join("addon.wasm"), "code").unwrap();
    assert_ne!(super::sum(&from).unwrap(), sum);

    // One that asks for nothing.
    package(&from, "tags", "1.0.0");
    let none = yes("1.0.0", &super::sum(&from).unwrap(), &[]);
    assert_eq!(wants(Before::Nobody, None), Some(Vec::new()));
    assert_eq!(wants(Before::Nobody, Some(&none)), None);
    assert_eq!(wants(Before::Damaged, None), None);

    // What a developer builds lies in its place already, and is asked about all the same.
    may(&installed, ("tags", "1"), CLIPS);
    let there = (Before::Nobody, programs(paths));
    let refused = judge(&bring(&installed, paths).unwrap(), there.0, None, &there.1);
    assert!(matches!(refused, Err(Refused::WantsMore { .. })), "{refused:?}");
}
