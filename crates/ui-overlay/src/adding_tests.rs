use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use backspin_contract::layer::{self, Layer, Spot};
use backspin_contract::place::{Contribution, Place as At};
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::films::test_support::picture;
use bsp_model::scratch::Folder;
use image::{Rgba, RgbaImage};

use super::*;
use crate::support::One;

const SCREEN: Vec2 = Vec2::new(1920.0, 1080.0);

type Files = Arc<Mutex<Vec<(FilmId, Vec<u8>)>>>;

/// A way with the files it kept and the looks they were kept for.
#[derive(Default)]
struct Bench {
    adding: Adding<&'static str>,
    files: Files,
    looks: RefCell<Vec<&'static str>>,
    next: u32,
    has_room: bool,
}

impl Bench {
    /// One frame of the page, with its worker done at its end.
    fn frame(&mut self) -> Option<Laid<&'static str>> {
        self.next += 1;
        let (id, has_room) = (FilmId::from_u32(self.next), self.has_room);
        let keep = |look: &&'static str| -> Keep {
            self.looks.borrow_mut().push(look);
            let files = Arc::clone(&self.files);
            Box::new(move |id, png| {
                if !has_room {
                    return Err(io::ErrorKind::StorageFull.into());
                }
                files.lock().unwrap().push((id, png.to_vec()));
                Ok(())
            })
        };
        self.adding.follow(|| id, keep, |job| job())
    }

    fn ask(&mut self, wants: Wants, answer: Option<PickedPicture>) {
        let (told, picker) = mpsc::channel();
        if let Some(answer) = answer {
            told.send(answer).unwrap();
        }
        self.adding.ask((wants, "mine"), picker);
    }

    fn said(&self, film: Option<FilmId>) -> Option<String> {
        self.adding.failure(film).map(Kept::said)
    }
}

/// What lets the user add pictures.
fn kind() -> Wants {
    let mut own = Contribution::new("picture", At::Overlay, "Picture");
    let spot = Spot { x: 8_000, y: 2_000, height: 3_000 };
    own.layer =
        Some(Box::new(Layer { spot, film: Some(layer::Film::Picture), ..Layer::default() }));
    let (addon, addon_name) = ("beside".to_owned(), "Pictures".to_owned());
    Wants::New(Rc::new(Added { addon, addon_name, stamp: 0, contribution: own }))
}

fn file(folder: &Folder, name: &str, [width, height]: [u32; 2]) -> PathBuf {
    let path = folder.join(name);
    RgbaImage::from_pixel(width, height, Rgba([1, 2, 3, 255])).save(&path).unwrap();
    path
}

