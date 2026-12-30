//! The user's own pictures over the clip: laid there, changed and taken away with their files; the look of a
//! clip used for all games and taken back; the way to the settings of a layer; a picture whose file is gone;
//! and the boards (rule ui, Acceptance).

use std::path::{Path, PathBuf};

use bsp_i18n::set_language;
use bsp_media::test_support::TempDir;
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::Place;
use bsp_model::clip::overlay::films::{Entry, Film, FilmId, Films, test_support};
use bsp_model::settings::OverlaySettings;
use bsp_model::time::TimeSpan;
use bsp_store::library::films::film_path;
use bsp_store::library::{ClipEntry, update_sidecar};
use egui::accesskit::Role;
use egui::{Key, Vec2, vec2};
use egui_kittest::kittest::Queryable;
use image::{Rgba, RgbaImage};
use ui_base::platform::PickedPicture;
use ui_editor::{EditorAction, Labels, Mode};
use ui_overlay::Part;
use ui_theme::test_support::shots;

use crate::fixture;
use crate::overlay::{CUSTOMIZE_KEYS, click, written};
use crate::overlays::KEYS;
use crate::rig::{BOARD, Rig, Setup};
use crate::shots::{self as boards, CAPTION, EVENTS};

const LOGO: FilmId = FilmId::from_u32(1);
const FRIEND: FilmId = FilmId::from_u32(2);
const RED: Rgba<u8> = Rgba([210, 40, 40, 255]);

/// The user picks a picture of theirs called `title` in the next picker.
fn pick(rig: &Rig, own: &TempDir, title: &str) {
    let file = own.join(&format!("{title}.png"));
    RgbaImage::from_pixel(64, 32, RED).save(&file).unwrap();
    rig.picks.borrow_mut().push_back(PickedPicture::Chosen(file));
}

/// Waits until the options of `title` are open and all pictures of the clip are there.
fn settle_options(rig: &mut Rig, title: &str) {
    rig.settle_tree(&format!("the options of {title}"), |harness| {
        let shown = harness.state().editor().films_shown();
        harness.query_by_role_and_label(Role::Heading, title).is_some() && shown > 0
    });
    // The page may still ease in.
    rig.rest();
}

/// The films of the clip's own look on the disk.
fn films(rig: &mut Rig) -> Vec<Film> {
    written(rig).sidecar.films().iter().cloned().collect()
}

/// Whether the picture `id` lies beside the clip.
fn is_beside(rig: &Rig, id: FilmId) -> bool {
    film_path(rig.clip_path(), id).is_file()
}

/// What the stage told the app last about the looks of the settings.
fn told(rig: &Rig) -> Option<OverlaySettings> {
    rig.shell().actions.iter().rev().find_map(|action| match action {
        EditorAction::OverlayDefaults(looks) => Some((**looks).clone()),
        _ => None,
    })
}

/// Scrolls the button `name` of the options into view and clicks it.
fn press(rig: &mut Rig, name: &str) {
    rig.harness.get_by_role_and_label(Role::Button, name).scroll_to_me();
    rig.rest();
    click(rig, Role::Button, name);
}

