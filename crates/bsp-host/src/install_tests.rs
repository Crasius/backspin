//! Packages put into a temp folder (`super`, rule `testing`): a stranger's, and ours signed with the
//! key of the tests, as a folder and as a file.

use std::path::PathBuf;

use backspin_contract::CONTRACT;
use backspin_contract::package::{Opens, Setup, Wish};
use bsp_store::packages::SHIPPED_FOLDER;
use bsp_store::packages::arriving::is_unfinished;
use bsp_store::packages::proof::MOST_FILES;
use bsp_store::packages::proof::testing::{sign, signature};
use serde_json::json;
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

/// Backspin's own programs, which `discord` 1.2.0 came with.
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
    place(arrived, before, None, (paths, &programs(paths))).map_err(|refused| match refused {
        Refused::Because(why) => why,
        Refused::WantsMore { package, more, .. } => format!("{} wants {more:?}", package.version),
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
    let changed = || {
        sign(&from);
        fs::write(from.join("pictures").join("2.png"), "y").unwrap();
    };
    refused(&changed, "download it again");

    // The same where a developer builds: right in its place.
    many();
    for own in fs::read_dir(from.join("pictures")).unwrap() {
        let own = own.unwrap();
        fs::copy(own.path(), works.folder.join("pictures").join(own.file_name())).unwrap();
    }
    let said = put_in(&works.folder, &scratch.paths).unwrap_err();
    assert!(said.contains("too large"), "{said}");
}

/// What a developer builds lies in its place already. It hears the same as any other: an id that is
/// ours, a version that does not count, and what it wants to do beyond the one that ran.
#[test]
fn what_was_built_in_its_place_is_judged_like_any_other() {
    let scratch = Scratch::new("in-place");
    let user = scratch.paths.user_packages_dir();
    for ours in ["discord", "cloud-s3", "share"] {
        package(&user.join(ours), ours, "9.0.0");
        assert!(put_in(&user.join(ours), &scratch.paths).unwrap_err().contains("comes with"));
    }
    package(&user.join("discord"), "discord", "1.1.0");
    sign(&user.join("discord"));
    let error = put_in(&user.join("discord"), &scratch.paths).unwrap_err();
    assert!(error.contains("you have Tags 1.2.0"), "{error}");

    may(&user.join("tags"), ("tags", "1"), r#"{"permission":"ChangeClips","reason":"to tag"}"#);
    let on = Choice { is_on: Some(true), ..Choice::default() };
    let before = Before { choice: &on, package: None };
    let arrived = bring(&user.join("tags"), &scratch.paths).unwrap();
    let refused = place(arrived, before, None, (&scratch.paths, &programs(&scratch.paths)));
    assert!(matches!(refused, Err(Refused::WantsMore { .. })), "{refused:?}");
}

/// Two were asked for at once, and the older one is ready last.
#[test]
fn an_older_version_that_was_on_its_way_too_does_not_take_the_place_of_the_newer_one() {
    let scratch = Scratch::new("at-once");
    let ready = |version: &str| {
        let from = scratch.paths.local_dir().join(version);
        package(&from, "discord", version);
        sign(&from);
        bring(&from, &scratch.paths).unwrap()
    };
    let (older, newer) = (ready("1.5.0"), ready("2.0.0"));
    let put = |arrived: Arrived| {
        let before = Before { choice: &Choice::default(), package: None };
        place(arrived, before, None, (&scratch.paths, &programs(&scratch.paths)))
    };
    assert_eq!(put(newer).unwrap().package.version, "2.0.0");
    assert!(matches!(put(older), Err(Refused::Because(_))));
    let there = packages::one(&scratch.paths, &programs(&scratch.paths), "discord").unwrap();
    assert_eq!((there.package.version.as_str(), there.problem), ("2.0.0", None));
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
    let is_here = |there, version| Err(t!("install.not_newer", name = "Tags", there, version));
    let rounds = [(false, "1.2.0", "1.10.0", "1.10.1"), (true, "1.10.1", "1.10.2", "1.11.0")];
    for (is_packed, there, newer, newest) in rounds {
        for old in ["1.1.9", there] {
            assert_eq!(takes(old, is_packed), is_here(there, old));
        }
        assert_eq!(takes(newer, is_packed), new(newer));
        assert_eq!(takes(newest, is_packed), new(newest));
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
        assert!(error.contains("download it again") || error.contains("newer"), "{what}: {error}");
        assert_eq!(fs::read_dir(scratch.paths.user_packages_dir()).unwrap().count(), 0, "{what}");
        assert!(!is_unfinished(&scratch.paths), "{what}");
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

const CLIPS: &str = r#"{"permission":"ChangeClips","reason":"to tag"}"#;
const INTERNET: &str = r#"{"permission":{"Internet":"a.example"},"reason":"to ask"}"#;

/// Whether the user is asked goes by what they chose, and by nothing the package says or by how the
/// one before is doing.
#[test]
fn what_a_new_version_wants_beyond_the_one_before_takes_a_yes_when_it_will_be_on() {
    let scratch = Scratch::new("agreed");
    let paths = &scratch.paths;
    let from = paths.local_dir().join("from");
    may(&from, ("discord", "2.0.0"), &format!("{CLIPS},{INTERNET}"));
    sign(&from);
    let sum = proof::sum(&from).unwrap();
    let [clips, internet] = [Permission::ChangeClips, Permission::Internet("a.example".to_owned())];
    let installed = paths.user_packages_dir().join("discord");
    let wants = |is_on: Option<bool>, may: &[&Permission], agreed: Option<&Agreed>| {
        let _none = fs::remove_dir_all(&installed);
        let choice = Choice { is_on, ..Choice::default() };
        let wish = |own: &&Permission| Wish { permission: (*own).clone(), reason: String::new() };
        let permissions = may.iter().map(wish).collect();
        let setup = Setup { permissions, ..Setup::default() };
        let there = Package { setup, ..Package::default() };
        let before = Before { choice: &choice, package: Some(&there) };
        let arrived = bring(&from, paths).unwrap();
        match place(arrived, before, agreed, (paths, &programs(paths))) {
            Ok(_) => Vec::new(),
            Err(Refused::WantsMore { package, sum: own, more }) => {
                assert_eq!((package.version.as_str(), &own), ("2.0.0", &sum));
                assert!(!installed.exists(), "nothing changed");
                assert_eq!(more.opens, []);
                more.permissions
            }
            Err(Refused::Because(why)) => unreachable!("{why}"),
        }
    };
    let yes = |version: &str, sum: &str, permissions: &[&Permission]| Agreed {
        addon: "discord".to_owned(),
        version: version.to_owned(),
        sum: sum.to_owned(),
        permissions: permissions.iter().map(|own| (*own).clone()).collect(),
        opens: Vec::new(),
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

    // It was on by itself: a new version of it is on too, and asks.
    let shipped = programs(paths).join(SHIPPED_FOLDER).join("discord").join(PACKAGE_FILE);
    let by_default = |file: &Path| {
        let own = fs::read_to_string(file).unwrap();
        fs::write(file, own.replacen('{', r#"{"enabled_by_default":true,"#, 1)).unwrap();
    };
    by_default(&shipped);
    assert_eq!(wants(None, &[], None), both);
}

/// What Backspin itself opens for a game is no permission of the add-on, and the user is asked
/// about it like one: another host or port, and another game with the same ones.
#[test]
fn what_backspin_opens_for_a_game_takes_a_yes_like_a_permission() {
    let scratch = Scratch::new("agreed-games");
    let paths = &scratch.paths;
    let from = paths.local_dir().join("from");
    let game = |id: &str, hosts: &[&str], port: u16| {
        let report = json!({ "hosts": hosts, "file": ["Client", "lock"] });
        json!({ "id": id, "poll": { "port": port }, "report": report }).to_string()
    };
    let bringing = |games: &[String]| {
        let setup = Setup { games: games.to_vec(), ..Setup::default() };
        let (id, version) = ("discord".to_owned(), "2.0.0".to_owned());
        Package { id, version, contract: CONTRACT, setup, ..Package::default() }
    };
    let on = Choice { is_on: Some(true), ..Choice::default() };
    let wants = |games: &[String], there: Option<&Package>, yes: Option<Vec<Opening>>| {
        let _none = fs::remove_dir_all(paths.user_packages_dir().join("discord"));
        let _none = fs::remove_dir_all(&from);
        fs::create_dir_all(&from).unwrap();
        fs::write(from.join(PACKAGE_FILE), serde_json::to_vec(&bringing(games)).unwrap()).unwrap();
        sign(&from);
        let (addon, version) = ("discord".to_owned(), "2.0.0".to_owned());
        let sum = proof::sum(&from).unwrap();
        let yes = yes.map(|opens| Agreed { addon, version, sum, permissions: Vec::new(), opens });
        let before = Before { choice: &on, package: there };
        let arrived = bring(&from, paths).unwrap();
        match place(arrived, before, yes.as_ref(), (paths, &programs(paths))) {
            Ok(_) => Vec::new(),
            Err(Refused::WantsMore { more, .. }) => {
                assert_eq!(more.permissions, []);
                more.opens
            }
            Err(Refused::Because(why)) => unreachable!("{why}"),
        }
    };
    let opens = |game: &str, what: Opens| Opening { game: game.to_owned(), what };
    let host = |game: &str, own: &str| opens(game, Opens::Host(own.to_owned()));
    let file = |game: &str| opens(game, Opens::Reads(r"AppData\Local\Client\lock".to_owned()));
    let port = |game: &str, own: u16| opens(game, Opens::Port(Some(own)));

    let before = bringing(&[game("a", &["a.example"], 1)]);
    let there = Some(&before);
    assert_eq!(wants(&before.setup.games, there, None), []);
    let all = [port("a", 1), host("a", "a.example"), file("a")];
    assert_eq!(wants(&before.setup.games, None, None), all, "nothing was there");
    let more = [game("a", &["a.example", "b.example"], 2)];
    let new = [port("a", 2), host("a", "b.example")];
    assert_eq!(wants(&more, there, None), new);
    assert_eq!(wants(&more, there, Some(vec![new[0].clone()])), new[1..]);
    assert_eq!(wants(&more, there, Some(new.to_vec())), []);
    let another = [game("a", &["a.example"], 1), game("b", &["a.example"], 1)];
    assert_eq!(wants(&another, there, None), [port("b", 1), host("b", "a.example"), file("b")]);
}
