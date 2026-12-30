//! Backspin's own add-ons in a real host, from the click to what the app is told. The modules come
//! from `cargo build --release --target wasm32-wasip1` in `addons/`; without them there is nothing
//! to run, so these tests run when asked for.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod support;

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, FromHost, ToHost, Who, Whose};
use backspin_contract::op::{Fault, FaultKind, Op};
use backspin_contract::package::{Package, Permission, Wish};
use backspin_contract::place::{Content, Place as Where};
use backspin_contract::{decode, encode};
use bsp_host::Seams;
use bsp_wasm::{Engine, Limits};
use support::{App, Place};

/// A clip as the version 5 of its file has it, with a tag.
const OLD_CLIP: &str = include_str!("../../bsp-store/tests/fixtures/sidecar_v5.json");
const OLD: u128 = 0x0190_f3c2_a1b0_4c5e_9d7a_6b5c_4d3e_2f15;
/// The collections as Backspin 0.7 wrote them: one with a clip put in by hand, in it one with every
/// rule there was but for a title and a number of days, which [`OLD`] fits, and one with those two.
const COLLECTIONS: &str = include_str!("collections.json");
const BEST: &str = "0190f3c2a1b04c5e9d7a000000000001";
const CLIP: u128 = 0x0a1b_2c3d_4e5f_4a6b_8c7d_9e0f_1a2b_3c4d;

fn wasm(name: &str) -> Vec<u8> {
    let addons =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../addons");
    let file = addons.join("target/wasm32-wasip1/release").join(format!("{name}.wasm"));
    std::fs::read(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()))
}

fn id_at(package: &Package, place: &Where) -> String {
    let found = package.setup.contributions.iter().find(|own| own.place == *place);
    found.expect("it adds something there").id.clone()
}

fn ask(app: &App) -> (u64, Op) {
    app.until(|notice| match notice {
        FromHost::Ask { ask, op, .. } => Some((ask, op)),
        _ => None,
    })
}

/// The app's question before a clip goes to a new place, and how large the clip is.
fn asked_to_send(app: &App) -> (u64, u64) {
    app.until(|notice| match notice {
        FromHost::AskToSend { ask, bytes, .. } => Some((ask, bytes)),
        FromHost::Ask { op, .. } => panic!("asks something else: {op:?}"),
        _ => None,
    })
}

/// Takes one request and answers that it is fine; gives the request.
fn channel() -> (u16, JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let serving = thread::spawn(move || {
        let (mut line, _) = listener.accept().unwrap();
        let (mut asked, mut piece) = (Vec::new(), [0; 4096]);
        // A form ends with its border and two dashes.
        while !asked.ends_with(b"--\r\n") {
            let read = line.read(&mut piece).unwrap();
            asked.extend(&piece[..read]);
        }
        line.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").unwrap();
        asked
    });
    (port, serving)
}

#[test]
#[ignore = "needs the modules of addons/"]
fn a_clip_goes_to_a_channel_after_the_user_said_yes_and_its_card_says_so() {
    let place = Place::new("discord");
    let module = wasm("discord");
    // The channel of this test is on this PC.
    let mut setup = Engine::new().unwrap().setup_of(&module).unwrap();
    let permission = Permission::Internet("127.0.0.1".into());
    setup.permissions.push(Wish { permission, reason: "for the test".to_owned() });
    let package = place.package("discord", &module, Some(setup));
    place.clip(CLIP, include_str!("clip.json"), 5000);
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("discord", true);
    let (port, serving) = channel();

    let about = About::Clips(vec![ClipId(CLIP)]);
    app.show(1, "discord", &id_at(&package, &Where::Card), about.clone());
    let (_, content) = app.shown(1);
    assert!(matches!(content, Content::Cards(cards) if cards.is_empty()));

    let (addon, contribution) = ("discord".to_owned(), id_at(&package, &Where::ClipMenu));
    let run = ToHost::Run(Whose { addon: addon.clone(), contribution, about, ..Whose::default() });
    app.send(run.clone());
    // First the address, which goes to Windows' store and never to the add-on.
    let (secret, op) = ask(&app);
    assert!(matches!(op, Op::AskSecret { .. }), "{op:?}");
    let value = format!("http://127.0.0.1:{port}/api/webhooks/1/x");
    app.send(ToHost::SetSecrets { addon, values: vec![("webhook".to_owned(), value)] });
    app.answer(secret, encode(&()));
    let (may, _) = asked_to_send(&app);
    let (kind, text) = (FaultKind::Declined, "No".to_owned());
    app.send(ToHost::Answer { ask: may, result: Err(Fault { kind, text }) });

    // The user said no, so nothing is sent; the next time it knows the address, and the one
    // question is where the clip goes.
    app.send(run);
    let (may, bytes) = asked_to_send(&app);
    assert_eq!(bytes, 5000);
    app.answer(may, encode(&()));

    let asked = serving.join().unwrap();
    let text = String::from_utf8_lossy(&asked);
    assert!(text.starts_with("POST /api/webhooks/1/x HTTP/1.1"), "{text}");
    assert!(text.contains("Ace on Mirage") && asked.len() > 5000);
    let badge = app.until(|notice| match notice {
        FromHost::Shown { content, .. } => match decode(&content.0) {
            Ok(Content::Cards(mut cards)) => cards.pop()?.badges.pop(),
            _ => None,
        },
        _ => None,
    });
    assert!(badge.hint.starts_with("Sent to Discord on "), "{}", badge.hint);
    // What another add-on knows of the clip is still there, byte for byte.
    let file = place.paths.clips_dir().join("cs2").join(format!("clip {CLIP}.json"));
    let sidecar = std::fs::read_to_string(file).unwrap();
    assert!(sidecar.contains("gaF4AQ==") && sidecar.contains("discord/"), "{sidecar}");
    assert!(!sidecar.contains("webhooks"));
}