/// The whole way of a picture: a clip without any input takes one, which is picked at once; another file takes its
/// place; Remove takes it away. A file stays until the user leaves the clip.
#[test]
fn a_picture_is_laid_over_a_clip_changed_and_taken_away_with_its_file() {
    let own = TempDir::new("films-own-way");
    let mut rig = Rig::open("films-way", Labels::Off);
    assert_eq!(written(&mut rig).sidecar.overlay, None);
    assert!(rig.harness.query_by_label("Follows All games").is_none(), "no look to speak of");

    // Nothing picked, nothing changed.
    click(&mut rig, Role::Button, "Add: Picture");
    rig.rest();
    assert_eq!(written(&mut rig).sidecar.overlay, None);

    pick(&rig, &own, "Logo");
    click(&mut rig, Role::Button, "Add: Picture");
    settle_options(&mut rig, "Logo");
    let all = films(&mut rig);
    let [logo] = &all[..] else { panic!("one picture: {all:?}") };
    assert_eq!((logo.of.as_str(), logo.size, logo.on), ("beside/picture", [64, 32], true));
    assert!(is_beside(&rig, logo.id));

    pick(&rig, &own, "Team");
    press(&mut rig, "Change picture");
    settle_options(&mut rig, "Team");
    let all = films(&mut rig);
    let [team] = &all[..] else { panic!("still one: {all:?}") };
    assert_eq!((team.place, team.title.as_str()), (logo.place, "Team"), "where the other one was");
    assert!(is_beside(&rig, team.id) && team.id != logo.id, "a file of its own");
    assert!(is_beside(&rig, logo.id), "while the clip is open the other file stays");

    // Back in the list it has its line, and the switch keeps it off the picture.
    rig.press(Key::Escape);
    rig.rest();
    click(&mut rig, Role::Switch, "Team");
    assert_eq!(films(&mut rig).iter().map(|film| film.on).collect::<Vec<_>>(), [false]);

    click(&mut rig, Role::Button, "Edit Team");
    press(&mut rig, "Remove");
    assert!(rig.harness.query_by_label("Look of").is_none(), "its options close with it");
    assert!(films(&mut rig).is_empty() && is_beside(&rig, team.id));
    rig.editor().close();
    rig.settle("the files", |shell| !shell.editor().is_busy());
    assert!(!is_beside(&rig, team.id) && !is_beside(&rig, logo.id), "nobody needs them any more");
}

/// Each is a surface of the graphics card, so the way to a ninth is closed.
#[test]
fn no_more_than_eight_pictures_lie_over_a_clip() {
    let own = TempDir::new("films-own-most");
    let mut rig = Rig::new("films-most", BOARD, Setup::labels(Labels::Off));
    let library = fixture::library(rig.dir.path());
    for (count, opened) in [(8, false), (7, true)] {
        let mut films = Films::default();
        for id in 1..=count {
            films.add(test_support::picture(FilmId::from_u32(id), "Logo"));
        }
        let look = InputOverlay { films, ..InputOverlay::default() };
        let entry = update_sidecar(&library, &rig.entry, |own| own.overlay = Some(look.clone()));
        rig.open_entry(entry.unwrap());
        rig.rest();
        pick(&rig, &own, "One more");
        rig.reach(Role::Button, "Add: Picture");
        assert_eq!(rig.picks.borrow_mut().pop_front().is_none(), opened, "{count}");
    }
}

/// What is no picture says so where the user asked, and the next try takes the words away.
#[test]
fn a_file_that_is_no_picture_is_refused_beside_the_way_to_try_again() {
    let own = TempDir::new("films-own-refused");
    let words = own.join("words.png");
    std::fs::write(&words, "no picture").unwrap();
    let mut rig = Rig::open("films-refused", Labels::Off);
    rig.picks.borrow_mut().push_back(PickedPicture::Chosen(words));
    click(&mut rig, Role::Button, "Add: Picture");
    let none = "This file is no PNG or JPEG picture, or it is damaged.";
    rig.settle_on_label(none);
    assert_eq!(written(&mut rig).sidecar.overlay, None);
    pick(&rig, &own, "Logo");
    click(&mut rig, Role::Button, "Add: Picture");
    settle_options(&mut rig, "Logo");
    assert!(rig.harness.query_by_label(none).is_none());
}

