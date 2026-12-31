//! Add-ons that keep clips elsewhere, in a real host: the folder is a temp folder, the service a
//! listener on loopback, the secrets lie in memory. Nothing here meets the user's places, keys or
//! accounts.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod support;

use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, UNIX_EPOCH};

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, Cause, FromHost, ToHost, Who, Whose};
use backspin_contract::message::{FromAddon, Ticket, ViewId};
use backspin_contract::moving::{MoveAsk, MoveStand, MoveTo, MoveWay};
use backspin_contract::op::{Fault, HttpRequest, Op, Question, SignIn, Target};
use backspin_contract::package::{Other, Permission, Setup, Wish};
use backspin_contract::place::{Content, Contribution, Place as Where};
use backspin_contract::storage::{Folder, STORAGE, Signed, Storage, StorageOp};
use backspin_contract::view::{Kind, Node, On, Tone, Value};
use backspin_contract::{Blob, decode, encode};
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::TargetId;
use bsp_host::{Host, Seams, Storages};
use bsp_ipc::storage::message::action::{
    CHECK_COPY, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, UPLOAD_NOW,
};
use bsp_ipc::storage::message::{FromStorage, Outcome, ToStorage};
use bsp_ipc::{StorageClient, StorageEvent, storage_pipe_name};
use bsp_model::addon::AddonId;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_storage::export::Program;
use bsp_storage::pacing::Pacing;
use bsp_store::packages::{SHIPPED_FOLDER, file_name};
use bsp_wasm::Limits;
use support::module::{ASKED, Module};
use support::{App, Place, set_version, write_package};

/// Months after the clip in `clip.json`.
const NOW: WallTime = WallTime::from_unix_millis(1_800_000_000_000);
const CLIP: u128 = 0x0a1b_2c3d_4e5f_4a6b_8c7d_9e0f_1a2b_3c4d;

/// Asked for all of these, on this PC.
fn may(permissions: &[Permission], contributions: Vec<Contribution>) -> Setup {
    let wish =
        |own: &Permission| Wish { permission: own.clone(), reason: "for the test".to_owned() };
    let permissions = permissions.iter().map(wish).collect();
    Setup {
        permissions,
        contributions,
        works_in_background: true,
        storage: STORAGE,
        ..Setup::default()
    }
}

/// Storages with pipes of this test's own. The recorder's is one nobody serves, so nothing goes by
/// itself.
fn storages(name: &str) -> (Seams, String) {
    let named = format!("-{name}-{}", std::process::id());
    let storages = Storages {
        clock: Arc::new(ManualClock::new(Timestamp::from_hns(1), NOW)),
        pacing: Pacing::real(),
        recorder_pipe: format!(r"\\.\pipe\Backspin.test.host.recorder{named}"),
        named: named.clone(),
        exporter: Arc::new(Program(PathBuf::from("no recorder here"))),
        film_strip: |_file, _size| None,
        connection: bsp_cloud::connection,
    };
    let pipe = storage_pipe_name(&format!("share{named}")).unwrap();
    (Seams { storages: Some(storages), ..Seams::default() }, pipe)
}

/// A clip whose video was written long ago: one that may still be saved waits a while.
fn old_clip(place: &Place, id: u128, sidecar: &str, bytes: usize) {
    place.clip(id, sidecar, bytes);
    let video = place.paths.clips_dir().join("cs2").join(format!("clip {id}.mp4"));
    let file = fs::File::options().write(true).open(video).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_millis(1_794_000_615_250)).unwrap();
}

fn videos_in(folder: &Path) -> Vec<PathBuf> {
    let paths = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    paths
        .flat_map(|path| if path.is_dir() { videos_in(&path) } else { vec![path] })
        .filter(|path| path.extension().is_some_and(|ext| ext == "mp4"))
        .collect()
}

/// The app has `action` done with the clip at the storage behind `pipe`, whose question it is
/// whether what it said is the end.
fn does(pipe: &str, action: &str, clip: u128, ends: impl Fn(&FromStorage) -> bool) -> FromStorage {
    let (seen, events) = channel();
    let app = StorageClient::connect(pipe, move |event| {
        let _over = seen.send(event);
    });
    let app = app.expect("the storage is there");
    let clip = Some(bsp_model::ids::ClipId::from_u128(clip).to_string());
    app.send(&ToStorage::Invoke { job: 1, action: action.to_owned(), clip }).unwrap();
    loop {
        match events.recv().expect("the storage is there") {
            StorageEvent::Notice(FromStorage::Failed { sentence, .. }) => panic!("{sentence}"),
            StorageEvent::Notice(said) if ends(&said) => return said,
            StorageEvent::Notice(_) => {}
            StorageEvent::Disconnected(reason) => panic!("the storage left: {reason:?}"),
        }
    }
}

/// The user picks "Move to NAS" in the clip's menu; returns once its copy is there.
fn moves_clip(pipe: &str, clip: u128) {
    let id = bsp_model::ids::ClipId::from_u128(clip).to_string();
    does(pipe, UPLOAD_NOW, clip, |said| *said == FromStorage::ClipChanged { clip: id.clone() });
}

