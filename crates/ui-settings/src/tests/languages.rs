//! Walkthrough of a HUD game's needs badges: THE FINALS' page shows the language its auto clips
//! work with ("English") and "Default colours" while its settings file is missing, checks the
//! language once the file names it, and turns the badge into a warning naming the game's language
//! once the user set the game to another one and the page read the file again. Battlefield 6's
//! language comes from Steam's manifest of the game in a library `libraryfolders.vdf` lists, and
//! its profile reads no hue, so it has no colour badge. A game without screen rules (Counter-Strike
//! 2) has no needs badges. A colour-blind mode that is on has no shipped game to show it: no game
//! whose profile needs the default colours keeps its colour mode where the app can read it
//! (`docs/games.md`), so that warning is the unit test's (`logic::integrations::badges`). Every
//! file is a hand-written fixture in the test's own folders. With `BSP_SHOTS` set THE FINALS' page
//! is shot with the warning.

use std::path::Path;

use bsp_model::settings::Settings;
use egui::accesskit::{Role, Toggled};
use egui::{Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::Settle as _;
use super::{Scratch, State, harness, show_page};
use crate::Page;

const AREA: Vec2 = vec2(1212.0, 900.0);
/// THE FINALS' colour badge: its profile needs the default colours.
const COLOURS: &str = "Default colours";

/// Writes `text` to `file`, with its folders.
fn write(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// THE FINALS' settings file below the test's `AppData\Local`, the parent of its local folder.
fn finals_settings(scratch: &Scratch, culture: &str) {
    let file = scratch.root().join(r"Discovery\Saved\Config\WindowsClient\GameUserSettings.ini");
    write(
        &file,
        &format!("[Internationalization]\r\nCulture={culture}\r\n\r\n[ScalabilityGroups]\r\n"),
    );
}

/// Opens the page of the game named `name` from the gallery and waits for its reads.
fn open_game(harness: &mut Harness<'_, State>, name: &str) {
    show_page(harness, Page::Games);
    super::open_tile(harness, name);
}

/// Runs frames until the page's clock (egui's input time, a step a frame) passed the reread
/// (`crate::game_settings`), then until the reread's result is in: the window is the harness's
/// clock, not a count of frames.
fn pass_reread(harness: &mut Harness<'_, State>) {
    let time = |harness: &Harness<'_, State>| harness.ctx.input(|input| input.time);
    let due = time(harness) + crate::game_settings::REREAD;
    while time(harness) <= due {
        harness.step();
    }
    harness.run_settled();
}

/// The language badge the page shows, if any: a label "English" or "Game in …", its words and
/// whether it carries the check.
fn language(harness: &Harness<'_, State>) -> Option<(String, bool)> {
    harness.query_all_by_role(Role::Label).find_map(|node| {
        let node = node.accesskit_node();
        let words = node.value().or_else(|| node.label())?;
        let is_language = words == "English" || words.starts_with("Game in ");
        is_language.then(|| (words, node.toggled() == Some(Toggled::True)))
    })
}

/// Whether the page shows a badge with the words `label`.
fn badge(harness: &Harness<'_, State>, label: &str) -> bool {
    harness.query_by_role_and_label(Role::Label, label).is_some()
}

#[test]
fn a_hud_game_names_its_languages_and_warns_when_set_to_another() {
    let scratch = Scratch::new("games-languages");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    open_game(&mut harness, "THE FINALS");
    assert_eq!(language(&harness), Some(("English".to_owned(), false)), "no file: plain");
    assert!(badge(&harness, COLOURS), "its profile reads a hue");
    open_game(&mut harness, "Counter-Strike 2");
    assert_eq!(language(&harness), None, "no screen rules, no badge");
    assert!(!badge(&harness, COLOURS));

    finals_settings(&scratch, "en");
    // The page reads the file again after 30 s while it shows (`crate::game_settings`).
    open_game(&mut harness, "THE FINALS");
    pass_reread(&mut harness);
    assert_eq!(language(&harness), Some(("English".to_owned(), true)), "set to it: the check");

    finals_settings(&scratch, "de-DE");
    pass_reread(&mut harness);
    let warning = "Game in German";
    assert_eq!(language(&harness), Some((warning.to_owned(), false)));
    let node = harness.get_by_role_and_label(Role::Label, warning);
    let banner = harness.get_by_role_and_label(Role::Image, "THE FINALS's banner").rect();
    let at = node.rect();
    assert!(
        at.top() > banner.bottom() && at.height() <= 24.0,
        "one badge under the banner: {at:?}"
    );
    let colours = harness.get_by_role_and_label(Role::Label, COLOURS).rect();
    assert!((colours.top() - at.top()).abs() < 1.0 && colours.left() > at.right(), "one row");
    harness.run_settled();
    let shot = ui_theme::test_support::shots::save(&mut harness, "game-finals-language-warning");
    assert!(shot.is_ok(), "{shot:?}");
}

#[test]
fn battlefield_6_reads_steams_language_of_the_game() {
    let scratch = Scratch::new("games-languages-bf6");
    let steam = scratch.root().join("Steam");
    let library = scratch.root().join("Library");
    let listed = library.display().to_string().replace('\\', "\\\\");
    let folders =
        format!("\"libraryfolders\"\n{{\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{listed}\"\n\t}}\n}}\n");
    write(&steam.join(r"steamapps\libraryfolders.vdf"), &folders);
    let manifest = "\"AppState\"\n{\n\t\"appid\"\t\t\"2807960\"\n\t\"UserConfig\"\n\t{\n\t\t\"language\"\t\t\"french\"\n\t}\n}\n";
    write(&library.join(r"steamapps\appmanifest_2807960.acf"), manifest);
    let mut harness = harness(&scratch, Settings::default(), AREA);
    let state = harness.state_mut();
    (state.steam, state.start, state.page) = (Some(steam), Some(Settings::default()), None);
    harness.run_settled();
    open_game(&mut harness, "Battlefield 6");
    assert_eq!(language(&harness), Some(("Game in French".to_owned(), false)));
    assert!(!badge(&harness, COLOURS), "its profile reads no hue");
    assert!(badge(&harness, "No REDSEC"), "its fact beside its needs");
}

/// VALORANT's and Overwatch's pages show their facts beside their needs as one row of badges
/// under the banner, and no paragraph; VALORANT has needs alone, since what its sources read is
/// theirs to say (the banner's chips). With `BSP_SHOTS` set both pages are shot.
#[test]
fn valorant_and_overwatch_show_their_facts_as_badges() {
    let scratch = Scratch::new("games-badges");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    let pages = [
        ("VALORANT", &["Any language", COLOURS][..], "game-valorant-badges"),
        (
            "Overwatch",
            &["16:9 only", "POTG clips", "English", COLOURS][..],
            "game-overwatch-badges",
        ),
    ];
    for (name, labels, shot) in pages {
        open_game(&mut harness, name);
        let banner = harness.get_by_role_and_label(Role::Image, &format!("{name}'s banner")).rect();
        let rects: Vec<_> = labels
            .iter()
            .map(|label| harness.get_by_role_and_label(Role::Label, label).rect())
            .collect();
        for (label, rect) in labels.iter().zip(&rects) {
            assert!(rect.top() > banner.bottom(), "{name}: {label} under the banner: {rect:?}");
            assert!((rect.top() - rects[0].top()).abs() < 1.0, "{name}: {label} in one row");
        }
        harness.run_settled();
        let saved = ui_theme::test_support::shots::save(&mut harness, shot);
        assert!(saved.is_ok(), "{saved:?}");
    }
}