/// Who set it up once in a clip does not do it again: the look of the clip, with its picture, becomes the one of
/// all games and the clip follows it. Undo brings both back.
#[test]
fn the_look_of_a_clip_is_used_for_all_games_and_undone() {
    let own = TempDir::new("films-own-share");
    let mut rig = Rig::open("films-share", Labels::Off);
    assert!(rig.harness.query_by_label("Use for…").is_none(), "the clip follows");
    pick(&rig, &own, "Logo");
    click(&mut rig, Role::Button, "Add: Picture");
    settle_options(&mut rig, "Logo");
    let look = written(&mut rig).sidecar.overlay.expect("its own");
    let id = look.films.ids().next().unwrap();
    rig.press(Key::Escape);
    rig.rest();

    click(&mut rig, Role::Button, "Use for…");
    click(&mut rig, Role::MenuItem, "All games");
    rig.settle_on_label("Follows All games");
    assert!(rig.harness.query_by_label_contains("own look").is_none(), "no game keeps one");
    let shelf = fixture::shelf(rig.dir.path());
    let settings = told(&rig).expect("the app is told");
    assert_eq!((settings.defaults, settings.games.len()), (look.clone(), 0));
    assert!(shelf.path(id).is_file(), "the picture is where every clip finds it");
    assert_eq!(written(&mut rig).sidecar.overlay, None, "the clip follows");
    assert_eq!(rig.shell().editor().films_shown(), 1);

    click(&mut rig, Role::Button, "Undo");
    assert!(rig.harness.query_by_label("Own look").is_some());
    assert_eq!(told(&rig), Some(OverlaySettings::default()));
    assert_eq!(written(&mut rig).sidecar.overlay, Some(look));

    // A game with a look of its own has the clip follow that one, so the clip keeps what it shows.
    let game = rig.entry.sidecar.game.clone();
    let mut settings = OverlaySettings::default();
    settings.set_for_game(&game, InputOverlay { on: true, ..InputOverlay::default() });
    rig.follow(&settings);
    rig.rest();
    click(&mut rig, Role::Button, "Use for…");
    click(&mut rig, Role::MenuItem, "All games");
    rig.settle_on_label("Undo");
    assert!(rig.harness.query_by_label("Used for All games").is_some());
    let keeps = "All games use this now. Counter-Strike 2 keeps its own look.";
    assert!(rig.harness.query_by_label(keeps).is_some());
    // The next change is one the Undo would lose.
    click(&mut rig, Role::Switch, "Logo");
    assert!(rig.harness.query_by_label("Undo").is_none());
    assert!(rig.harness.query_by_label(keeps).is_none());
    assert!(rig.harness.query_by_label("Use for…").is_some());
    assert!(rig.harness.query_by_label("Own look").is_some());
}

/// A clip that follows shows the picture of the settings, and from the first change on it has its own file of it.
#[test]
fn a_clip_that_follows_shows_the_picture_of_all_games_until_it_has_its_own_look() {
    let mut rig = Rig::new("films-follow", BOARD, Setup::labels(Labels::Off));
    let shelf = fixture::shelf(rig.dir.path());
    let picture = RgbaImage::from_pixel(64, 32, RED);
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    shelf.put(LOGO, png.get_ref()).unwrap();
    let mut settings = OverlaySettings::default();
    let films = test_support::picture_named(LOGO, "Logo");
    settings.set_for_all(InputOverlay { films, ..InputOverlay::default() });
    rig.follow(&settings);
    rig.open_entry(rig.entry.clone());
    rig.settle("the picture", |shell| shell.editor().films_shown() == 1);
    assert!(!is_beside(&rig, LOGO), "one file for all clips");

    click(&mut rig, Role::Switch, "Logo");
    assert_eq!(films_on(&mut rig), [("Logo".to_owned(), false)]);
    assert!(is_beside(&rig, LOGO), "its own from now on");
    assert!(shelf.path(LOGO).is_file() && told(&rig).is_none(), "the settings keep theirs");
}

fn films_on(rig: &mut Rig) -> Vec<(String, bool)> {
    films(rig).into_iter().map(|film| (film.title, film.on)).collect()
}