/// The same for an action that ends with its job.
fn done(pipe: &str, action: &str, clip: u128) -> Outcome {
    let said = does(pipe, action, clip, |said| matches!(said, FromStorage::Done { .. }));
    let FromStorage::Done { outcome, .. } = said else { panic!("{said:?}") };
    outcome
}

/// Waits for the question whether clips may go somewhere; its number and the place.
fn asked(app: &App) -> (u64, String) {
    app.until(|notice| match notice {
        FromHost::AskToSend { ask, to, .. } => Some((ask, to)),
        _ => None,
    })
}

/// One of a stranger, installed by the user.
#[test]
fn clips_go_to_the_folder_an_add_on_names_once_the_user_said_yes_to_it() {
    let place = Place::new("storage");
    let nas = place.paths.local_dir().join("nas");
    fs::create_dir_all(&nas).unwrap();
    theirs(&place, &nas);
    old_clip(&place, CLIP, include_str!("clip.json"), 5000);
    let (seams, pipe) = storages("folder");
    let first: Host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    app.switch("theirs", true);

    let (ask, to) = asked(&app);
    assert_eq!(to, nas.display().to_string());
    app.send(ToHost::Answer { ask, result: Err(Fault::default()) });
    // The next window asks nothing: the user said no.
    let states = |app: &App| app.state("theirs", |own| own.storage.is_some());
    states(&place.app(Who::App));
    assert_eq!(videos_in(&nas), Vec::<PathBuf>::new());

    // Off and on is a new start, and the user is asked again: in the newest window, and in the
    // other one when that is closed without an answer.
    let newest = place.app(Who::App);
    states(&newest);
    app.switch("theirs", false);
    app.switch("theirs", true);
    asked(&newest);
    drop(newest);
    let ask = asked(&app).0;
    app.answer(ask, encode(&true));
    // The new engine may have been up before this window was asked.
    app.stands("theirs", |own| own.storage.is_some());
    moves_clip(&pipe.replace("share", "theirs"), CLIP);
    assert_eq!(fs::read(&videos_in(&nas)[0]).unwrap(), vec![7; 5000]);
    drop(first);

    // The yes holds for the next start.
    let another = include_str!("clip.json").replace("0a1b2c3d", "1a1b2c3d");
    let another_id = CLIP ^ (0x10 << 120);
    old_clip(&place, another_id, &another, 4000);
    let (seams, pipe) = storages("again");
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    app.state("theirs", |own| own.storage.is_some());
    moves_clip(&pipe.replace("share", "theirs"), another_id);
    assert_eq!(videos_in(&nas).len(), 2);
}

/// Regression: a stranger's storage was asked about by the name it gave itself, and a timer of it
/// brought the question back as often as the user said no.
#[test]
fn a_strangers_storage_is_asked_about_by_its_host_and_after_a_no_only_by_a_click() {
    let place = Place::new("signed");
    let signed = Signed { account: "a".to_owned() };
    let content = Content::Storage(Box::new(Storage::new("Backspin Cloud", signed)));
    let (view, content) = (ViewId(ASKED), Blob(encode(&content)));
    let does = |ticket, op| FromAddon::Do { ticket: Ticket(ticket), op };
    let tell =
        Op::Tell { text: "looked".to_owned(), tone: Tone::Good, opens: None, asks_again: false };
    let by_itself = vec![does(1, Op::Storage(StorageOp::Check)), does(2, tell)];
    // Not whenever its storage does something else: no number may be used twice.
    let unless = format!(
        "(if (i32.eqz (call $names (i64.const {})))
           (then (return (call $nothing))))",
        i64::from_le_bytes(*b"Language")
    );
    let setup = may(
        &[
            Permission::Storage,
            Permission::SendClips,
            Permission::Internet("store.example".to_owned()),
        ],
        vec![
            Contribution::new("storage", Where::Storage, "Backspin Cloud"),
            Contribution::new("again", Where::Command, "Try again"),
        ],
    );
    let module = Module::new(setup.clone())
        .on("Show", "", vec![FromAddon::Shown { view, revision: 1, content }])
        .on("Changed", &unless, by_itself)
        .on("Run", "", vec![does(3, Op::Storage(StorageOp::TryAgain))])
        .made();
    write_package(&place.paths.user_packages_dir().join("cloudy"), "cloudy", &module, setup);
    let (seams, _pipe) = storages("signed");
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    app.switch("cloudy", true);

    let (ask, to) = asked(&app);
    assert_eq!(to, "store.example");
    app.send(ToHost::Answer { ask, result: Err(Fault::default()) });

    // Nobody clicks: the add-on looks because something changed.
    app.send(ToHost::Language("en".to_owned()));
    app.until(|notice| match notice {
        FromHost::AskToSend { .. } => panic!("the user said no"),
        FromHost::Ask { op: Op::Tell { .. }, .. } => Some(()),
        _ => None,
    });

    let (addon, contribution) = ("cloudy".to_owned(), "again".to_owned());
    app.send(ToHost::Run(Whose { addon, contribution, ..Whose::default() }));
    assert_eq!(asked(&app).1, "store.example");
}

