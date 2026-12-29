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
use backspin_contract::link::{About, FromHost, ToHost, Who};
use backspin_contract::op::Op;
use backspin_contract::package::{Package, Permission, Wish};
use backspin_contract::place::{Content, Place as Where};
use backspin_contract::{decode, encode};
use bsp_host::Seams;
use bsp_model::clip::{ClipKind, Facet, FacetKind, PlaceKind};
use bsp_model::collection::filter::{DateRule, EventRule, SpanRule, TagRule};
use bsp_model::collection::{ClipFilter, Collections};
use bsp_model::game::GameId;
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_store::collections::{CollectionWrites, DiskWrites};
use bsp_wasm::{Engine, Limits};
use support::{App, Place};

/// A clip as the version 5 of its file has it, with a tag.
const OLD_CLIP: &str = include_str!("../../bsp-store/tests/fixtures/sidecar_v5.json");
const OLD: u128 = 0x0190_f3c2_a1b0_4c5e_9d7a_6b5c_4d3e_2f15;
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
    let run = ToHost::Run { addon: addon.clone(), contribution, about };
    app.send(run.clone());
    // First the address, which goes to Windows' store and never to the add-on.
    let (secret, op) = ask(&app);
    assert!(matches!(op, Op::SetSecret { value: None, .. }), "{op:?}");
    let value = format!("http://127.0.0.1:{port}/api/webhooks/1/x");
    app.send(ToHost::SetSecret { addon, name: "webhook".to_owned(), value });
    app.answer(secret, encode(&()));
    let (sure, op) = ask(&app);
    assert!(matches!(op, Op::Confirm { .. }), "{op:?}");
    app.answer(sure, encode(&false));

    // The user said no, so nothing is sent; asked again it knows the address.
    app.send(run);
    let (sure, op) = ask(&app);
    assert!(matches!(op, Op::Confirm { .. }), "{op:?}");
    app.answer(sure, encode(&true));
    let (may, bytes) = app.until(|notice| match notice {
        FromHost::AskToSend { ask, bytes, .. } => Some((ask, bytes)),
        _ => None,
    });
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

/// Every rule a collection can have but for its title and a number of days; [`OLD`] fits.
fn every_rule() -> ClipFilter {
    ClipFilter {
        games: vec![GameId::new("cs2")],
        events: vec![EventRule { kind: "kill".to_owned(), at_least: 2 }],
        tags: Some(TagRule::AllOf(vec!["mirage".to_owned()])),
        saved_as: vec![ClipKind::Auto],
        favourite: Some(false),
        facets: vec![Facet { kind: FacetKind::Map, value: "de_mirage".to_owned() }],
        created: Some(DateRule::Between {
            from: Some(WallTime::from_unix_millis(1_794_000_000_000)),
            until: Some(WallTime::from_unix_millis(1_794_001_000_000)),
        }),
        duration: Some(SpanRule {
            min: Some(TimeSpan::from_secs(30)),
            max: Some(TimeSpan::from_secs(31)),
        }),
        title: None,
        places: vec![PlaceKind::AlsoCopied],
    }
}

/// The library and the collections are written by the code that always wrote them, so this fails
/// when the add-on reads them otherwise.
#[test]
#[ignore = "needs the modules of addons/"]
fn collections_and_tags_from_before_there_were_add_ons_are_there_and_their_files_stay() {
    let place = Place::new("organise");
    let package = place.package("organise", &wasm("organise"), None);
    let clock =
        ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_794_000_000_000));
    let mut before = Collections::default();
    let best = before.create(&clock, "Best", None).unwrap();
    let ruled = before.create(&clock, "By every rule", Some(best)).unwrap();
    let titled = before.create(&clock, "By its title", None).unwrap();
    before.set_filter(ruled, Some(every_rule())).unwrap();
    let title = ClipFilter {
        title: Some("ace on".to_owned()),
        created: Some(DateRule::LastDays(36_500)),
        ..ClipFilter::default()
    };
    before.set_filter(titled, Some(title)).unwrap();
    before.mark_used(best, WallTime::from_unix_millis(5)).unwrap();
    DiskWrites::new(&place.paths).save_definitions(&before).unwrap();
    let mut own: serde_json::Value = serde_json::from_str(include_str!("clip.json")).unwrap();
    own["collections"] = serde_json::to_value([best]).unwrap();
    place.clip(CLIP, &own.to_string(), 10);
    place.clip(OLD, OLD_CLIP, 10);
    let folder = place.paths.clips_dir().join("cs2");
    let clips = [CLIP, OLD].map(|id| folder.join(format!("clip {id}.json")));
    let files = [vec![place.paths.collections_file()], clips.to_vec()].concat();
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
                    (words.iter().any(|word| word == "mirage")
                        && words.iter().any(|word| word == "Best"))
                    .then_some(words)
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
        let counts = ["Best", "By every rule", "By its title", "mirage"].map(line);
        assert_eq!(counts, ["2", "1", "1", "1"], "at {start} start");
        assert_eq!(words.iter().filter(|word| *word == "Best").count(), 1, "at {start} start");
        drop(app);
        drop(host);
    }
    assert!(read() == written, "the files from before are as they were");
}
