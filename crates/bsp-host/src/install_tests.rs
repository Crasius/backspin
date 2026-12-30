//! Packages put into a temp folder (`super`, rule `testing`): a stranger's, and ours signed with the
//! key of the tests, as a folder and as a file.

use std::io::Write as _;

use backspin_contract::CONTRACT;
use bsp_store::packages::proof::testing::{sign, signature};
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

/// What is there: `discord` in version 1.2.0, of ours and on, and may do nothing.
fn there() -> HashMap<String, There> {
    let own = There { ours: Some("1.2.0".to_owned()), may: Some(Vec::new()) };
    HashMap::from([("discord".to_owned(), own)])
}

fn put_in(from: &Path, paths: &AppPaths) -> Result<Found, String> {
    install(from, &[], &there(), paths).map_err(|refused| match refused {
        Refused::Because(why) => why,
        Refused::WantsMore(package, more) => format!("{} wants {more:?}", package.version),
    })
}

/// Everything in `folder` as one file beside it.
fn packed(folder: &Path) -> PathBuf {
    packed_with(folder, &[])
}

/// The same with these names on top, for a file that says "x" each.
fn packed_with(folder: &Path, names: &[&str]) -> PathBuf {
    let file = folder.with_extension(PACKED);
    let mut zip = ZipWriter::new(fs::File::create(&file).unwrap());
    let mut folders = vec![folder.to_owned()];
    while let Some(own) = folders.pop() {
        for item in fs::read_dir(own).unwrap().map(|item| item.unwrap().path()) {
            if item.is_dir() {
                folders.push(item);
                continue;
            }
            let name = item.strip_prefix(folder).unwrap().to_str().unwrap().replace('\\', "/");
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(&fs::read(item).unwrap()).unwrap();
        }
    }
    for name in names {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(b"x").unwrap();
    }
    zip.finish().unwrap();
    file
}

#[test]
fn a_new_version_takes_the_place_of_the_old_one_and_a_strangers_never_of_ours() {
    let scratch = Scratch::new("install");
    let from = scratch.paths.local_dir().join("from");
    package(&from, "tags", "1");
    put_in(&from, &scratch.paths).unwrap();
    fs::remove_dir_all(&from).unwrap();
    package(&from, "tags", "2");

    let found = put_in(&from.join(PACKAGE_FILE), &scratch.paths).unwrap();

    assert_eq!(found.package.version, "2");
    assert_eq!(fs::read_dir(found.folder.join("pictures")).unwrap().count(), 1);
    // Its own folder is a place to install from: a developer builds right into it.
    assert!(put_in(&found.folder, &scratch.paths).is_ok());

    for ours in ["discord", "cloud-s3", "share"] {
        package(&from, ours, "9.0.0");
        assert!(put_in(&from, &scratch.paths).unwrap_err().contains("comes with"), "{ours}");
    }
    package(&from, "../tags", "1");
    assert!(put_in(&from, &scratch.paths).is_err());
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
        let there =
            packages::read(&works.folder, Lies::WithUser(&Keys::of(&scratch.paths))).unwrap();
        assert_eq!((there.package.version.as_str(), &there.problem), ("1", &None));
        assert!(!scratch.paths.user_packages_dir().with_extension("new").exists());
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
    let changed = || {
        sign(&from);
        fs::write(from.join("pictures").join("2.png"), "y").unwrap();
    };
    refused(&changed, "as we signed it");

    // The same where a developer builds: right in its place.
    many();
    for own in fs::read_dir(from.join("pictures")).unwrap() {
        let own = own.unwrap();
        fs::copy(own.path(), works.folder.join("pictures").join(own.file_name())).unwrap();
    }
    let said = put_in(&works.folder, &scratch.paths).unwrap_err();
    assert!(said.contains("too large"), "{said}");
}

/// The PC went down between the two moves of a swap: the version before is all there is.
#[test]
fn the_version_before_comes_back_after_an_installation_that_did_not_end() {
    let scratch = Scratch::new("put-back");
    let from = scratch.paths.local_dir().join("from");
    package(&from, "tags", "1");
    let works = put_in(&from, &scratch.paths).unwrap();
    let on_its_way = scratch.paths.user_packages_dir().with_extension("new");
    package(&on_its_way.join("tags"), "tags", "2");
    fs::rename(&works.folder, on_its_way.join(BEFORE)).unwrap();
    put_back(&scratch.paths).unwrap();
    let version = || packages::described(&works.folder).unwrap().unwrap().version;
    assert_eq!((version(), on_its_way.exists()), ("1".to_owned(), false));

    // The new one was in its place already.
    package(&on_its_way.join(BEFORE), "tags", "0");
    put_back(&scratch.paths).unwrap();
    assert_eq!((version(), on_its_way.exists()), ("1".to_owned(), false));
}

/// A version with a fault that was mended since is signed too: nobody can bring it back.
#[test]
fn one_of_ours_is_taken_as_a_folder_or_a_file_when_it_is_newer() {
    let scratch = Scratch::new("ours");
    let from = scratch.paths.local_dir().join("from");
    let takes = |version: &str, is_packed: bool| {
        let _none = fs::remove_dir_all(&from);
        package(&from, "discord", version);
        sign(&from);
        let from = if is_packed { packed(&from) } else { from.clone() };
        put_in(&from, &scratch.paths).map(|own| (own.is_ours, own.package.version))
    };
    let new = |version: &str| Ok((true, version.to_owned()));
    let is_here =
        |there, version| Err(format!("Tags {there} is here already, and this is {version}"));
    for (is_packed, newer, newest) in [(false, "1.10.0", "1.10.1"), (true, "1.10.2", "1.11.0")] {
        for old in ["1.1.9", "1.2.0"] {
            assert_eq!(takes(old, is_packed), is_here("1.2.0", old));
        }
        assert_eq!(takes(newer, is_packed), new(newer));
        assert_eq!(takes(newest, is_packed), new(newest));
        // The core still knows 1.2.0, as when both were asked for at once.
        assert_eq!(takes(newer, is_packed), is_here(newest, newer));
    }
}