/// Regression: a yes to a stranger's storage held for every host a later version of it asked for.
#[test]
fn a_yes_to_a_strangers_storage_ends_when_it_may_reach_another_host() {
    let place = Place::new("more-hosts");
    let version = |hosts: &[&str]| {
        let signed = Signed { account: "a".to_owned() };
        let content = Content::Storage(Box::new(Storage::new("Backspin Cloud", signed)));
        let (view, content) = (ViewId(ASKED), Blob(encode(&content)));
        let hosts = hosts.iter().map(|host| Permission::Internet((*host).to_owned()));
        let own = [Permission::Storage, Permission::SendClips];
        let permissions: Vec<_> = own.into_iter().chain(hosts).collect();
        let storage = Contribution::new("storage", Where::Storage, "Backspin Cloud");
        let setup = may(&permissions, vec![storage]);
        let shown = vec![FromAddon::Shown { view, revision: 1, content }];
        let module = Module::new(setup.clone()).on("Show", "", shown).made();
        write_package(&place.paths.user_packages_dir().join("cloudy"), "cloudy", &module, setup);
    };
    version(&["store.example"]);
    let (seams, _pipe) = storages("hosts-1");
    let host: Host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    app.switch("cloudy", true);
    let (ask, to) = asked(&app);
    assert_eq!(to, "store.example");
    app.answer(ask, encode(&true));
    app.state("cloudy", |own| own.storage.is_some());
    drop((app, host));

    version(&["store.example", "more.example"]);
    let (seams, _pipe) = storages("hosts-2");
    let _host: Host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    let to = app.until(|notice| match notice {
        FromHost::AskToSend { to, .. } => Some(to),
        // Its engine runs before the yes too, closed, so the welcome may name it; what waited for a
        // window is asked right after that.
        FromHost::Addons(own) => {
            assert!(own.iter().all(|own| own.storage.is_none()), "it goes on without a question");
            None
        }
        _ => None,
    });
    assert_eq!(to, "more.example, store.example");
}

/// What an add-on heard or saw may go along with the clips, so the question says it.
#[test]
fn the_question_says_whether_the_add_on_heard_or_saw_the_user() {
    for knows in [false, true] {
        let place = Place::new("knows");
        let nas = place.paths.local_dir().join("nas");
        fs::create_dir_all(&nas).unwrap();
        theirs(&place, &nas);
        if knows {
            let data = place.paths.addon_data_dir("theirs");
            fs::create_dir_all(&data).unwrap();
            fs::write(data.join("knows-user"), "").unwrap();
        }
        let name = if knows { "knows" } else { "knows-not" };
        let (seams, _pipe) = storages(name);
        let _host = place.host(Limits::default(), seams);
        let app = place.app(Who::App);

        app.switch("theirs", true);

        let told = app.until(|notice| match notice {
            FromHost::AskToSend { knows_user, .. } => Some(knows_user),
            _ => None,
        });
        assert_eq!(told, knows);
    }
}

/// The user sets up a storage of ours on its own page, so nothing asks whether clips may go there.
#[test]
fn a_storage_of_ours_goes_without_a_question() {
    let place = Place::new("ours");
    let nas = place.paths.local_dir().join("nas");
    fs::create_dir_all(&nas).unwrap();
    share(&place, "network-share", &nas);
    old_clip(&place, CLIP, include_str!("clip.json"), 5000);
    let (seams, pipe) = storages("ours");
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    app.switch("network-share", true);
    app.until(|notice| match notice {
        FromHost::AskToSend { to, .. } => panic!("it asks about {to}"),
        FromHost::Addons(addons) => addons.iter().any(|own| own.storage.is_some()).then_some(()),
        _ => None,
    });
    moves_clip(&pipe, CLIP);
    assert_eq!(videos_in(&nas).len(), 1);
}

/// It rests because an add-on it needs is off. The clips there still play, so its engine goes on.
#[test]
fn a_storage_that_rests_keeps_its_clips_within_reach() {
    let place = Place::new("storage-rests");
    let nas = place.paths.local_dir().join("nas");
    fs::create_dir_all(&nas).unwrap();
    let mut setup = one_storage();
    let [addon, from, why] = ["helper", "1", "to find the folder"].map(str::to_owned);
    setup.needs_addons = vec![Other { addon, from, why, ..Other::default() }];
    let module = Module::new(setup.clone()).on("Show", "", vec![to_folder(&nas)]).made();
    place.package("network-share", &module, Some(setup));
    place.package("helper", &Module::new(Setup::default()).made(), None);
    set_version(&place.programs.join(SHIPPED_FOLDER).join("helper"), "1.0.0");
    old_clip(&place, CLIP, include_str!("clip.json"), 5000);
    let (seams, pipe) = storages("storage-rests");
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    app.start("helper");
    app.start("network-share");
    app.state("network-share", |own| own.storage.is_some());
    moves_clip(&pipe, CLIP);

    app.switch("helper", false);
    let own = app.stands("network-share", |own| own.rests.is_some());
    assert!(own.is_on && own.storage.is_some(), "{own:?}");
    assert_eq!(done(&pipe, CHECK_COPY, CLIP), Outcome::Nothing);
}

