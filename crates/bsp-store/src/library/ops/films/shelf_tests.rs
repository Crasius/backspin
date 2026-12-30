//! What happens to the one file many clips show when a clip gets a look of its own, and the other way round.

use std::fs;

use bsp_model::clip::{ClipKind, Sidecar};

use super::*;
use crate::library::read_entry;
use crate::scratch::{Scratch, films, sidecar, write_clip};

const LOGO: FilmId = FilmId::from_u32(0xa);
const FRIEND: FilmId = FilmId::from_u32(0xb);

struct World {
    scratch: Scratch,
    library: std::sync::Arc<Catalogue>,
    shelf: Shelf,
    clip: ClipEntry,
    films: Films,
}

fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    let own =
        Sidecar { overlay: Some(films(&[LOGO, FRIEND])), ..sidecar(1, "cs2", ClipKind::Auto, 0) };
    let video = write_clip(&scratch.paths(), "a", &own, b"video");
    let clip = read_entry(&video).unwrap();
    let films = own.films().clone();
    let library = Catalogue::of(&scratch.paths());
    let shelf = Shelf::of(&scratch.paths());
    World { scratch, library, shelf, clip, films }
}

#[test]
fn a_clip_with_a_look_of_its_own_keeps_its_picture_when_the_settings_lose_it() {
    let World { scratch: _scratch, library, shelf, clip, films } = world("shelf-give");
    let beside = |id| film_path(&clip.video_path, id);
    shelf.put(LOGO, b"logo").unwrap();
    assert_eq!(shelf.film(&clip.video_path, LOGO), shelf.path(LOGO), "it follows the look");

    // The second one's file is missing, which stays a state.
    shelf.give(&library, &clip, &films).unwrap();
    assert_eq!(shelf.film(&clip.video_path, LOGO), beside(LOGO));
    assert!(!beside(FRIEND).exists());
    shelf.give(&library, &clip, &films).unwrap();

    shelf.remove([LOGO, FRIEND]);
    assert!(!shelf.path(LOGO).exists());
    assert_eq!(fs::read(beside(LOGO)).unwrap(), b"logo");
}

#[test]
fn the_look_of_a_clip_brings_its_pictures_to_the_settings_and_the_clip_may_go() {
    let World { scratch: _scratch, library, shelf, clip, films } = world("shelf-take");
    fs::write(film_path(&clip.video_path, LOGO), b"logo").unwrap();
    fs::write(film_path(&clip.video_path, FRIEND), b"friend").unwrap();
    shelf.put(FRIEND, b"is here").unwrap();
    shelf.take(&library, &clip, &films).unwrap();
    for id in [LOGO, FRIEND] {
        fs::remove_file(film_path(&clip.video_path, id)).unwrap();
    }
    assert_eq!(fs::read(shelf.film(&clip.video_path, LOGO)).unwrap(), b"logo");
    assert_eq!(fs::read(shelf.path(FRIEND)).unwrap(), b"is here", "nobody writes into one");

    // A clip that is gone has nothing to bring, and says so.
    fs::remove_file(&clip.video_path).unwrap();
    assert!(shelf.take(&library, &clip, &films).is_err());
}
