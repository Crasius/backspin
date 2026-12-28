//! The match history: its row in the rail, the days and the rows with their words, the narrowing by
//! game and by the head's search, the way to a match's clips and back, and the head's View button;
//! and the plays of the game, their row in the rail and their place first among a match's clips.

use bsp_model::ids::ClipId;
use bsp_model::settings::{LibrarySettings, Theme};
use bsp_model::time::WallTime;
use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::{Group, Played};
use ui_theme::test_support::shots;

use crate::collections::{is_picked, rail, row};
use crate::support::{self, App, Clip, FakeCopies, HeldWrites, NEWEST_MS, Scratch, settle};

const LEAGUE: &str = "League of Legends";

/// A match that began `hours` before the newest clip.
fn played(
    (id, hours): (&str, i64),
    game: &str,
    (who, score): (&str, &str),
    (ended, is_good): (&str, bool),
    details: &str,
) -> Played {
    let group = Group {
        id: id.to_owned(),
        at: WallTime::from_unix_millis(NEWEST_MS - hours * 3_600_000),
        title: format!("{who} {score}"),
        result: Some((ended.to_owned(), is_good)),
        details: details.to_owned(),
        picture: None,
        pictures: Vec::new(),
    };
    Played { group, game: game.to_owned(), score: score.to_owned() }
}

/// Clips 1 to 3 of the newest match, 3 its play of the game, and four matches without a clip.
fn harness(scratch: &Scratch, theme: Theme) -> Harness<'static, App> {
    let paths = scratch.paths();
    support::write_clips(&paths, 1..=2);
    let mut play = Clip::new(3);
    play.tags = vec!["play-of-the-game".to_owned()];
    play.write(&paths);
    let (won, lost) = (("Victory", true), ("Defeat", false));
    let history = vec![
        played(("1", 1), LEAGUE, ("Yunara", "23/14/13"), won, "ARAM: Mayhem, 19 min"),
        played(("2", 2), "Deadlock", ("Talon", "5/0/7"), won, "Street Brawl, 9 min"),
        played(("3", 4), LEAGUE, ("Kha'Zix", "8/3/12"), lost, "Ranked Solo/Duo, 31 min"),
        played(("4", 25), "Counter-Strike 2", ("de_nuke", "21/15/4"), lost, "Premier, 13:9"),
        played(("5", 27), LEAGUE, ("Ahri", "5/1/7"), won, "ARAM, 18 min"),
    ];
    let mut app = App::new(scratch, HeldWrites::open());
    let group = history[0].group.clone();
    let groups = (1..=3).map(|id| (ClipId::from_u128(id), group.clone())).collect();
    app.copies = Some(FakeCopies { groups, history, ..FakeCopies::default() });
    app.settings = LibrarySettings { best_clip_big: false, ..LibrarySettings::default() };
    let mut harness = support::harness_in(app, vec2(1440.0, 900.0), theme);
    settle(&mut harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
    settle(&mut harness);
    harness
}

/// The clips the wall shows, in its order.
fn wall(harness: &Harness<'_, App>) -> Vec<u128> {
    support::cards(harness).iter().map(|(clip, _)| clip.as_u128()).collect()
}

/// The days and matches the history shows, as a screen reader hears them.
fn lines(harness: &Harness<'_, App>) -> Vec<String> {
    let marks = [" min", "13:9", "match"];
    let is_line = |label: &String| marks.iter().any(|mark| label.contains(mark));
    let named = |role| {
        let nodes = harness.query_all_by_role(role);
        let label = |node: egui_kittest::Node<'_>| {
            let node = node.accesskit_node();
            Some((node.raw_bounds()?.y0, node.label().or_else(|| node.value())?))
        };
        nodes.filter_map(label).collect::<Vec<_>>()
    };
    let mut all: Vec<_> =
        [Role::Heading, Role::Button, Role::Label].into_iter().flat_map(named).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|(_, label)| label).filter(is_line).collect()
}

#[test]
fn the_history_lists_every_match_and_leads_to_its_clips() {
    let scratch = Scratch::new("history");
    let mut harness = harness(&scratch, Theme::Dark);
    row(&harness, "Match history").click();
    settle(&mut harness);
    assert!(is_picked(&harness, "Match history") && !is_picked(&harness, "All clips"));
    assert!(wall(&harness).is_empty(), "the matches stand in the wall's place");
    let shown = lines(&harness);
    assert_eq!(shown.len(), 7, "{shown:#?}");
    assert_eq!(shown[0], "Today, 3 matches, 2 wins");
    let newest =
        "Yunara 23/14/13, Victory, League of Legends, ARAM: Mayhem, 19 min, 20:30, 3 clips";
    assert_eq!(shown[1], newest);
    shots::save(&mut harness, "library-match-history").unwrap();
    harness.get_by_label(LEAGUE).click();
    settle(&mut harness);
    let of_league = lines(&harness);
    assert_eq!(of_league[0], "Today, 2 matches, 1 win");
    assert!(of_league.iter().all(|line| !line.contains("Deadlock")), "{of_league:?}");
    harness.get_by_label("All games").click();
    settle(&mut harness);
    harness.get_by_role(Role::TextInput).focus();
    harness.run();
    harness.get_by_role(Role::TextInput).type_text("nuke");
    settle(&mut harness);
    assert_eq!(lines(&harness)[0], "Yesterday, 1 match, 0 wins");
    harness.get_by_role(Role::TextInput).focus();
    harness.key_press(Key::Escape);
    settle(&mut harness);
    // The match with clips leads to them.
    harness.get_by_label_contains("Yunara 23/14/13").click();
    settle(&mut harness);
    assert!(is_picked(&harness, "All clips"));
    assert_eq!(wall(&harness), [3, 1, 2], "the play first");
}

