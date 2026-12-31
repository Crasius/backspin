//! The takeover of folders that main's own code wrote (commit 201215bd): the files of
//! `tests/fixtures/from_main` are what the programs of version 0.7 leave of a bucket, a network
//! share and an account of Backspin Cloud whose every setting is away from its default, with an
//! upload that was under way and links of every kind.

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use backspin_contract::decode;
use bsp_cloud::KeyStore;
use bsp_cloud::files::journal_file;
use bsp_cloud::journal::Journal;
use bsp_cloud::secret::{S3Keys, Secret};
use bsp_cloud::settings::TargetId;
use bsp_model::ids::ClipId;
use serde_json::Value;

use super::tests::keep_in;
use super::{BUCKET, CHOSEN, FOLDER, KNOWN, LINKS, SESSION, SHARE, SHARING, take_over};
use crate::keep::Keep;
use crate::scratch::Scratch;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/from_main");

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for item in fs::read_dir(from).unwrap().map(Result::unwrap) {
        let to = to.join(item.file_name());
        if item.path().is_dir() { copy(&item.path(), &to) } else { drop(fs::copy(item.path(), to)) }
    }
}

/// Every file below `folder` with what is in it.
fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for item in fs::read_dir(folder).unwrap().map(|item| item.unwrap().path()) {
        if item.is_dir() {
            found.extend(files(&item));
        } else {
            found.push((item.clone(), fs::read(&item).unwrap()));
        }
    }
    found
}

/// A user's folders as main left them, and their store with the secrets of its three programs.
fn left(name: &str) -> (Scratch, KeyStore) {
    let scratch = Scratch::new(name);
    let from = Path::new(FIXTURES);
    fs::create_dir_all(scratch.paths.config_dir()).unwrap();
    fs::copy(from.join("settings.json"), scratch.paths.settings_file()).unwrap();
    copy(&from.join("addons"), &scratch.paths.local_dir().join("addons"));
    let store = KeyStore::in_memory();
    let keys = S3Keys::new("test-id".to_owned(), "test-key".to_owned()).unwrap();
    let before = store.before();
    before.store(&bucket_id(), &keys).unwrap();
    before.store_secret(SHARE, &Secret::new("NAS\\ada\ntest-word".to_owned())).unwrap();
    before.store_secret(SESSION, &Secret::new("test-refresh".to_owned())).unwrap();
    (scratch, store)
}

fn bucket_id() -> TargetId {
    TargetId::new("s3-1").unwrap()
}

/// Takes over the add-on `id`, which leaves main's own files and secrets as they were: the user may
/// go back.
fn taken(scratch: &Scratch, store: &KeyStore, id: &str, secrets: &[&str]) -> Keep {
    let own = keep_in(store.clone(), scratch, id, secrets);
    let before = files(scratch.paths.local_dir());
    let is_on = take_over(id, &scratch.paths, &own).unwrap();
    assert_eq!(is_on, Some(true), "{id}");
    let store = store.before();
    for (file, bytes) in before {
        assert_eq!(fs::read(&file).unwrap(), bytes, "{}", file.display());
    }
    assert!(store.load(&bucket_id()).unwrap().is_some(), "main's keys");
    assert!(store.load_secret(SHARE).unwrap().is_some(), "main's login");
    own
}

/// What the add-on finds under `name`.
fn saved(own: &Keep, name: &str) -> Value {
    own.saved(name).map_or(Value::Null, |value| decode(&value.0).unwrap())
}

/// The values of `wanted` that stand nowhere in what the add-on and the host keep.
fn lost(scratch: &Scratch, own: &Keep, wanted: &[Value]) -> Vec<Value> {
    fn holds(all: &Value, one: &Value) -> bool {
        match all {
            Value::Array(all) => all.iter().any(|own| holds(own, one)),
            Value::Object(all) => all.values().any(|own| holds(own, one)),
            own => own == one,
        }
    }
    let mut kept: Vec<Value> =
        [BUCKET, FOLDER, CHOSEN, SHARING, KNOWN].map(|name| saved(own, name)).into();
    for (file, bytes) in files(scratch.paths.local_dir()) {
        if file.ends_with("storage.json") {
            kept.push(serde_json::from_slice(&bytes).unwrap());
        }
    }
    let kept = Value::Array(kept);
    wanted.iter().filter(|one| !holds(&kept, one)).cloned().collect()
}

/// Both windows of the hours, with their days and to the minute, and how fast the line took an upload.
/// What main measured of the way back was never shown and stays in its file alone.
fn line_values() -> Vec<Value> {
    [31, 1320, 390, 96, 60, 540, 41_000_000].map(Value::from).into()
}

const NONE: [Value; 0] = [];