/// A new picture stands where its add-on says and over all others, as large as the video has room for; another one
/// takes over all the user set, but for the shape.
#[test]
fn a_picked_picture_is_kept_and_then_lies_in_the_look_that_asked() {
    let folder = Folder::new("bsp-ui-overlay-adding");
    let mut bench = Bench { has_room: true, ..Bench::default() };
    let mut target = One(InputOverlay::default());
    target.0.films.add(picture(FilmId::from_u32(900), "Below"));

    bench.ask(kind(), Some(PickedPicture::Chosen(file(&folder, "Logo.png", [40, 20]))));
    assert!(bench.adding.is_busy() && bench.frame().is_none(), "a worker reads it");
    let laid = bench.frame().expect("it is kept");
    assert!(!bench.adding.is_busy());
    assert_eq!((laid.look, bench.looks.borrow().as_slice()), ("mine", &["mine"][..]));
    let id = laid.id();
    assert_eq!(bench.files.lock().unwrap().iter().map(|(id, _)| *id).collect::<Vec<_>>(), [id]);
    assert_eq!(laid.lay(&mut target, SCREEN), Some(Part::of_film(id)));
    let ids: Vec<FilmId> = target.0.films.ids().collect();
    assert_eq!(ids, [FilmId::from_u32(900), id]);
    let film = target.0.films.get_mut(id).unwrap();
    assert_eq!(
        (film.of.as_str(), film.title.as_str(), film.size),
        ("beside/picture", "Logo", [40, 20])
    );
    assert_eq!(film.place, Place { x: 8_000, y: 2_000, height: 3_000 });
    (film.round, film.on) = (30, false);

    // A banner twenty times as wide as high has no room at that height.
    let banner = file(&folder, "Banner.png", [400, 20]);
    bench.ask(Wants::Instead(id), Some(PickedPicture::Chosen(banner)));
    assert!(bench.frame().is_none());
    let laid = bench.frame().unwrap();
    let new = laid.id();
    assert_eq!(laid.lay(&mut target, SCREEN), Some(Part::of_film(new)));
    assert!(target.0.films.get(id).is_none() && new != id);
    let film = target.0.films.get(new).unwrap();
    assert_eq!(
        (film.round, film.on, film.title.as_str(), film.size),
        (30, false, "Banner", [400, 20])
    );
    assert_eq!(film.place.height, 889, "as wide as the video: {:?}", film.place);
    assert_eq!(film.place.x, 5_000, "and nowhere beside it");

    // The user took the old one away meanwhile.
    bench.ask(Wants::Instead(id), Some(PickedPicture::Chosen(file(&folder, "A.png", [2, 2]))));
    assert!(bench.frame().is_none());
    let before = target.0.clone();
    assert_eq!(bench.frame().unwrap().lay(&mut target, SCREEN), None);
    assert_eq!(target.0, before);
}

/// Whatever stops it is said to the one who asked, and nothing is laid.
#[test]
fn what_went_wrong_is_said_where_it_was_asked_for() {
    let folder = Folder::new("bsp-ui-overlay-adding-wrong");
    let mut bench = Bench::default();
    let own = FilmId::from_u32(900);
    let words = folder.join("words.png");
    std::fs::write(&words, "no picture").unwrap();
    let logo = file(&folder, "Logo.png", [4, 2]);
    let cases = [
        (
            Some(PickedPicture::Failed("no shell".to_owned())),
            "Windows did not open the file picker: no shell.",
        ),
        (None, "The file picker ended without an answer."),
        (
            Some(PickedPicture::Chosen(words)),
            "This file is no PNG or JPEG picture, or it is damaged.",
        ),
        (Some(PickedPicture::Chosen(logo)), "The picture could not be saved: "),
    ];
    for (answer, says) in cases {
        for wants in [kind(), Wants::Instead(own)] {
            let film = wants.film();
            bench.ask(wants, answer.clone());
            assert!(bench.said(film).is_none(), "the last one's words are gone");
            assert!(bench.frame().is_none() && bench.frame().is_none());
            let told = bench.said(film).expect(says);
            assert!(told.starts_with(says), "{told}");
            let other = if film.is_none() { Some(own) } else { None };
            assert!(bench.said(other).is_none() && !bench.adding.is_busy());
        }
    }
    bench.ask(kind(), Some(PickedPicture::Cancelled));
    assert!(bench.frame().is_none());
    assert!(!bench.adding.is_busy() && bench.said(None).is_none(), "they changed their mind");
    assert!(bench.files.lock().unwrap().is_empty());
}

/// Only a film the page saw goes, and only once.
#[test]
fn a_file_goes_when_no_look_names_its_film_any_more() {
    let films = |ids: &[u32]| {
        let mut all = Films::default();
        for id in ids {
            all.add(picture(FilmId::from_u32(*id), "Logo"));
        }
        all
    };
    let mut seen = Seen::default();
    seen.see(films(&[1, 2, 3]).ids());
    seen.see([FilmId::from_u32(4)]);
    assert_eq!(seen.gone([&films(&[1]), &films(&[3, 9])]), [2, 4].map(FilmId::from_u32));
    assert_eq!(seen.gone([&films(&[1, 3])]), [9].map(FilmId::from_u32));
    assert_eq!(seen.gone([&films(&[1, 3])]), []);
}