/// A picture whose file is gone keeps its line, which says so, and another file repairs it.
#[test]
fn a_picture_whose_file_is_gone_says_so_and_takes_another_one() {
    let own = TempDir::new("films-own-gone");
    let mut rig = Rig::new("films-gone", BOARD, Setup::labels(Labels::Off));
    let films = test_support::picture_named(LOGO, "Logo");
    let library = fixture::library(rig.dir.path());
    let entry = update_sidecar(&library, &rig.entry, |sidecar| {
        sidecar.overlay = Some(InputOverlay { films: films.clone(), ..InputOverlay::default() });
    });
    rig.open_entry(entry.unwrap());
    click(&mut rig, Role::Button, "Edit Logo");
    rig.settle_on_label("File missing");
    pick(&rig, &own, "New");
    press(&mut rig, "Change picture");
    settle_options(&mut rig, "New");
    assert!(rig.harness.query_by_label("File missing").is_none());
}

/// From the options of a layer to the settings of the look behind the clip, with that very layer and the time to
/// come back to; for the add-ons' layers as for a picture.
#[test]
fn every_layer_leads_to_the_settings_of_the_look_behind_the_clip() {
    let own = TempDir::new("films-own-settings");
    let mut rig = Rig::new("films-settings", BOARD, Setup::labels(Labels::Off));
    fixture::add_input(&rig.entry, 3, 7);
    rig.open_entry(rig.entry.clone());
    rig.settle("the input", |shell| shell.editor().overlay().is_some_and(|own| own.is_ready()));
    let clip = rig.entry.id;
    let asked = |rig: &Rig| {
        rig.shell().actions.iter().rev().find_map(|action| match action {
            EditorAction::OverlaySettings { clip, game, part, .. } => {
                Some((*clip, game.clone(), *part))
            }
            _ => None,
        })
    };
    click(&mut rig, Role::Button, CUSTOMIZE_KEYS);
    click(&mut rig, Role::Button, "Settings for All games");
    assert_eq!(asked(&rig), Some((clip, None, Part::of(KEYS))));
    let remove = |rig: &Rig| rig.harness.query_by_label("Remove input data").is_some();
    assert!(remove(&rig), "the keys are drawn from it");
    rig.press(Key::Escape);
    rig.rest();

    // Its game has a look of its own: the clip's would follow that one.
    let game = rig.entry.sidecar.game.clone();
    let mut settings = OverlaySettings::default();
    settings.set_for_game(&game, InputOverlay { on: true, ..InputOverlay::default() });
    rig.follow(&settings);
    pick(&rig, &own, "Logo");
    click(&mut rig, Role::Button, "Add: Picture");
    settle_options(&mut rig, "Logo");
    assert!(!remove(&rig), "a picture has nothing of it");
    let id = films(&mut rig)[0].id;
    click(&mut rig, Role::Button, "Settings for Counter-Strike 2");
    assert_eq!(asked(&rig), Some((clip, Some(game), Part::of_film(id))));

    // The way back picks the same layer.
    rig.press(Key::Escape);
    rig.rest();
    rig.editor().customize(Part::of(KEYS));
    rig.rest();
    assert!(rig.harness.query_by_role_and_label(Role::Heading, "Keys").is_some());
}

/// The boards' clip with the pictures `films` of the folder `BSP_SHOT_PICTURES`.
fn with_films(dir: &Path, films: &[Film]) -> ClipEntry {
    let mut entry = fixture::board_clip(dir, 21, None);
    let order = ["mouse-overlay/pad", "00000002", "keyboard-overlay/keys", "00000001"];
    let films_of = Films {
        all: films.iter().map(|film| Entry::Film(Box::new(film.clone()))).collect(),
        order: order.map(str::to_owned).to_vec(),
    };
    entry.sidecar.overlay = Some(InputOverlay { films: films_of, ..InputOverlay::default() });
    let folder = PathBuf::from(std::env::var("BSP_SHOT_PICTURES").unwrap());
    for (film, name) in films.iter().zip(["logo.png", "friend.png"]) {
        std::fs::copy(folder.join(name), film_path(&entry.video_path, film.id)).unwrap();
    }
    entry
}

