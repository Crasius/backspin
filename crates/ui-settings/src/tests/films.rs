//! Walkthroughs of the user's own pictures in the looks of the settings: one is laid over the clips of all games
//! and a game that follows shows it; the game's first change makes the whole list its own; a file goes once
//! neither a look nor an Undo has it; the page opened from a clip shows the part picked there and leads back.
//! The boards are saved with `BSP_SHOTS` and `BSP_SHOT_PICTURES` set.

use std::path::{Path, PathBuf};

use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::Place;
use bsp_model::clip::overlay::films::test_support::{picture, picture_named};
use bsp_model::clip::overlay::films::{Film, FilmId, Films};
use bsp_model::settings::{Settings, Theme};
use bsp_store::library::films::shelf::Shelf;
use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use image::{Rgba, RgbaImage};
use ui_base::platform::PickedPicture;
use ui_overlay::Part;
use ui_theme::test_support::shots;

use super::Settle as _;
use super::own::{cs2, open_tab, settings as with_cs2};
use super::{Scratch, State, choose, harness, press, saved, settle, writes_end};
use crate::ui::bind::overlay::head::{ALL_GAMES, OVERLAY_FOR, RESET_GAME};
use crate::ui::bind::overlay::{EDIT, PICTURE};
use crate::{Action, open_overlay};

const AREA: Vec2 = vec2(1440.0, 900.0);
const LOGO: FilmId = FilmId::from_u32(1);
const MOUSE: &str = "mouse-overlay/pad";

/// Draws frames until `done`, each after the jobs of the one before.
fn until(harness: &mut Harness<'_, State>, done: impl Fn(&Harness<'_, State>) -> bool) {
    loop {
        harness.step();
        if done(harness) {
            harness.run_settled();
            return;
        }
        writes_end(harness);
    }
}

fn has(harness: &Harness<'_, State>, role: Role, name: &str) -> bool {
    harness.query_by_role_and_label(role, name).is_some()
}

fn open_editor(harness: &mut Harness<'_, State>) {
    press(harness, Role::Button, EDIT.get());
    harness.run_settled();
    assert!(has(harness, Role::Image, PICTURE.get()), "the page");
}

/// Adds a picture of the user's called `title`, whose options open then.
fn add(harness: &mut Harness<'_, State>, scratch: &Scratch, title: &str) {
    let file = scratch.root().join(format!("{title}.png"));
    RgbaImage::from_pixel(64, 32, Rgba([210, 40, 40, 255])).save(&file).unwrap();
    let answers = &harness.state().pictures.answers;
    answers.borrow_mut().push_back(PickedPicture::Chosen(file));
    press(harness, Role::Button, "Add: Picture");
    until(harness, |harness| has(harness, Role::Heading, title));
}

/// The names of the pictures of a look.
fn titles(look: &InputOverlay) -> Vec<&str> {
    look.films.iter().map(|film| film.title.as_str()).collect()
}

/// Clicks the button `name` of the page, which moves for it.
fn click(harness: &mut Harness<'_, State>, name: &str) {
    press(harness, Role::Button, name);
    harness.run_settled();
}

/// Leaves the page and lets it do what is left to do.
fn leave(harness: &mut Harness<'_, State>) {
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(!has(harness, Role::Image, PICTURE.get()), "Escape leaves");
    settle(harness);
}

/// A picture for all games is there for a game that follows; the game's first change makes the list its own, and
/// Reset lets it follow again. The picture's one file stays as long as one of them has it.
#[test]
fn a_picture_lies_over_all_games_until_a_game_has_its_own_list() {
    let scratch = Scratch::new("films-games");
    let mut harness = harness(&scratch, with_cs2(), AREA);
    harness.run_settled();
    open_editor(&mut harness);
    add(&mut harness, &scratch, "Logo");
    settle(&mut harness);
    let looks = saved(&scratch).overlay;
    assert_eq!((titles(&looks.defaults), looks.games.len()), (vec!["Logo"], 0));
    let shelf = Shelf::of(&scratch.paths());
    let logo = looks.defaults.films.ids().next().unwrap();
    assert!(shelf.path(logo).is_file());

    choose(&mut harness, OVERLAY_FOR.get(), "Counter-Strike 2");
    harness.run_settled();
    assert!(has(&harness, Role::Button, "Edit Logo"), "the game follows");
    press(&mut harness, Role::Switch, "Logo");
    add(&mut harness, &scratch, "Team");
    settle(&mut harness);
    let looks = saved(&scratch).overlay;
    assert_eq!(titles(looks.for_game(&cs2())), ["Logo", "Team"]);
    assert!(!looks.for_game(&cs2()).films.get(logo).unwrap().on);
    assert_eq!(titles(&looks.defaults), ["Logo"], "all games stay as they were");

    choose(&mut harness, OVERLAY_FOR.get(), ALL_GAMES.get());
    harness.run_settled();
    assert!(has(&harness, Role::Label, "Counter-Strike 2 keeps its own look."));
    click(&mut harness, "Edit Logo");
    click(&mut harness, "Remove");
    settle(&mut harness);
    assert_eq!(titles(&saved(&scratch).overlay.defaults), [""; 0]);
    leave(&mut harness);
    assert!(shelf.path(logo).is_file(), "the game has it still");

    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    open_editor(&mut harness);
    press(&mut harness, Role::Button, RESET_GAME.get());
    leave(&mut harness);
    assert!(!saved(&scratch).overlay.game_has_own(&cs2()));
    let left = std::fs::read_dir(scratch.paths().look_pictures_dir()).unwrap().count();
    assert_eq!(left, 0, "nobody has them any more");
}

