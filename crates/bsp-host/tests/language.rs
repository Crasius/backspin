//! A user who switches the language. The language is one per program, so these tests have a program to
//! themselves: beside others they would change what those read.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::link::{AddonState, FromHost, ToHost, Who};
use backspin_contract::op::{Fault, MediaOp};
use backspin_contract::package::Setup;
use backspin_contract::place::{Contribution, Place as ContractPlace};
use bsp_host::{Librarian, Library, MediaWork, Pictures, Seams, Work};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::packages::{PACKAGE_FILE, SHIPPED_FOLDER};
use bsp_wasm::Limits;
use support::module::{Module, page};
use support::{App, Place};

/// The one in `clip.json`.
const CLIP: u128 = 0x0a1b_2c3d_4e5f_4a6b_8c7d_9e0f_1a2b_3c4d;

/// Hands the host's library to the test.
struct Shelf(Sender<(Library, Librarian)>);

impl MediaWork for Shelf {
    fn begin(
        &mut self,
        _: (AppPaths, Arc<Catalogue>),
        library: Library,
        librarian: Librarian,
        _: Pictures,
    ) {
        self.0.send((library, librarian)).unwrap();
    }
    fn run(&self, _: MediaOp, _: &Work) -> Result<Blob, Fault> {
        Ok(Blob::default())
    }
    fn temp_file(&self, _: &str, _: &str) -> Option<(PathBuf, Vec<ClipId>)> {
        None
    }
    fn forget(&self, _: &str) {}
}

#[test]
fn add_ons_and_moments_are_called_as_the_user_reads_them() {
    let place = Place::new("language");
    let mut package = place.package("own", &Module::new(page()).made(), Some(page()));
    let german = [("name", "Eigenes"), ("contributions.page.title", "Seite")];
    let german = german.map(|(place, words)| (place.to_owned(), words.to_owned()));
    package.translations.insert("de".to_owned(), german.into());
    let file = place.programs.join(SHIPPED_FOLDER).join("own").join(PACKAGE_FILE);
    std::fs::write(file, serde_json::to_vec(&package).unwrap()).unwrap();
    let marker = r#""markers": [{"kind": "headshot", "at": 0, "source": "game_api",
        "confidence": 100}], "version": 5"#;
    place.clip(CLIP, &include_str!("clip.json").replace(r#""version": 8"#, marker), 1);
    let video = place.paths.clips_dir().join("cs2").join(format!("clip {CLIP}.mp4"));

    let (gives, shelf) = channel();
    let seams = Seams { media: Box::new(Shelf(gives)), ..Seams::default() };
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::App);
    let (library, librarian) = shelf.recv().unwrap();
    let title = |own: &AddonState| own.package.setup.contributions[0].title.clone();
    let moment = || {
        // The librarian works in order: what the switch asked of it is done when this returns.
        librarian.made(video.clone());
        library.get(ClipId(CLIP)).unwrap().clip.moments[0].label.clone()
    };

    app.state("own", |own| own.package.name == "own" && title(own) == "Page");
    assert_eq!(moment(), "Headshot");
    app.send(ToHost::Language("de".to_owned()));
    app.state("own", |own| own.package.name == "Eigenes" && title(own) == "Seite");
    assert_eq!(moment(), "Kopfschuss");
    // A language it does not have is read in English.
    app.send(ToHost::Language("pl".to_owned()));
    app.state("own", |own| own.package.name == "own" && title(own) == "Page");
    assert_eq!(moment(), "Headshot");
}

/// Regression: the add-ons stood by their translated names, so another language put the lines of the
/// tray in another order. What the user ordered and hid was nowhere but in the window.
#[test]
fn the_add_ons_stand_as_the_user_put_them_in_every_language_and_after_a_restart() {
    let place = Place::new("order");
    for (id, german) in [("alarm", "Wecker"), ("clock", "Uhr"), ("diary", "Kalender")] {
        let tray = Contribution::new("open", ContractPlace::Tray, "Open");
        let setup =
            Setup { contributions: vec![tray], enabled_by_default: true, ..Setup::default() };
        let mut package = place.package(id, &[], Some(setup));
        let german = ("name".to_owned(), german.to_owned());
        package.translations.insert("de".to_owned(), [german].into());
        let file = place.programs.join(SHIPPED_FOLDER).join(id).join(PACKAGE_FILE);
        std::fs::write(file, serde_json::to_vec(&package).unwrap()).unwrap();
    }
    let listed = |app: &App| {
        app.until(|notice| {
            let (FromHost::Welcome { addons, .. } | FromHost::Addons(addons)) = notice else {
                return None;
            };
            Some(addons.into_iter().map(|own| own.package.id).collect::<Vec<_>>())
        })
    };
    let host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    assert_eq!(listed(&app), ["alarm", "clock", "diary"]);
    app.send(ToHost::Language("de".to_owned()));
    assert_eq!(listed(&app), ["alarm", "clock", "diary"], "whatever they are called now");
    let order = ["diary", "gone", "clock"].map(str::to_owned).to_vec();
    app.send(ToHost::OrderAddons(order));
    assert_eq!(listed(&app), ["diary", "clock", "alarm"]);
    let (addon, piece) = ("clock".to_owned(), "open".to_owned());
    app.send(ToHost::HidePiece { addon, piece, is_hidden: true });
    app.stands("clock", |own| own.hidden == ["open"]);

    // The recorder reads it from the disk, with or without a host.
    let (on, _) = bsp_games::load_installed(&place.paths, &place.programs, None);
    let lines = on.iter().map(|own| (&*own.package.id, own.package.setup.contributions.len()));
    assert_eq!(lines.collect::<Vec<_>>(), [("diary", 1), ("clock", 0), ("alarm", 1)]);

    drop((app, host));
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    assert_eq!(listed(&app), ["diary", "clock", "alarm"]);
}