fn logo() -> Film {
    let place = Place { x: 8_450, y: 1_250, height: 1_100 };
    Film { place, size: [640, 260], ..test_support::picture(LOGO, "Team logo") }
}

fn friend() -> Film {
    let place = Place { x: 1_900, y: 2_200, height: 2_700 };
    let shown = Some([TimeSpan::from_secs(12), TimeSpan::from_secs(34)]);
    Film { place, shown, round: 12, size: [960, 540], ..test_support::picture(FRIEND, "Teammate") }
}

/// The list and the options of a picture on a clip with input and one without, and a clip with nothing over it, in
/// the window `size`.
fn shoot(kind: &str, (tone, is_light): (&str, bool), size: Vec2) {
    let both = |dir: &Path| {
        let entry = with_films(dir, &[logo(), friend()]);
        fixture::add_input(&entry, 56, 7);
        entry
    };
    let one = |dir: &Path| with_films(dir, &[logo()]);
    let none = |dir: &Path| fixture::board_clip(dir, 21, None);
    let scenes = [("four", 2, &both as boards::EntryIn<'_>), ("one", 1, &one), ("none", 0, &none)];
    for (scene, all, entry) in scenes {
        let name = format!("films-{kind}-{scene}-{tone}");
        let (mut rig, _cold) =
            boards::board_in(&name, Mode::Viewer, (entry, Some(EVENTS)), (size, CAPTION, is_light));
        if scene == "four" {
            rig.settle("the input", |shell| {
                shell.editor().overlay().is_some_and(|own| own.is_ready())
            });
            rig.press(Key::T);
        }
        boards::to_the_boards_playhead(&mut rig);
        rig.settle("the pictures", |shell| shell.editor().films_shown() == all);
        rig.harness.run_steps(3);
        shots::save(&rig.harness, &name).unwrap();
        if scene == "four" && kind == "wide" {
            let mut settings = OverlaySettings::default();
            let game = rig.entry.sidecar.game.clone();
            settings.set_for_game(&game, InputOverlay { on: true, ..InputOverlay::default() });
            rig.follow(&settings);
            rig.rest();
            click(&mut rig, Role::Button, "Use for…");
            shots::save(&rig.harness, &format!("{name}-use-for")).unwrap();
            click(&mut rig, Role::MenuItem, "All games");
            rig.settle_on_label("Undo");
            rig.harness.remove_cursor();
            rig.harness.run_steps(3);
            shots::save(&rig.harness, &format!("{name}-used")).unwrap();
            click(&mut rig, Role::Button, "Undo");
        }
        for part in [LOGO, FRIEND].map(Part::of_film).into_iter().take(all) {
            rig.editor().customize(part);
            rig.harness.run_steps(4);
            let what = if part == Part::of_film(LOGO) { "logo" } else { "friend" };
            shots::save(&rig.harness, &format!("{name}-{what}")).unwrap();
        }
        if scene == "four" {
            rig.editor().customize(Part::of(KEYS));
            rig.harness.run_steps(4);
            shots::save(&rig.harness, &format!("{name}-keys")).unwrap();
            if kind == "wide" {
                rig.harness.get_by_label("Remove input data").scroll_to_me();
                rig.rest();
                shots::save(&rig.harness, &format!("{name}-keys-end")).unwrap();
            }
        }
    }
}

#[test]
#[ignore = "shots: run with --ignored, BSP_SHOTS and BSP_SHOT_PICTURES"]
fn the_boards_of_the_list_and_the_options() {
    for tone in [("dark", false), ("light", true)] {
        shoot("wide", tone, vec2(1440.0, 900.0));
    }
    let small = ui_theme::test_support::clip_audit::MINIMUM_WINDOW;
    shoot("small", ("dark", false), Vec2::from(small));
    let german = bsp_i18n::LANGUAGES.iter().find(|own| own.tag == "de").unwrap();
    set_language(german);
    shoot("german", ("dark", false), vec2(1440.0, 900.0));
}