#[test]
fn the_history_in_the_light_palette() {
    let scratch = Scratch::new("history-light");
    let mut harness = harness(&scratch, Theme::Light);
    row(&harness, "Match history").click();
    settle(&mut harness);
    assert_eq!(lines(&harness).len(), 7);
    shots::save(&mut harness, "library-match-history-light").unwrap();
}

/// The head's View button opens the history too, and All clips leads back.
#[test]
fn the_view_button_opens_the_history() {
    let scratch = Scratch::new("history-view");
    let mut harness = harness(&scratch, Theme::Dark);
    // From the keyboard, as with a click.
    harness.get_by_role_and_label(Role::Button, "View").focus();
    harness.run();
    harness.key_press(Key::Enter);
    settle(&mut harness);
    shots::save(&mut harness, "library-view-history").unwrap();
    harness.get_by_label("Match history").click();
    settle(&mut harness);
    assert_eq!(lines(&harness).len(), 7);
    harness.key_press(Key::Escape);
    settle(&mut harness);
    row(&harness, "All clips").click();
    settle(&mut harness);
    assert_eq!(wall(&harness).len(), 3);
}

#[test]
fn the_rail_lists_the_plays_of_the_game() {
    let scratch = Scratch::new("plays");
    let mut harness = harness(&scratch, Theme::Dark);
    let own = ["All clips, 3", "Play of the game, 1", "Match history, 5 matches"];
    assert_eq!(rail(&harness)[..3], own);
    row(&harness, "Play of the game").click();
    settle(&mut harness);
    assert_eq!(wall(&harness), [3]);
    assert!(is_picked(&harness, "Play of the game") && !is_picked(&harness, "All clips"));
    shots::save(&mut harness, "library-plays").unwrap();
    // The keyboard walks the rows and back.
    row(&harness, "Play of the game").focus();
    harness.run();
    harness.key_press(Key::ArrowUp);
    harness.run();
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert_eq!(wall(&harness).len(), 3);
}

/// Every match is reached by Tab however long the list is, and the list keeps its place when the
/// add-on tells its matches anew.
#[test]
fn the_keyboard_reaches_the_last_match() {
    let scratch = Scratch::new("history-keys");
    let mut harness = harness(&scratch, Theme::Dark);
    let copies = harness.state_mut().copies.as_mut().unwrap();
    copies.history = (0..40)
        .map(|at| {
            let id = format!("m{at}");
            let who = format!("Hero{at}");
            played((&id, at), LEAGUE, (&who, "1/2/3"), ("Defeat", false), "ARAM, 18 min")
        })
        .collect();
    copies.key = 2;
    settle(&mut harness);
    row(&harness, "Match history").click();
    settle(&mut harness);
    assert!(harness.query_by_label_contains("Hero39 ").is_none(), "far below");
    harness.get_by_label_contains("Hero0 ").focus();
    harness.run();
    for _ in 0..39 {
        harness.key_press(Key::Tab);
        settle(&mut harness);
    }
    let last = |harness: &Harness<'_, App>| {
        let node = harness.get_by_label_contains("Hero39 ");
        (node.is_focused(), node.rect())
    };
    let (is_focused, rect) = last(&harness);
    assert!(is_focused && rect.bottom() <= 900.0, "{rect:?}");
    harness.state_mut().copies.as_mut().unwrap().key = 3;
    settle(&mut harness);
    assert_eq!(last(&harness).1, rect, "told anew");
    // Without the add-on the wall is back, and stays when it comes again.
    let copies = harness.state_mut().copies.as_mut().unwrap();
    let history = std::mem::take(&mut copies.history);
    copies.key = 4;
    settle(&mut harness);
    let copies = harness.state_mut().copies.as_mut().unwrap();
    (copies.history, copies.key) = (history, 5);
    settle(&mut harness);
    assert_eq!(wall(&harness).len(), 3);
}

/// A collection picked from the plays shows all its clips.
#[test]
fn a_collection_picked_from_the_plays_drops_their_tag() {
    let scratch = Scratch::new("plays-collection");
    crate::collections::write_shelf(&scratch.paths());
    let mut play = Clip::new(20);
    play.tags = vec!["play-of-the-game".to_owned()];
    play.write(&scratch.paths());
    let app = App::new(&scratch, HeldWrites::open());
    let mut harness = support::harness(app, vec2(1440.0, 900.0));
    settle(&mut harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
    settle(&mut harness);
    row(&harness, "Play of the game").click();
    settle(&mut harness);
    assert_eq!(wall(&harness), [20]);
    row(&harness, "Clutches").click();
    settle(&mut harness);
    assert_eq!(wall(&harness), [9, 10]);
}