/// The folder was set up with the program that did this before the host: its clips go on without a
/// word from the user.
#[test]
fn a_place_from_before_the_host_goes_on_without_a_question() {
    let place = Place::new("before");
    let nas = place.paths.local_dir().join("nas");
    fs::create_dir_all(&nas).unwrap();
    let old = serde_json::json!({ "place": { "folder": nas.display().to_string() } });
    let file = place.paths.addon_dir(&AddonId::new("share").unwrap()).join("settings.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, old.to_string()).unwrap();
    fs::write(place.paths.settings_file(), r#"{"addons":{"share":{"enabled":true}}}"#).unwrap();
    share(&place, "network-share", &nas);
    old_clip(&place, CLIP, include_str!("clip.json"), 5000);
    let (seams, pipe) = storages("before");
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    let own = app.state("network-share", |own| own.storage.is_some());
    assert!(own.is_on, "it was on before");
    moves_clip(&pipe, CLIP);
    assert_eq!(videos_in(&nas).len(), 1);
}

/// Two places were set up before the host, and what is known of one cannot be written at the first
/// start: the next one tries again. The program before it could go on all the while: its keys stay.
#[test]
fn an_old_place_that_was_not_taken_over_is_there_after_the_next_start() {
    let place = Place::new("again");
    let nas = place.paths.local_dir().join("nas");
    fs::create_dir_all(&nas).unwrap();
    let wrote = |name: &str, settings: serde_json::Value| {
        let folder = place.paths.addon_dir(&AddonId::new(name).unwrap());
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
    };
    wrote("share", serde_json::json!({ "place": { "folder": nas.display().to_string() } }));
    let kind = serde_json::json!({ "type": "s3", "endpoint": "s3.test", "bucket": "clips" });
    let target = serde_json::json!({ "id": "main", "name": "B2", "kind": kind });
    wrote("cloud-s3", serde_json::json!({ "targets": [target] }));
    let on = r#"{"addons":{"share":{"enabled":true},"cloud-s3":{"enabled":true}}}"#;
    fs::write(place.paths.settings_file(), on).unwrap();
    let (old, main) = (place.keys.before(), TargetId::new("main").unwrap());
    old.store(&main, &S3Keys::new("test-id".into(), "test-key".into()).unwrap()).unwrap();
    for id in ["network-share", "s3-storage"] {
        share(&place, id, &nas);
    }
    let saved = |id: &str, name: &str| {
        fs::read(place.paths.addon_data_dir(id).join("saved").join(file_name(name)))
            .map(|own| String::from_utf8_lossy(&own).into_owned())
            .unwrap_or_default()
    };
    let start = |name: &str| {
        let (seams, _pipe) = storages(name);
        let _host = place.host(Limits::default(), seams);
        for id in ["network-share", "s3-storage"] {
            assert!(place.app(Who::App).state(id, |_| true).is_on, "it was on before");
        }
        assert!(saved("network-share", "Share").contains("nas"));
        assert!(old.load(&main).unwrap().is_some(), "the program before it needs its keys");
    };
    // Nothing is written where a file lies in the folder's place.
    let in_the_way = place.paths.addon_data_dir("s3-storage");
    fs::create_dir_all(in_the_way.parent().unwrap()).unwrap();
    fs::write(&in_the_way, "").unwrap();
    start("again-first");
    fs::remove_file(&in_the_way).unwrap();
    start("again-second");
    assert!(saved("s3-storage", "Bucket").contains("clips"));
}

/// The page is open while its add-on is loaded again, and then a clip arrives.
#[test]
fn an_add_on_that_was_loaded_again_hears_how_its_storage_goes() {
    let place = Place::new("reload");
    let nas = place.paths.local_dir().join("nas");
    fs::create_dir_all(&nas).unwrap();
    let setup = || Setup {
        contributions: vec![
            Contribution::new("storage", Where::Storage, "NAS"),
            Contribution::new("page", Where::Page, "Page"),
        ],
        ..may(&[Permission::Storage, Permission::SendClips], Vec::new())
    };
    let number = |bytes: &[u8]| {
        let mut own = [0; 8];
        own[..bytes.len()].copy_from_slice(bytes);
        i64::from_le_bytes(own)
    };
    // Says so as soon as its storage has one clip.
    let (question, one) = (number(&encode(&Question::Storage)), number(b"stored\x01"));
    let unless = format!(
        "(if (i32.eqz (call $says (i64.const {question}) (i64.const {one})))
           (then (return (call $nothing))))"
    );
    let [what, text, detail] = ["stored", "One clip is there", ""].map(str::to_owned);
    let module = Module::new(setup()).on("Show", "", vec![to_folder(&nas)]).on(
        "Changed",
        &unless,
        vec![FromAddon::Failed { what, text, detail }],
    );
    place.package("network-share", &module.made(), Some(setup()));
    old_clip(&place, CLIP, include_str!("clip.json"), 5000);
    let (seams, pipe) = storages("reload");
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    app.switch("network-share", true);
    app.state("network-share", |own| own.storage.is_some());
    app.show(1, "network-share", "page", About::None);
    app.shown_raw(1);

    app.send(ToHost::Reload { addon: "network-share".to_owned() });
    app.shown_raw(1);
    moves_clip(&pipe, CLIP);

    let heard = app.until(|notice| match notice {
        FromHost::Failed { text, .. } => Some(text),
        _ => None,
    });
    assert_eq!(heard, "One clip is there");
}

/// The user removes an add-on that keeps clips elsewhere: its engine ends with it, and the one
/// they install after that has an engine of its own.
#[test]
fn a_removed_storage_ends_and_can_be_installed_again() {
    let place = Place::new("removed");
    let nas = place.paths.local_dir().join("nas");
    fs::create_dir_all(&nas).unwrap();
    let write = |folder: &Path| {
        let setup = one_storage();
        let module = Module::new(one_storage()).on("Show", "", vec![to_folder(&nas)]).made();
        write_package(folder, "theirs", &module, setup);
    };
    write(&place.paths.user_packages_dir().join("theirs"));
    let (seams, _pipe) = storages("removed");
    // Every engine holds one.
    let exporter = Arc::clone(&seams.storages.as_ref().unwrap().exporter);
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    app.state("theirs", |own| !own.is_on);
    let without = Arc::strong_count(&exporter);
    app.switch("theirs", true);
    let ask = asked(&app).0;
    app.answer(ask, encode(&true));
    app.state("theirs", |own| own.storage.is_some());
    assert!(Arc::strong_count(&exporter) > without);

    // The engine ends on a thread of its own. A window hears nothing of that, a tool of before hears
    // the list at every word.
    let tool = place.older_tool();
    // Its word and the app's come on two pipes: it has to be there first.
    tool.state("theirs", |_| true);
    app.send(ToHost::Remove { addon: "theirs".to_owned() });
    tool.until(|notice| match notice {
        FromHost::Addons(addons) if addons.is_empty() => {
            (Arc::strong_count(&exporter) == without).then_some(())
        }
        _ => None,
    });

    let from = place.paths.local_dir().join("theirs");
    write(&from);
    app.send(ToHost::Install { path: from.display().to_string(), agreed: None });
    app.state("theirs", |_| true);
    app.send(ToHost::Switch { addon: "theirs".to_owned(), is_on: true });
    let ask = asked(&app).0;
    app.answer(ask, encode(&true));
    app.state("theirs", |own| own.storage.is_some());
}

/// A clip goes from one place to another as the app moves it, and Backspin ends after every step.
/// At each moment the whole video lies somewhere, because the first copy goes only once the second
/// place says that it holds its own, and one that lost it says so.
#[test]
fn a_clip_moves_to_another_place_whole_whenever_backspin_ends() {
    let place = Place::new("move");
    let [first, second] = ["first", "second"].map(|name| place.paths.local_dir().join(name));
    for (id, folder) in [("network-share", &first), ("second-nas", &second)] {
        fs::create_dir_all(folder).unwrap();
        share(&place, id, folder);
    }
    old_clip(&place, CLIP, include_str!("clip.json"), 5000);
    let here = place.paths.clips_dir().to_owned();
    let is_whole = |folder: &Path| {
        let videos = videos_in(folder);
        videos.iter().any(|video| fs::read(video).unwrap() == vec![7; 5000])
    };
    let start = || {
        let (seams, from) = storages("move");
        let to = from.replace("share", "second-nas");
        let host: Host = place.host(Limits::default(), seams);
        (host, place.app(Who::App), from, to)
    };
    // One notice may name both, so one wait takes both.
    let ready = |app: &App| {
        let mut there = BTreeSet::new();
        app.until(|notice| {
            if let FromHost::Addons(addons) | FromHost::Welcome { addons, .. } = notice {
                let running = addons.into_iter().filter(|own| own.storage.is_some());
                there.extend(running.map(|own| own.package.id));
            }
            (there.len() == 2).then_some(())
        });
    };
    let step = |does: &dyn Fn(&str, &str)| {
        let (_host, app, from, to) = start();
        ready(&app);
        does(&from, &to);
        assert!([&here, &first, &second].into_iter().any(|own| is_whole(own)), "it is lost");
    };
    {
        let (_host, app, from, _) = start();
        for id in ["network-share", "second-nas"] {
            app.switch(id, true);
        }
        ready(&app);
        moves_clip(&from, CLIP);
        done(&from, REMOVE_FROM_PC, CLIP);
    }
    assert!(!is_whole(&here) && is_whole(&first), "it lies at the first place alone");

    step(&|from, _| _ = done(from, FETCH_VIDEO, CLIP));
    step(&|_, to| moves_clip(to, CLIP));
    fs::remove_file(&videos_in(&second)[0]).unwrap();
    step(&|_, to| assert_eq!(done(to, CHECK_COPY, CLIP), Outcome::NotThere));
    step(&|_, to| moves_clip(to, CLIP));
    step(&|_, to| assert_eq!(done(to, CHECK_COPY, CLIP), Outcome::Nothing));
    step(&|from, _| _ = done(from, DELETE_REMOTE, CLIP));
    step(&|_, to| _ = done(to, REMOVE_FROM_PC, CLIP));
    assert!(!is_whole(&here) && !is_whole(&first) && is_whole(&second), "it moved");
}

/// The app orders a move between two storages: it goes on without the app, and the host that comes after
/// one that ended in the middle goes on with it by itself. A window that comes hears how it stands.
#[test]
fn a_move_between_two_storages_goes_on_without_the_app_and_with_the_next_host() {
    let place = Place::new("carry");
    let [first, second] = ["first", "second"].map(|name| place.paths.local_dir().join(name));
    for (id, folder) in [("network-share", &first), ("second-nas", &second)] {
        fs::create_dir_all(folder).unwrap();
        share(&place, id, folder);
    }
    old_clip(&place, CLIP, include_str!("clip.json"), 5000);
    let (seams, pipe) = storages("carry");
    let mut host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    for id in ["network-share", "second-nas"] {
        app.switch(id, true);
        app.stands(id, |own| own.storage.is_some());
    }
    moves_clip(&pipe, CLIP);
    done(&pipe, REMOVE_FROM_PC, CLIP);
    assert_eq!((videos_in(&first).len(), videos_in(place.paths.clips_dir()).len()), (1, 0));

    let start = |from: &str, to: &str| {
        let to = MoveTo::Storage(to.to_owned());
        let way = MoveWay { from: from.to_owned(), to, deletes: true };
        ToHost::Move(MoveAsk::Start(way, vec![(ClipId(CLIP), 5000)]))
    };
    let ends = |app: &App| {
        app.until(|notice| match notice {
            FromHost::Moves(Some(own)) => (own.stand == MoveStand::Ended).then_some(*own),
            _ => None,
        })
    };
    app.send(start("share", "second-nas"));
    let state = ends(&app);
    let counted = (state.clips, state.done, state.done_bytes, state.failed);
    assert_eq!(counted, (1, 1, 5000, 0), "{:?}", state.why);
    assert_eq!((videos_in(&first).len(), videos_in(&second).len()), (0, 1));

    // Back again, and the host ends as soon as it took the order.
    app.send(start("second-nas", "share"));
    app.until(|notice| match notice {
        FromHost::Moves(Some(own)) => (own.way.from == "second-nas").then_some(()),
        _ => None,
    });
    drop((app, host));
    host = place.host(Limits::default(), storages("carry").0);
    let state = ends(&place.app(Who::App));
    assert_eq!((state.way.from.as_str(), state.done, state.failed), ("second-nas", 1, 0));
    assert_eq!((videos_in(&first).len(), videos_in(&second).len()), (1, 0));
    assert_eq!(fs::read(&videos_in(&first)[0]).unwrap(), vec![7; 5000]);
    drop(host);
}

/// Regression: what a move said of a storage named it as the add-on calls its place, which may be the
/// provider's name. Wherever else the user meets it, it has the title of its page, in their language.
#[test]
fn a_move_calls_a_storage_what_the_user_calls_it() {
    let place = Place::new("carry-name");
    let nas = place.paths.local_dir().join("nas");
    fs::create_dir_all(&nas).unwrap();
    let mut setup = one_storage();
    setup.contributions.push(Contribution::new("settings", Where::Settings, "Home storage"));
    let module = Module::new(setup.clone()).on("Show", "", vec![to_folder(&nas)]).made();
    place.package("network-share", &module, Some(setup));
    old_clip(&place, CLIP, include_str!("clip.json"), 5000);
    let (seams, pipe) = storages("carry-name");
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    app.switch("network-share", true);
    app.stands("network-share", |own| own.storage.is_some());
    moves_clip(&pipe, CLIP);

    let to = MoveTo::Folder(nas.display().to_string());
    let way = MoveWay { from: "share".to_owned(), to, deletes: true };
    app.send(ToHost::Move(MoveAsk::Start(way, vec![(ClipId(CLIP), 5000)])));
    let why = app.until(|notice| match notice {
        FromHost::Moves(Some(own)) => match own.stand {
            MoveStand::Holds(why) => Some(why),
            MoveStand::Ended => panic!("the clips of a storage went into its own folder"),
            MoveStand::Goes | MoveStand::Stopped => None,
        },
        _ => None,
    });
    assert!(why.contains("Home storage"), "{why}");
}

/// Puts an add-on there that keeps clips in `nas`.
fn share(place: &Place, id: &str, nas: &Path) {
    let module = Module::new(one_storage()).on("Show", "", vec![to_folder(nas)]).made();
    place.package(id, &module, Some(one_storage()));
}

/// The same of a stranger.
fn theirs(place: &Place, nas: &Path) {
    let module = Module::new(one_storage()).on("Show", "", vec![to_folder(nas)]).made();
    let folder = place.paths.user_packages_dir().join("theirs");
    write_package(&folder, "theirs", &module, one_storage());
}

fn one_storage() -> Setup {
    let storage = Contribution::new("storage", Where::Storage, "NAS");
    may(&[Permission::Storage, Permission::SendClips], vec![storage])
}

/// The answer that clips go to `nas`.
fn to_folder(nas: &Path) -> FromAddon {
    let folder = Folder { path: nas.display().to_string(), ..Folder::default() };
    let content = Content::Storage(Box::new(Storage::new("NAS", folder)));
    FromAddon::Shown { view: ViewId(ASKED), revision: 1, content: Blob(encode(&content)) }
}

/// A service that signs users in and answers a page, each request with the next prepared answer.
fn service(answers: &[(u16, &str)]) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let mut answers: VecDeque<(u16, String)> =
        answers.iter().map(|(status, body)| (*status, (*body).to_owned())).collect();
    let (seen, requests) = channel();
    std::thread::spawn(move || {
        while let Some((status, body)) = answers.pop_front() {
            let (stream, _) = listener.accept().unwrap();
            let asked = request(&stream);
            let length = body.len();
            write!(
                &stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n\
                 Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            )
            .unwrap();
            seen.send(asked).unwrap();
        }
    });
    (at, requests)
}