/// The library and the collections are files as the versions before wrote them, so this fails when
/// the add-on reads them otherwise.
#[test]
#[ignore = "needs the modules of addons/"]
fn collections_and_tags_from_before_there_were_add_ons_are_there_and_their_files_stay() {
    let place = Place::new("organise");
    let package = place.package("organise", &wasm("organise"), None);
    let earlier = place.paths.config_dir().join("collections.json");
    std::fs::create_dir_all(place.paths.config_dir()).unwrap();
    std::fs::write(&earlier, COLLECTIONS).unwrap();
    let mut own: serde_json::Value = serde_json::from_str(include_str!("clip.json")).unwrap();
    own["collections"] = serde_json::json!([BEST]);
    place.clip(CLIP, &own.to_string(), 10);
    place.clip(OLD, OLD_CLIP, 10);
    let folder = place.paths.clips_dir().join("cs2");
    let clips = [CLIP, OLD].map(|id| folder.join(format!("clip {id}.json")));
    let files = [vec![earlier], clips.to_vec()].concat();
    let read = || files.iter().map(|file| std::fs::read(file).unwrap()).collect::<Vec<_>>();
    let written = read();

    let rail = id_at(&package, &Where::Rail);
    for start in ["the first", "the second"] {
        let host = place.host(Limits::default(), Seams::default());
        let app = place.app(Who::App);
        app.switch("organise", true);
        app.show(1, "organise", &rail, About::None);
        let is_there = |notice| match notice {
            FromHost::Shown { content, .. } => match decode(&content.0) {
                Ok(Content::View(view)) => {
                    let words: Vec<String> = view.words().into_iter().map(str::to_owned).collect();
                    words.iter().any(|word| word == "Best").then_some(words)
                }
                _ => None,
            },
            FromHost::Resting(view) => panic!("the add-on behind {view:?} stopped"),
            _ => None,
        };
        let words = app.until(is_there);
        let line = |name: &str| {
            let mut at = words.iter().enumerate().filter(|(_, word)| *word == name);
            let (at, _) = at.next().unwrap_or_else(|| panic!("no {name} in {words:?}"));
            words[at + 1].clone()
        };
        let counts = ["Best", "By every rule", "By its title"].map(line);
        assert_eq!(counts, ["2", "1", "1"], "at {start} start");
        assert_eq!(words.iter().filter(|word| *word == "Best").count(), 1, "at {start} start");
        drop(app);
        drop(host);
    }
    assert!(read() == written, "the files from before are as they were");
}

/// An add-on has a small stack. The list of collections calls itself for each one in another, and
/// 27 of them once ended it.
#[test]
#[ignore = "needs the modules of addons/"]
fn forty_collections_in_each_other_are_all_in_the_list() {
    let place = Place::new("nested");
    let package = place.package("organise", &wasm("organise"), None);
    let id = |level: u32| format!("0190f3c2a1b04c5e9d7a{level:012x}");
    let collections: Vec<serde_json::Value> = (1..=40)
        .map(|level| {
            let parent = (level > 1).then(|| id(level - 1));
            let name = format!("Level {level}");
            serde_json::json!({ "id": id(level), "name": name, "parent": parent, "used": 1 })
        })
        .collect();
    let file = serde_json::json!({ "version": 1, "collections": collections });
    std::fs::create_dir_all(place.paths.config_dir()).unwrap();
    std::fs::write(place.paths.config_dir().join("collections.json"), file.to_string()).unwrap();

    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("organise", true);
    app.show(1, "organise", &id_at(&package, &Where::Rail), About::None);
    app.until(|notice| match notice {
        FromHost::Shown { content, .. } => match decode(&content.0) {
            Ok(Content::View(view)) => view.words().contains(&"Level 40").then_some(()),
            _ => None,
        },
        FromHost::Resting(view) => panic!("the add-on behind {view:?} stopped"),
        _ => None,
    });
}