#[test]
fn nothing_of_a_file_is_unpacked_that_our_signature_does_not_name() {
    let scratch = Scratch::new("packed");
    let from = scratch.paths.local_dir().join("from");
    let picture = from.join("pictures").join("2.0.0.png");
    let says = |own: &dyn Fn(&mut serde_json::Value)| {
        let mut proof = serde_json::from_slice(&fs::read(from.join(PROOF_FILE)).unwrap()).unwrap();
        own(&mut proof);
        let proof = serde_json::to_vec(&proof).unwrap();
        fs::write(from.join(SIGNATURE_FILE), signature(&proof)).unwrap();
        fs::write(from.join(PROOF_FILE), proof).unwrap();
    };
    let names = |own: &mut serde_json::Value, name: &str| {
        let files = own["files"].as_object_mut().unwrap();
        let file = files.remove("pictures/2.0.0.png").unwrap();
        files.insert(name.to_owned(), file);
    };
    let changes: [(&str, &dyn Fn()); 5] = [
        ("no proof", &|| fs::remove_file(from.join(PROOF_FILE)).unwrap()),
        ("no signature", &|| fs::remove_file(from.join(SIGNATURE_FILE)).unwrap()),
        ("a file that is another one", &|| fs::write(&picture, "y").unwrap()),
        ("a longer one", &|| fs::write(&picture, "xx").unwrap()),
        ("one that is not in it", &|| fs::remove_file(&picture).unwrap()),
    ];
    let refused = |what: &str, file: &Path| {
        let error = put_in(file, &scratch.paths).unwrap_err();
        assert!(error.contains("no add-on of ours") || error.contains("signed"), "{what}: {error}");
        assert_eq!(fs::read_dir(scratch.paths.user_packages_dir()).unwrap().count(), 0, "{what}");
        assert!(!scratch.paths.user_packages_dir().with_extension("new").exists(), "{what}");
    };
    for (what, change) in changes {
        let _none = fs::remove_dir_all(&from);
        package(&from, "discord", "2.0.0");
        sign(&from);
        change();
        refused(what, &packed(&from));
    }
    // Signed all the same: a key that was stolen writes nowhere else either.
    for way_out in ["../../out.png", "..\\..\\out.png", "/out.png", "C:out.png", "a.png:b"] {
        let _none = fs::remove_dir_all(&from);
        package(&from, "discord", "2.0.0");
        sign(&from);
        says(&|own| names(own, way_out));
        refused(way_out, &packed_with(&from, &[way_out]));
        assert!(!scratch.paths.local_dir().join("out.png").exists(), "{way_out}");
    }
    fs::write(from.with_extension(PACKED), "no zip").unwrap();
    let error = put_in(&from.with_extension(PACKED), &scratch.paths).unwrap_err();
    assert!(error.contains("no add-on of ours"), "{error}");

    fs::remove_dir_all(&from).unwrap();
    package(&from, "discord", "2.0.0");
    sign(&from);
    fs::write(from.join("addon.cwasm"), "code").unwrap();
    let found = put_in(&packed(&from), &scratch.paths).unwrap();
    assert!(found.is_ours && !found.folder.join("addon.cwasm").exists(), "it stays in the file");
}

#[test]
fn what_a_new_version_wants_beyond_the_one_that_is_on_takes_a_yes() {
    let scratch = Scratch::new("agreed");
    let from = scratch.paths.local_dir().join("from");
    let wishes = r#"{"permission":"ChangeClips","reason":"to tag"},{"permission":{"Internet":"a.example"},"reason":"to ask"}"#;
    may(&from, ("discord", "2.0.0"), wishes);
    sign(&from);
    let [clips, internet] = [Permission::ChangeClips, Permission::Internet("a.example".to_owned())];
    let installed = scratch.paths.user_packages_dir().join("discord");
    let wants = |may: Option<Vec<Permission>>, agreed: &[Permission]| {
        let _none = fs::remove_dir_all(&installed);
        let mut there = there();
        there.get_mut("discord").unwrap().may = may;
        match install(&from, agreed, &there, &scratch.paths) {
            Ok(_) => Vec::new(),
            Err(Refused::WantsMore(package, more)) => {
                assert_eq!(package.version, "2.0.0");
                more
            }
            Err(Refused::Because(why)) => unreachable!("{why}"),
        }
    };
    let both = vec![clips.clone(), internet.clone()];
    assert_eq!(wants(Some(Vec::new()), &[]), both);
    assert_eq!(wants(Some(vec![clips.clone()]), &[]), std::slice::from_ref(&internet));
    assert_eq!(wants(Some(Vec::new()), &[internet]), [clips], "a yes is to what was read");
    assert!(!installed.exists(), "nothing changed");
    assert_eq!(wants(Some(Vec::new()), &both), []);
    assert_eq!(wants(None, &[]), [], "it is off: what it may do stands where it is switched on");
}
