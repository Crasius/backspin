//! Walkthrough of a game's picture where Steam has none: League of Legends, which Steam does not
//! sell, shows the art its crate ships, also when the app knows its program file (the icon's place
//! after it: `ui::art`'s tests); the user's own picture replaces the built-in art on the tile and
//! the banner, wins over Steam's picture too (Counter-Strike 2), and removing it brings back what
//! showed before. A file that is no picture is refused into the activity log. Over the built-in
//! art, and only over it, the banner's info sign carries the art's credit
//! (`ui::game::picture::credit`). With `BSP_SHOTS` set the gallery and League's page are shot with
//! the built-in art and with the own picture.

use std::path::{Path, PathBuf};

use bsp_model::game::GameId;
use bsp_model::settings::Settings;
use bsp_model::time::TimeSpan;
use bsp_store::game_picture;
use bsp_store::library::picture::{self, Moment, Stamp};
use egui::accesskit::Role;
use egui::{Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_base::platform::PickedPicture;

use super::Settle as _;
use super::{Scratch, State, harness, press, rect_of, show_page};
use crate::{GamePicture, Level, Page};

const AREA: Vec2 = vec2(1212.0, 900.0);
const LEAGUE: &str = "League of Legends";

fn league() -> GameId {
    GameId::new("league-of-legends")
}

fn cs2() -> GameId {
    GameId::new("cs2")
}

/// A JPEG of `width` by `height` in one colour at `file`.
fn jpeg(file: &Path, (width, height): (u32, u32), rgb: [u8; 3]) {
    let pixels: Vec<u8> = (0..width * height).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect();
    let moment = Moment { at: TimeSpan::ZERO, earliest: TimeSpan::ZERO };
    let bytes = picture::encode(width, height, &pixels, Stamp { moment, video_bytes: 0 }).unwrap();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

/// Windows' own Notepad: a program file with an icon on every Windows.
fn notepad() -> PathBuf {
    let windows =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    windows.join("System32").join("notepad.exe")
}

fn tile_picture(harness: &Harness<'_, State>, game: &GameId) -> Option<GamePicture> {
    harness.state().page().game_picture(game)
}

fn banner_picture(harness: &Harness<'_, State>, game: &GameId) -> Option<GamePicture> {
    harness.state().page().banner_picture(game)
}

fn has_button(harness: &Harness<'_, State>, label: &str) -> bool {
    harness.query_by_role_and_label(Role::Button, label).is_some()
}

/// The description of the banner's credit sign of `name`'s game, which its tooltip shows; `None`
/// without the sign.
fn credit(harness: &Harness<'_, State>, name: &str) -> Option<String> {
    let label = format!("Art credit of {name}");
    let sign = harness.query_by_role_and_label(Role::Image, &label)?;
    let node = egui_kittest::kittest::NodeT::accesskit_node(&sign);
    Some(node.description().unwrap_or_default())
}

fn open_game(harness: &mut Harness<'_, State>, name: &str) {
    let tile = harness
        .query_all_by_role(Role::Button)
        .find(|node| {
            let label = egui_kittest::kittest::NodeT::accesskit_node(node).label();
            label.is_some_and(|label| label.starts_with(&format!("{name}, ")))
        })
        .unwrap_or_else(|| panic!("a tile for {name}"));
    tile.click();
    harness.run_settled();
}

fn back_to_games(harness: &mut Harness<'_, State>) {
    press(harness, Role::Link, "Back to Games");
    harness.run_settled();
}

/// Chooses `file` in the picture picker of the game page that shows, as `words` names it.
fn choose(harness: &mut Harness<'_, State>, words: &str, file: &Path) {
    let chosen = PickedPicture::Chosen(file.to_path_buf());
    harness.state().pictures.answers.borrow_mut().push_back(chosen);
    press(harness, Role::Button, words);
    harness.run_settled();
}

/// The picture chip named `label` sits in the top right corner of League's banner, clear of its
/// name and above the pill's switch, not on the middle line beside the pill (`ui::game::picture`).
fn corner_chips(harness: &Harness<'_, State>, label: &str) {
    let chip = rect_of(harness, Role::Button, label);
    let banner = rect_of(harness, Role::Image, &format!("{LEAGUE}'s banner"));
    let name = rect_of(harness, Role::Heading, LEAGUE);
    let switch = rect_of(harness, Role::Switch, "Auto clips in this game");
    assert!(banner.contains_rect(chip), "{label} {chip:?} inside the banner {banner:?}");
    assert!(chip.top() - banner.top() <= 12.0, "{label} at the top: {chip:?} in {banner:?}");
    assert!(banner.right() - chip.right() <= 25.0 + 24.0 + 8.0, "{label} at the right: {chip:?}");
    assert!(!chip.intersects(name), "{label} {chip:?} clear of the name {name:?}");
    assert!(chip.bottom() < switch.top(), "{label} {chip:?} above the switch {switch:?}");
}

/// The credit sign stands in the row of the chip named `label`, just before it, in its size and
/// clear of the name (`ui::game::picture::credit`: one row for the picture).
fn credit_in_chip_row(harness: &Harness<'_, State>, label: &str) {
    let chip = rect_of(harness, Role::Button, label);
    let sign = rect_of(harness, Role::Image, &format!("Art credit of {LEAGUE}"));
    let name = rect_of(harness, Role::Heading, LEAGUE);
    assert!((sign.top() - chip.top()).abs() < 0.5, "one row: {sign:?} {chip:?}");
    assert!((sign.size() - chip.size()).length() < 0.5, "one size: {sign:?} {chip:?}");
    let gap = chip.left() - sign.right();
    assert!(gap > 0.0 && gap <= 8.0, "just before the chip: gap {gap}");
    assert!(!sign.intersects(name), "clear of the name: {sign:?} {name:?}");
}

fn shot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    let picture = ui_theme::test_support::shots::save(harness, name);
    assert!(picture.is_ok(), "{name}: {picture:?}");
}

#[test]
fn a_games_own_picture_wins_on_tile_and_banner_and_removing_it_falls_back() {
    let scratch = Scratch::new("game-pictures");
    let paths = scratch.paths();
    // Steam's header and hero of Counter-Strike 2 (app 730), and League's program file.
    let steam = scratch.root().join("steam");
    let cache = steam.join("appcache").join("librarycache").join("730");
    jpeg(&cache.join("header.jpg"), (460, 215), [200, 120, 30]);
    jpeg(&cache.join("library_hero.jpg"), (1920, 620), [200, 120, 30]);
    game_picture::remember_program(&paths, &league(), &notepad()).unwrap();
    let own = scratch.root().join("chosen").join("league.jpg");
    jpeg(&own, (1600, 900), [40, 90, 200]);
    let mut settings = Settings::default();
    settings.integrations.installed.insert(cs2());
    let mut harness = harness(&scratch, Settings::default(), AREA);
    // The page is made anew on the next frame, on the Steam folder and these settings.
    let state = harness.state_mut();
    (state.steam, state.start, state.page) = (Some(steam), Some(settings), None);
    harness.run_settled();
    show_page(&mut harness, Page::Games);
    harness.run_settled();

    // (d) Built-in art where Steam has nothing, over the known program file's icon; Steam's
    // picture over the built-in art.
    let built_in = Some(GamePicture::BuiltIn);
    assert_eq!(tile_picture(&harness, &league()), built_in, "League's built-in art");
    assert_eq!(tile_picture(&harness, &cs2()), Some(GamePicture::Steam), "CS2's header");
    shot(&mut harness, "game-pictures-builtin-gallery");
    open_game(&mut harness, LEAGUE);
    assert_eq!(banner_picture(&harness, &league()), built_in);
    assert!(has_button(&harness, "Choose picture of League of Legends"));
    assert!(!has_button(&harness, "Remove picture of League of Legends"), "nothing to remove");
    corner_chips(&harness, "Choose picture of League of Legends");
    credit_in_chip_row(&harness, "Choose picture of League of Legends");
    let riot = credit(&harness, LEAGUE).unwrap_or_default();
    assert!(riot.contains("\"Legal Jibber Jabber\" policy"), "Riot's notice: {riot}");
    assert!(riot.ends_with("does not endorse or sponsor this project."), "{riot}");
    shot(&mut harness, "game-pictures-builtin-league");

    // (a) The own picture on the banner and, back on the gallery, on the tile.
    choose(&mut harness, "Choose picture of League of Legends", &own);
    assert_eq!(banner_picture(&harness, &league()), Some(GamePicture::Own), "the own picture");
    assert!(has_button(&harness, "Change picture of League of Legends"));
    assert!(has_button(&harness, "Remove picture of League of Legends"));
    corner_chips(&harness, "Remove picture of League of Legends");
    assert_eq!(credit(&harness, LEAGUE), None, "no credit over the own picture");
    let stored = paths.game_picture_file(&league());
    assert!(stored.is_file(), "kept in the config folder: {}", stored.display());
    std::fs::remove_file(&own).unwrap();
    shot(&mut harness, "game-pictures-own-league");
    back_to_games(&mut harness);
    assert_eq!(tile_picture(&harness, &league()), Some(GamePicture::Own), "on the tile too");
    shot(&mut harness, "game-pictures-own-gallery");

    // (b) Removing it brings back the built-in art, on the banner and the tile.
    open_game(&mut harness, LEAGUE);
    press(&mut harness, Role::Button, "Remove picture of League of Legends");
    harness.run_settled();
    assert_eq!(banner_picture(&harness, &league()), built_in, "the built-in art again");
    assert!(!stored.exists(), "the stored picture went");
    assert!(!has_button(&harness, "Remove picture of League of Legends"));
    assert!(credit(&harness, LEAGUE).is_some(), "the credit again");
    back_to_games(&mut harness);
    assert_eq!(tile_picture(&harness, &league()), built_in);

    // (c) An own picture wins over Steam's, and Steam's comes back without it.
    let red = scratch.root().join("chosen").join("cs2.jpg");
    jpeg(&red, (800, 600), [220, 30, 30]);
    open_game(&mut harness, "Counter-Strike 2");
    assert_eq!(banner_picture(&harness, &cs2()), Some(GamePicture::Steam));
    assert_eq!(credit(&harness, "Counter-Strike 2"), None, "Steam's picture needs none");
    choose(&mut harness, "Choose picture of Counter-Strike 2", &red);
    assert_eq!(banner_picture(&harness, &cs2()), Some(GamePicture::Own), "over Steam's hero");
    back_to_games(&mut harness);
    assert_eq!(tile_picture(&harness, &cs2()), Some(GamePicture::Own), "over Steam's header");
    open_game(&mut harness, "Counter-Strike 2");
    press(&mut harness, Role::Button, "Remove picture of Counter-Strike 2");
    harness.run_settled();
    assert_eq!(banner_picture(&harness, &cs2()), Some(GamePicture::Steam), "Steam's again");
}

/// A file that is no picture leaves the game's built-in art as it was and says why in the
/// activity log.
#[test]
fn a_file_that_is_no_picture_is_refused_into_the_activity_log() {
    let scratch = Scratch::new("game-pictures-refused");
    let text = scratch.root().join("notes.png");
    std::fs::write(&text, b"not a picture").unwrap();
    let mut harness = harness(&scratch, Settings::default(), AREA);
    show_page(&mut harness, Page::Games);
    harness.run_settled();
    open_game(&mut harness, LEAGUE);
    let built_in = Some(GamePicture::BuiltIn);
    assert_eq!(banner_picture(&harness, &league()), built_in, "League's built-in art");
    choose(&mut harness, "Choose picture of League of Legends", &text);
    assert_eq!(banner_picture(&harness, &league()), built_in, "still the built-in art");
    assert!(has_button(&harness, "Choose picture of League of Legends"), "nothing to remove");
    let page = harness.state().page();
    let said = page.activity().newest_first().find(|entry| entry.level == Level::Error);
    let said = said.map(|entry| entry.text.clone()).unwrap_or_default();
    assert!(said.contains("notes.png") && said.contains("no JPEG or PNG"), "{said}");
}