/// Regression: a file that did not read once counted as one with nothing in it, and the takeover as
/// done. Nothing is taken over while one of main's files does not read, and none of them changes.
#[test]
fn a_file_of_main_that_does_not_read_is_tried_again_and_stays_as_it_is() {
    for (id, secrets, read) in [
        ("s3-storage", &["key_id", "key"][..], &["settings", "cloud-s3/settings"][..]),
        ("network-share", &["password"], &["settings", "share/settings"]),
        (
            "backspin-cloud",
            &[],
            &[
                "settings",
                "backspin-cloud/settings",
                "backspin-cloud/account",
                "backspin-cloud/shares",
            ],
        ),
    ] {
        let (scratch, store) = left(&format!("from-main-unread-{id}"));
        for name in read {
            let file = match *name {
                "settings" => scratch.paths.settings_file(),
                name => scratch.paths.local_dir().join("addons").join(format!("{name}.json")),
            };
            let whole = fs::read(&file).unwrap_or_else(|_| b"{}".to_vec());
            fs::write(&file, &whole).unwrap();
            let own = keep_in(store.clone(), &scratch, id, secrets);
            let refuses = |why: &str| {
                assert!(take_over(id, &scratch.paths, &own).is_err(), "{name} {why}");
                assert_eq!(own.saved(CHOSEN), None, "{name} {why}: nothing is written");
            };
            // Nobody else may read it: as a scanner of viruses holds a file.
            let held = fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
            refuses("is held");
            drop(held);
            fs::write(&file, b"{ \"upload_after\": ").unwrap();
            let before = (files(scratch.paths.local_dir()), files(scratch.paths.config_dir()));
            refuses("is damaged");
            let after = (files(scratch.paths.local_dir()), files(scratch.paths.config_dir()));
            assert!(before == after, "{name}: main's files stay");
            fs::write(&file, whole).unwrap();
        }
        taken(&scratch, &store, id, secrets);
    }
}

#[test]
fn a_bucket_of_main_goes_on_whole() {
    let (scratch, store) = left("from-main-bucket");
    let own = taken(&scratch, &store, "s3-storage", &["key_id", "key"]);
    let place = saved(&own, BUCKET);
    assert_eq!(place["endpoint"], "https://s3.eu-central-003.example.com");
    assert_eq!((&place["region"], &place["bucket"]), (&"eu-central-003".into(), &"clips".into()));
    assert_eq!((&place["folder"], &place["is_in_host"]), (&"games/pc".into(), &false.into()));
    assert_eq!(own.secret("key").unwrap().unwrap().expose(), "test-key");
    let mut wanted = line_values();
    wanted.extend(["My clips", "BackblazeB2"].map(Value::from));
    wanted.push(1_797_100_000_000_i64.into());
    assert_eq!(lost(&scratch, &own, &wanted), NONE);

    // The upload that was under way goes on where it was.
    let clip = ClipId::from_u128(7);
    let journal = Journal::load(&journal_file(&scratch.paths, clip)).unwrap();
    assert_eq!((journal.target.clone(), journal.bytes_done()), (bucket_id(), 8 << 20));
    assert_eq!(lost(&scratch, &own, &["s3-1".into()]), NONE, "the id its copies have");
}

#[test]
fn a_network_share_of_main_goes_on_whole() {
    let (scratch, store) = left("from-main-share");
    let own = taken(&scratch, &store, "network-share", &["password"]);
    let place = saved(&own, FOLDER);
    assert_eq!(
        (&place["folder"], &place["user"]),
        (&r"\\nas\clips\backspin".into(), &r"NAS\ada".into())
    );
    assert_eq!(own.secret("password").unwrap().unwrap().expose(), "test-word");
    assert_eq!(lost(&scratch, &own, &[1_797_100_000_000_i64.into()]), NONE, "its last test");
}

/// Of a link, what the user sees.
#[derive(serde::Deserialize)]
struct Told {
    id: String,
    is_blocked: bool,
    made: Option<ToldMade>,
}

#[derive(serde::Deserialize)]
struct ToldMade {
    layers: String,
}

#[test]
fn an_account_of_main_goes_on_whole_with_its_links() {
    let (scratch, store) = left("from-main-cloud");
    let own = taken(&scratch, &store, "backspin-cloud", &[]);
    assert_eq!(saved(&own, KNOWN)["account"], "account-0123456789abcdef0123456789abcdef");
    assert!(own.has_secret("account"));
    let mut wanted = line_values();
    wanted.push("Balanced".into());
    assert_eq!(lost(&scratch, &own, &wanted), NONE);

    let links: Vec<Told> = decode(&own.saved(LINKS).unwrap().0).unwrap();
    let said: Vec<_> = links.iter().map(|link| (&*link.id, link.is_blocked)).collect();
    assert_eq!(said, [("id-1", false), ("id-2", true), ("id-3", false), ("id-4", false)]);
    let layers = links.iter().filter_map(|link| Some(&*link.made.as_ref()?.layers));
    let drawn: Vec<_> = layers.map(|layers| layers.contains(r#""on":true"#)).collect();
    assert_eq!(drawn, [true, false], "the overlay a link was made with");
    let files = scratch.paths.local_dir().join("addons/backspin-cloud/links.json");
    let files = fs::read_to_string(files).unwrap();
    for own in ["left-over", "video-of-link", "strip", "copy-8"] {
        assert!(files.contains(own), "{own} exists for a link alone: {files}");
    }
}
