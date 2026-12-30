//! An add-on that needs another one rests while that does not work, and goes on by itself
//! (`bsp_store::packages::needs`). One that only goes well with it hears whether it is there.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod support;

use std::collections::BTreeMap;
use std::path::PathBuf;

use backspin_contract::link::{About, AddonState, Condition, FromHost, ToHost, Who};
use backspin_contract::message::{FromAddon, ViewId};
use backspin_contract::op::Question;
use backspin_contract::package::{Lack, Other, Setup};
use backspin_contract::place::Content;
use backspin_contract::{Blob, encode};
use bsp_host::Seams;
use bsp_store::packages::SHIPPED_FOLDER;
use bsp_wasm::Limits;
use support::module::{ASKED, Module, page, showing};
use support::{Place, assert_runs, set_version};

/// From 1.2 on.
fn other(addon: &str) -> Vec<Other> {
    let [addon, from, why] = [addon, "1.2", "to show notes"].map(str::to_owned);
    vec![Other { addon, from, why, ..Other::default() }]
}

/// Puts an add-on there that shows a letter; its folder.
fn put(place: &Place, id: &str, version: &str, needs: Vec<Other>) -> PathBuf {
    let setup = Setup { needs_addons: needs, ..page() };
    place.package(id, &showing(1, ""), Some(setup));
    let folder = place.programs.join(SHIPPED_FOLDER).join(id);
    set_version(&folder, version);
    folder
}

/// What it reads as the reason why it rests.
fn why(own: &AddonState) -> &str {
    let Condition::Cannot(why) = &own.condition else { return "" };
    assert!(own.is_on && own.rests.is_some());
    why
}

#[test]
fn an_add_on_rests_with_what_it_needs_and_goes_on_with_it() {
    let place = Place::new("needs");
    put(&place, "coach", "1.0.0", other("notes"));
    put(&place, "notes", "1.2.0", other("league"));
    let league = put(&place, "league", "1.2.0", Vec::new());
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("notes", true);
    assert_eq!(why(&app.stands("notes", |_| true)), "Rests: it needs league, which is off");
    app.start("league");
    app.stands("notes", |own| own.rests.is_none());
    let none = app.stands("notes", |_| true).settings;
    let values = Blob(encode(&BTreeMap::from([("speed", 3)])));
    app.send(ToHost::SaveSettings { addon: "notes".to_owned(), game: None, values });
    let kept = app.state("notes", |own| own.settings != none).settings;
    app.show(1, "notes", "page", About::None);
    app.shown(1);
    app.start("coach");

    app.switch("league", false);
    let coach = app.stands("coach", |own| own.rests.is_some());
    assert_eq!(why(&coach), "Rests: notes needs league, which is off");
    let notes = app.stands("notes", |own| own.rests.is_some());
    assert_eq!((notes.memory, &notes.settings), (0, &kept), "it does not run");

    app.switch("league", true);
    // The page the user has open comes back without a click.
    app.shown(1);
    assert_runs(&app.stands("coach", |own| own.rests.is_none()));

    set_version(&league, "2.0.0");
    app.send(ToHost::Reload { addon: "league".to_owned() });
    let notes = app.state("notes", |own| own.rests.is_some());
    assert_eq!(why(&notes), "Rests: it was made for league 1.2. You have 2.0.0");
    app.send(ToHost::Remove { addon: "league".to_owned() });
    let is_gone = |own: &AddonState| {
        own.rests.as_ref().is_some_and(|own| matches!(own.lack, Lack::Missing(_)))
    };
    app.state("notes", is_gone);

    let from = place.paths.local_dir().join("from");
    support::write_package(&from, "league", &showing(1, ""), page());
    set_version(&from, "1.3.0");
    app.send(ToHost::Install { path: from.display().to_string(), agreed: Vec::new() });
    app.state("league", |own| own.package.version == "1.3.0");
    app.switch("league", true);
    app.shown(1);
    assert_eq!(app.stands("notes", |own| own.rests.is_none()).settings, kept);
}

/// One module says so when the other add-on is there, one when it is not; both only when that changes.
#[test]
fn an_add_on_hears_whether_the_one_it_goes_well_with_is_there() {
    let place = Place::new("goes-with");
    let number = |bytes: &[u8]| i64::from_le_bytes(bytes.try_into().unwrap());
    let question = number(&encode(&Question::Has("ab".to_owned())));
    let says = |is_there: u8, text: &str| {
        // The answer, and what is left behind it of the message it lies over: `Changed`.
        let answer = number(&[0x81, 0xA3, b'H', b'a', b's', is_there, b'g', 0]);
        let unless = format!(
            "(if (i32.eqz (call $says (i64.const {question}) (i64.const {answer})))
               (then (return (call $nothing))))"
        );
        let content = Blob(encode(&Content::Nothing));
        let shown = FromAddon::Shown { view: ViewId(ASKED), revision: 1, content };
        let [what, text, detail] = ["has", text, ""].map(str::to_owned);
        Module::new(Setup { goes_with: other("ab"), ..page() })
            .on("Show", "", vec![shown])
            .on("Changed", &unless, vec![FromAddon::Failed { what, text, detail }])
            .made()
    };
    place.package("sees", &says(0xC3, "there"), None);
    place.package("misses", &says(0xC2, "missing"), None);
    let ab = put(&place, "ab", "1.1.0", Vec::new());
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    for (view, id) in [(1, "sees"), (2, "misses")] {
        app.start(id);
        app.show(view, id, "page", About::None);
        app.shown(view);
    }
    let hears = |message: ToHost| {
        app.send(message);
        app.until(|notice| match notice {
            FromHost::Failed { text, .. } => Some(text),
            _ => None,
        })
    };
    let addon = || "ab".to_owned();
    assert_eq!(hears(ToHost::Switch { addon: addon(), is_on: true }), "missing", "it is too old");
    set_version(&ab, "1.2.0");
    assert_eq!(hears(ToHost::Reload { addon: addon() }), "there");
    assert_eq!(hears(ToHost::Switch { addon: addon(), is_on: false }), "missing");
}