/// What the page's Undo or a clip that is open may bring back keeps its file.
#[test]
fn a_file_stays_while_an_undo_may_bring_its_picture_back() {
    let scratch = Scratch::new("films-undo");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    open_editor(&mut harness);
    add(&mut harness, &scratch, "Logo");
    press(&mut harness, Role::Button, "Remove");
    settle(&mut harness);
    let shelf = Shelf::of(&scratch.paths());
    assert!(!has(&harness, Role::Button, "Edit Logo"));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_settled();
    settle(&mut harness);
    let looks = saved(&scratch).overlay;
    let logo = looks.defaults.films.ids().next().expect("the Undo brought it back");
    assert!(shelf.path(logo).is_file());

    click(&mut harness, "Edit Logo");
    click(&mut harness, "Remove");
    harness.state_mut().is_clip_open = true;
    leave(&mut harness);
    assert!(shelf.path(logo).is_file(), "the open clip has an Undo too");
    harness.state_mut().is_clip_open = false;
    settle(&mut harness);
    writes_end(&harness);
    assert!(!shelf.path(logo).is_file());
}

/// The look of a game or of all games, opened from a layer of a clip: that layer is picked and the way back leads
/// to the clip, by its link as by Escape.
#[test]
fn the_page_opened_from_a_clip_shows_its_layer_and_leads_back() {
    let scratch = Scratch::new("films-from-a-clip");
    Shelf::of(&scratch.paths()).put(LOGO, b"no picture").unwrap();
    let mut settings = with_cs2();
    // Neither of the layers asked for is the topmost one, which the page picks by itself.
    let mut films = picture_named(LOGO, "Logo");
    films.add(picture(FilmId::from_u32(2), "Team"));
    settings.overlay.set_for_game(&cs2(), InputOverlay { films, ..InputOverlay::default() });
    let mut harness = harness(&scratch, settings, AREA);
    harness.run_settled();
    let went_back = |harness: &Harness<'_, State>| {
        harness.state().actions.iter().filter(|own| matches!(own, Action::BackToClip)).count()
    };
    let ways = [(Some(cs2()), Part::of_film(LOGO), "Logo"), (None, Part::of(MOUSE), "Mouse")];
    for (count, (game, part, title)) in (1..).zip(ways) {
        let which = open_overlay(harness.state_mut().page_mut(), game.clone(), part);
        harness.state_mut().which = which;
        until(&mut harness, |harness| has(harness, Role::Heading, title));
        assert_eq!(harness.state().page().view.overlay.game(), game.as_ref());
        assert_eq!(went_back(&harness), count - 1);
        if game.is_some() {
            press(&mut harness, Role::Link, "Back to Clip");
        } else {
            harness.key_press(Key::Escape);
        }
        harness.run_settled();
        assert_eq!(went_back(&harness), count);
        assert!(!has(&harness, Role::Image, PICTURE.get()));
    }
}

/// The user's pictures of the folder `BSP_SHOT_PICTURES` in a look.
fn of_the_boards(scratch: &Scratch) -> InputOverlay {
    let folder = PathBuf::from(std::env::var("BSP_SHOT_PICTURES").unwrap());
    let shelf = Shelf::of(&scratch.paths());
    let friend = FilmId::from_u32(2);
    let mut films = Films::default();
    let place = Place { x: 1_900, y: 2_200, height: 2_700 };
    let own = Film { place, round: 12, size: [960, 540], ..picture(friend, "Teammate") };
    let put = |id, name: &str| {
        shelf.put(id, &std::fs::read(Path::new(&folder).join(name)).unwrap()).unwrap();
    };
    put(friend, "friend.png");
    put(LOGO, "logo.png");
    films.add(own);
    let place = Place { x: 8_450, y: 1_250, height: 1_100 };
    films.add(Film { place, size: [640, 260], ..picture(LOGO, "Team logo") });
    InputOverlay { on: true, films, ..InputOverlay::default() }
}

/// What the owner looks at: all games with a picture's options, a game that follows, a game with its own list, the
/// page opened from a clip.
#[test]
#[ignore = "shots: run with --ignored, BSP_SHOTS and BSP_SHOT_PICTURES"]
fn the_boards_of_the_pictures_for_all_games_and_one() {
    let scratch = Scratch::new("films-boards");
    let mut settings = with_cs2();
    settings.overlay.set_for_all(of_the_boards(&scratch));
    let mut harness = harness(&scratch, settings, AREA);
    harness.run_settled();
    let shoot = |harness: &mut Harness<'_, State>, name: &str| {
        harness.remove_cursor();
        for (tone, theme) in [("light", Theme::Light), ("dark", Theme::Dark)] {
            ui_theme::theme::activate(&harness.ctx, theme);
            harness.run_settled();
            shots::save(harness, &format!("{name}-{tone}")).unwrap();
        }
    };
    open_editor(&mut harness);
    press(&mut harness, Role::Button, "Edit Team logo");
    writes_end(&harness);
    harness.run_settled();
    shoot(&mut harness, "layers-settings-all-games");
    choose(&mut harness, OVERLAY_FOR.get(), "Counter-Strike 2");
    shoot(&mut harness, "layers-settings-game-follows");
    press(&mut harness, Role::Switch, "Teammate");
    press(&mut harness, Role::Button, "Customize the keys overlay");
    settle(&mut harness);
    shoot(&mut harness, "layers-settings-game-own");
    choose(&mut harness, OVERLAY_FOR.get(), ALL_GAMES.get());
    shoot(&mut harness, "layers-settings-all-but-one");
    leave(&mut harness);
    let page = harness.state_mut().page_mut();
    let which = open_overlay(page, Some(cs2()), Part::of_film(LOGO));
    harness.state_mut().which = which;
    until(&mut harness, |harness| has(harness, Role::Heading, "Team logo"));
    shoot(&mut harness, "layers-settings-from-a-clip");
}
