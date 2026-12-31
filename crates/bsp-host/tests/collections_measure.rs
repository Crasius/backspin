//! The time of every collection's count over 10,000 clips, by the add-on in the host: the library
//! main's own measurement counted (`collections_counted_over_ten_thousand_clips`), from the word
//! that a clip changed to the rail with its new counts, first alone and then with the clips of the
//! line the wall shows; and how long a click on a line takes until they are there. Run it on the
//! release build, after
//! `cargo build --release --target wasm32-wasip1 -p organise` in `addons/`:
//!
//! ```text
//! cargo test --release -p bsp-host --test collections_measure -- --ignored --nocapture
//! ```

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]
#![expect(clippy::disallowed_methods, reason = "a measurement reads the real clock")]

mod support;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use backspin_contract::clip::ClipId;
use backspin_contract::encode;
use backspin_contract::link::{About, ToHost, Who};
use backspin_contract::message::ViewId;
use backspin_contract::place::Place as Where;
use bsp_host::Seams;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, ClipEntry};
use bsp_wasm::Limits;
use serde_json::{Value, json};
use support::Place;

const CLIPS: u64 = 10_000;
const COLLECTIONS: usize = 60;
const GAMES: [&str; 4] = ["cs2", "the-finals", "valorant", "kovaaks"];
const NOW: i64 = 1_794_000_000_000;

fn id(at: usize) -> String {
    format!("{:032x}", 0x100 + at)
}

/// 60 collections in a tree, 12 of them with a filter of three to five fields.
fn definitions() -> Value {
    let collection = |at: usize| {
        let (root, child) = (at / 6, at % 6);
        let name = if child == 0 { format!("Root {root}") } else { format!("Child {child}") };
        let mut own = json!({ "id": id(at), "name": name });
        if child > 0 {
            own["parent"] = json!(id(root * 6));
        }
        if at % 5 == 1 {
            let mut filter = json!({
                "games": [GAMES[at % GAMES.len()]],
                "events": [{ "kind": "kill", "at_least": 2 }],
                "created": { "last_days": 30 },
            });
            if at.is_multiple_of(2) {
                filter["tags"] = json!({ "any_of": ["clutch"] });
            }
            if at.is_multiple_of(3) {
                filter["title"] = json!("kill");
            }
            own["filter"] = filter;
        }
        own
    };
    let all: Vec<Value> = (0..COLLECTIONS).map(collection).collect();
    json!({ "version": 1, "collections": all })
}

/// A clip of the library; every third is in two collections by hand.
fn clip(at: u64) -> Value {
    let place = usize::try_from(at).unwrap();
    let mut own: Value = serde_json::from_str(include_str!("clip.json")).unwrap();
    own["id"] = json!(format!("{:032x}", u128::from(at) + 1));
    own["game"] = json!(GAMES[place % GAMES.len()]);
    own["created"] = json!(NOW - i64::try_from(at % 60).unwrap() * 86_400_000);
    own["tags"] = json!([if at.is_multiple_of(4) { "clutch" } else { "funny" }]);
    own["markers"] = json!([
        { "kind": "kill", "at": 10_000_000, "source": "game_api", "confidence": 100 },
        { "kind": "headshot", "at": 20_000_000, "source": "game_api", "confidence": 100 },
    ]);
    if at.is_multiple_of(3) {
        let first = place % COLLECTIONS;
        own["collections"] = json!([id(first), id((first + 7) % COLLECTIONS)]);
    }
    own
}

#[test]
#[ignore = "measure: the counts over 10,000 clips; run on the release build with --nocapture"]
fn collections_counted_over_ten_thousand_clips() {
    let place = Place::new("organise-measure");
    let addons =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../addons");
    let module = addons.join("target/wasm32-wasip1/release/organise.wasm");
    let package = place.package("organise", &std::fs::read(module).unwrap(), None);
    let config = place.paths.config_dir();
    std::fs::create_dir_all(config).unwrap();
    std::fs::write(config.join("collections.json"), definitions().to_string()).unwrap();
    for at in 0..CLIPS {
        place.clip(u128::from(at) + 1, &clip(at).to_string(), 10);
    }

    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("organise", true);
    let rail = package.setup.contributions.iter().find(|own| own.place == Where::Rail).unwrap();
    let began = Instant::now();
    app.show(1, "organise", &rail.id, About::None);
    let (_, first) = app.shown(1);
    println!("the first rail after {:.1?}, {} bytes", began.elapsed(), encode(&first).len());

    let library = Catalogue::of(&place.paths);
    let entries = library::scan(&library).entries;
    let say = |what: &str, mut took: Vec<Duration>| {
        took.sort();
        println!("{what}: median {:.1?}, all {took:.1?}", took[took.len() / 2]);
    };
    let changes = |entries: &[ClipEntry], tag: &str, views: &[u64]| {
        let changed = entries.iter().map(|entry| {
            let entry = library::update_sidecar(&library, entry, |own| own.tags = vec![tag.into()])
                .unwrap();
            let began = Instant::now();
            app.send(ToHost::ClipsChanged(vec![ClipId(entry.id.as_u128())]));
            app.shown_all(views);
            began.elapsed()
        });
        say(&format!("the rail after a change, views {views:?}"), changed.collect());
    };
    println!("{} clips, {COLLECTIONS} collections", entries.len());
    changes(&entries[..7], "ace", &[1]);
    let clicks = (2..9).map(|view| {
        let began = Instant::now();
        app.show(view, "organise", &rail.id, About::Shown(id(0)));
        app.shown_raw(view);
        let took = began.elapsed();
        app.send(ToHost::Hide(ViewId(view)));
        took
    });
    say("a click on a line", clicks.collect());
    app.show(9, "organise", &rail.id, About::Shown(id(0)));
    println!("the clips of a line: {} bytes", encode(&app.shown(9).1).len());
    changes(&entries[7..14], "ace", &[1, 9]);
}