/// The first line of a request, its `Authorization` and its body.
fn request(stream: &TcpStream) -> String {
    let mut lines = BufReader::new(stream);
    let (mut said, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        lines.read_line(&mut line).unwrap();
        let line = line.trim_end();
        let lower = line.to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if said.is_empty() || lower.starts_with("authorization") {
            said.push_str(line);
            said.push('\n');
        }
        if let Some(own) = lower.strip_prefix("content-length:") {
            length = own.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    lines.read_exact(&mut body).unwrap();
    said + &String::from_utf8(body).unwrap()
}

/// The whole of a sign-in: the browser opens, comes back with a code, the host takes the tokens,
/// puts the one of the hour into a request that names the secret, renews it when it is refused,
/// and never gives the add-on anything of it.
#[test]
fn a_sign_in_in_the_browser_gives_requests_a_token_that_is_renewed() {
    let tokens = |access: &str, refresh: &str| {
        format!(
            r#"{{"access_token":"{access}","token_type":"bearer","expires_in":3600,"refresh_token":"{refresh}"}}"#
        )
    };
    let (first, second) = (tokens("access-1", "refresh-1"), tokens("access-2", "refresh-2"));
    let (at, requests) = service(&[(200, &first), (401, ""), (200, &second), (200, "{}")]);
    let service = SignIn {
        secret: "account".into(),
        page: format!("{at}/authorize"),
        tokens: format!("{at}/token"),
        ends: format!("{at}/revoke"),
        client: "backspin".into(),
        scope: "offline_access".into(),
        ..SignIn::default()
    };
    let ask = HttpRequest {
        method: "GET".into(),
        url: format!("{at}/account"),
        headers: vec![("Authorization".into(), "Bearer {account}".into())],
        secrets: vec!["account".into()],
        ..HttpRequest::default()
    };
    let does = |ticket, op| vec![FromAddon::Do { ticket: Ticket(ticket), op }];
    let setup = || {
        let command = Contribution::new("sign-in", Where::Command, "Sign in");
        may(&[Permission::Internet("127.0.0.1".into())], vec![command])
    };
    let module = Module::new(setup()).on("Run", "", does(1, Op::SignIn(service))).on(
        "Done",
        "",
        does(2, Op::Http(ask)),
    );
    let place = Place::new("sign-in");
    place.package("cloud", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("cloud", true);
    let (addon, contribution) = ("cloud".to_owned(), "sign-in".to_owned());
    app.send(ToHost::Run(Whose { addon, contribution, ..Whose::default() }));

    let (ask, address) = app.until(|notice| match notice {
        FromHost::Ask { ask, op: Op::Open(Target::Url(address)), .. } => Some((ask, address)),
        _ => None,
    });
    app.answer(ask, encode(&()));
    let of = |name: &str| {
        let own = address.split(['?', '&']).find_map(|own| own.strip_prefix(&format!("{name}=")));
        own.unwrap_or_else(|| panic!("{address} has no {name}")).to_owned()
    };
    assert_eq!((of("code_challenge_method"), of("client_id")), ("S256".into(), "backspin".into()));
    let back = of("redirect_uri").replace("%3A", ":").replace("%2F", "/");
    let port = back.split([':', '/']).nth(4).unwrap().to_owned();
    // Another page knocks first; then the browser comes back.
    let visit = |path: &str| {
        let mut browser = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        write!(browser, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut page = String::new();
        browser.read_to_string(&mut page).unwrap();
        page
    };
    assert!(visit("/callback?code=evil&state=guessed").starts_with("HTTP/1.1 404"));
    let page = visit(&format!("/callback?code=the-code&state={}", of("state")));
    assert!(page.contains("You are signed in"), "{page}");

    let next = || requests.recv().unwrap();
    let exchange = next();
    assert!(exchange.starts_with("POST /token") && exchange.contains("code=the-code"));
    assert!(exchange.contains("code_verifier="));
    assert!(next().contains("Bearer access-1"));
    let renewal = next();
    assert!(renewal.contains("grant_type=refresh_token") && renewal.contains("refresh-1"));
    let again = next();
    assert!(again.starts_with("GET /account") && again.contains("Bearer access-2"), "{again}");
}

/// What `node` or something in it does on `on`, where a setting or a button is called `name`.
fn action(node: &Node, name: &str, on: On) -> Option<u32> {
    let mut inside = node.children.iter().chain(&node.tools);
    match &node.kind {
        Kind::Setting { label } if label == name => inside.find_map(|own| own.action(on)),
        Kind::Button { label, .. } if label == name => node.action(on),
        _ => inside.find_map(|own| action(own, name, on)),
    }
}

/// The page of view 1 as the app would have it.
#[derive(Default)]
struct Page {
    revision: u64,
    node: Node,
}

impl Page {
    fn heard(&mut self, revision: u64, content: &[u8]) {
        self.revision = revision;
        // Nothing says "as before".
        if !content.is_empty() {
            let Content::View(node) = decode(content).unwrap() else { panic!("it is a page") };
            self.node = node;
        }
    }

    fn has(&self, part: &str) -> bool {
        format!("{:?}", self.node).contains(part)
    }

    /// Waits until something in it reads `part`.
    fn until(&mut self, app: &App, part: &str) {
        while !self.has(part) {
            let (revision, content) = app.until(|notice| match notice {
                FromHost::Shown { revision, content, .. } => Some((revision, content)),
                _ => None,
            });
            self.heard(revision, &content.0);
        }
    }

    fn does(&self, app: &App, (name, on): (&str, On), value: Value) {
        let action = action(&self.node, name, on).expect("the page has it");
        app.send(ToHost::Act {
            view: ViewId(1),
            revision: self.revision,
            action,
            value,
            cause: Cause::User,
        });
    }
}

/// The shipped add-on from its settings to its page: the user types a folder, saves it and moves a
/// clip; the page says how many are there. Nobody asks whether clips may go to a place the user
/// typed in themself.
#[test]
#[ignore = "needs the modules of addons/"]
fn the_network_share_works_from_its_settings_to_its_page() {
    let addons =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../addons");
    let module = addons.join("target/wasm32-wasip1/release/network_share.wasm");
    let place = Place::new("share");
    let nas = place.paths.local_dir().join("nas");
    fs::create_dir_all(&nas).unwrap();
    let package = place.package("network-share", &fs::read(module).unwrap(), None);
    old_clip(&place, CLIP, include_str!("clip.json"), 5000);
    let (seams, pipe) = storages("shipped");
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    app.switch("network-share", true);
    let at = package.setup.contributions.iter().find(|own| own.place == Where::Settings);
    app.show(1, "network-share", &at.expect("it has a page").id, About::None);

    let mut page = Page::default();
    page.until(&app, "Set up where clips go to start.");
    let folder = nas.display().to_string();
    page.does(&app, ("Folder", On::Change), Value::Text(folder.clone()));
    page.until(&app, &format!("{folder:?}"));
    page.does(&app, ("Save and test", On::Click), Value::None);
    // The page may say so before the host does, so one wait takes both.
    let mut name = None;
    app.until(|notice| {
        match notice {
            FromHost::Addons(addons) => {
                name = addons.into_iter().find_map(|own| own.storage).or(name.take());
            }
            FromHost::Shown { revision, content, .. } => page.heard(revision, &content.0),
            FromHost::AskToSend { to, .. } => panic!("the user is asked for {to}"),
            _ => {}
        }
        (page.has("Reachable and writable") && name.is_some()).then_some(())
    });
    assert_eq!(name.as_deref(), Some("share"));
    // It is loaded again under its open page, which goes on.
    app.send(ToHost::Reload { addon: "network-share".to_owned() });
    page = Page::default();
    page.until(&app, "Reachable and writable");
    moves_clip(&pipe, CLIP);
    assert_eq!(videos_in(&nas).len(), 1);
    page.until(&app, r#"value: Some("1"), label: "On the share""#);
}
