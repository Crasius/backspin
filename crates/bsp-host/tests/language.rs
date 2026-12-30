//! A user who switches the language. The language is one per program, so this test has a program to
//! itself: beside others it would change what they read.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::link::{AddonState, ToHost, Who};
use backspin_contract::op::{Fault, MediaOp};
use bsp_host::{Librarian, Library, MediaWork, Pictures, Seams, Work};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::packages::{PACKAGE_FILE, SHIPPED_FOLDER};
use bsp_wasm::Limits;
use support::Place;
use support::module::{Module, page};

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
