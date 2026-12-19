//! Walkthroughs of Games: the gallery's tiles with each game's state, Set up, a game's page listing
//! the kinds the game declares and editing the game's own rules as sparse choices (targets, tiers,
//! the least count of a fight, seconds, the fight rules) and never the shipped values, a game's
//! badges (Battlefield 6's REDSEC), a target's Before and After lists with their half seconds, Copy
//! rules from and Reset to defaults, the match modes, the banner at its height, each game's sources
//! (the banner's chips and the list behind its (i)) and a target that needs a source that is off,
//! the gallery's Detection with the port and its fix (no verdict notes), a silent integration, a
//! broken profile, and the activity's one sentence per match whose mode is off. No page here waits
//! for the recorder: the rows come from the games' declarations (`bsp_games`).

use bsp_ipc::Notice;
use bsp_model::game::{
    Discovery, GameId, GameIntegration, GameSource, SourceState, SourceStatus, auto_clips_on,
};
use bsp_model::settings::{AutoClipSettings, EventChoice, RuleChoices, RuleTable, Settings};
use bsp_model::stats::{HealthIssue, PipelineStats, RecorderState};
use bsp_model::time::TimeSpan;
use egui::accesskit::{Role, Toggled};
use egui::{Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::clip_check;

use super::Settle as _;
use super::{
    Scratch, choose, detected_game, harness, press, saved, screen_problem, settle, show_page, shows,
};
use crate::Page;
use crate::logic::rules;
use crate::ui::games::detection::{DETECTION, PORT};

const AREA: Vec2 = vec2(1212.0, 900.0);

fn cs2() -> GameId {
    GameId::new("cs2")
}

/// The settings with CS2's integration installed and Dota 2's auto clips off.
fn settings() -> Settings {
    let mut settings = Settings::default();
    settings.integrations.installed.insert(cs2());
    settings.auto_clips.disabled_games.push(GameId::new("dota-2"));
    settings
}

fn games(scratch: &Scratch) -> egui_kittest::Harness<'static, super::State> {
    let mut harness = harness(scratch, settings(), AREA);
    show_page(&mut harness, Page::Games);
    harness
}

/// Opens the page of the game named `name` from its tile.
fn open_game(harness: &mut egui_kittest::Harness<'_, super::State>, name: &str) {
    super::open_tile(harness, name);
}

/// The names of the least count's number and of its minus and plus buttons in a game whose
/// streak counts kills.
const LEAST_KILLS: &str = "Least kills of a multi-kill";
const KILL_SIGNS: (&str, &str) = ("One kill fewer", "One kill more");

fn open_cs2(harness: &mut egui_kittest::Harness<'_, super::State>) {
    open_game(harness, "Counter-Strike 2");
}

/// Opens Detection's popover in the gallery's head.
fn open_detection(harness: &mut egui_kittest::Harness<'_, super::State>) {
    press(harness, Role::Button, DETECTION);
    harness.run_settled();
}

/// The (i) after the banner's chips of the game named `name`.
fn how_made(name: &str) -> String {
    format!("How clips are made in {name}")
}

/// Opens the list of how the clips of the game named `name` are made, from its banner's (i).
fn open_how_made(harness: &mut egui_kittest::Harness<'_, super::State>, name: &str) {
    press(harness, Role::Button, &how_made(name));
    harness.run_settled();
}

/// The banner's chips in their order: "HUD, on", "Riot match data, off".
fn chips(harness: &egui_kittest::Harness<'_, super::State>, names: &[&str]) -> Vec<String> {
    let mut found: Vec<(f32, String)> = harness
        .query_all_by_role(Role::Label)
        .filter_map(|node| {
            let node_words = node.accesskit_node();
            let label = node_words.value().or_else(|| node_words.label())?;
            let name = label.split(", ").next()?;
            names.contains(&name).then(|| (node.rect().left(), label))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, label)| label).collect()
}

/// The popover's rows: each source's head and each HUD element, in their order.
fn list_rows(harness: &egui_kittest::Harness<'_, super::State>) -> Vec<String> {
    let mut rows: Vec<(f32, String)> = harness
        .query_all_by_role(Role::ListItem)
        .filter_map(|node| Some((node.rect().top(), node.accesskit_node().label()?)))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, label)| label).collect()
}

#[test]
fn the_gallery_shows_each_game_with_its_state_and_set_up_installs_it() {
    let scratch = Scratch::new("games-gallery");
    let mut harness = games(&scratch);
    let tiles: Vec<String> = harness
        .query_all_by_role(Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|label| label.contains(", Auto clips") || label.contains(", Needs"))
        .collect();
    assert!(tiles.iter().any(|tile| tile.starts_with("Counter-Strike 2, Auto clips on, ")));
    assert!(tiles.iter().any(|tile| tile == "Dota 2, Needs a one-time setup"), "{tiles:?}");
    press(&mut harness, Role::Button, "Set up Dota 2");
    harness.run_settled();
    let dota = bsp_games::catalog().by_id(&GameId::new("dota-2")).cloned();
    assert!(auto_clips_on(&dota.unwrap(), harness.state().page().settings()));
    open_how_made(&mut harness, "Dota 2");
    assert!(shows(&harness, "One step in Steam"), "Dota 2's list names its launch option");
    settle(&mut harness);
    assert_eq!(saved(&scratch).auto_clips.disabled_games, [], "no game is off");
    assert_eq!(harness.state().link.reloads(), 1, "the recorder writes the file");
}

/// The app's Back (Alt+Left, Mouse 4) on a game's page leads to the gallery, as its way back does,
/// and not to the page before Games in the history; on the gallery it leaves Games to the history.
#[test]
fn back_on_a_games_page_shows_the_gallery_and_then_leaves_games() {
    let scratch = Scratch::new("games-back");
    let mut harness = games(&scratch);
    open_cs2(&mut harness);
    assert!(harness.query_by_label("Set up Dota 2").is_none(), "the game's page shows");
    assert!(harness.state_mut().page_mut().back(Page::Games, ""), "Back stays on Games");
    harness.run_settled();
    assert!(harness.query_by_label("Set up Dota 2").is_some(), "the gallery shows");
    assert!(!harness.state_mut().page_mut().back(Page::Games, ""), "the history moves");
}

/// A game without auto clips records on its own, its switch lives in the tray, and the gallery
/// shows no tile for it.
#[test]
fn a_game_without_auto_clips_gets_no_tile() {
    let scratch = Scratch::new("games-other");
    let mut harness = games(&scratch);
    let celeste = detected_game("Celeste", Discovery::Evidence, true);
    harness.state_mut().page_mut().on_notice(&Notice::DetectedGames(vec![celeste]));
    harness.run_settled();
    let tiles =
        harness.query_all_by_role(Role::Button).filter_map(|node| node.accesskit_node().label());
    assert!(!tiles.into_iter().any(|label| label.starts_with("Celeste")), "no tile for Celeste");
}

/// League of Legends reads a poll API: its pill turns its auto clips off and on and installs
/// nothing.
#[test]
fn the_league_pill_turns_its_auto_clips_off_and_on_and_installs_nothing() {
    let scratch = Scratch::new("games-league");
    let mut harness = games(&scratch);
    let installed = harness.state().page().settings().integrations.installed.clone();
    open_game(&mut harness, "League of Legends");
    let league = GameId::new("league-of-legends");
    press(&mut harness, Role::Switch, "Auto clips in this game");
    harness.run_settled();
    assert!(harness.state().page().settings().auto_clips.disabled_games.contains(&league), "off");
    press(&mut harness, Role::Switch, "Auto clips in this game");
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(!file.auto_clips.disabled_games.contains(&league), "on again");
    assert_eq!(file.integrations.installed, installed, "nothing installed");
}

/// The labels of the Clip targets rows as the page shows them, from the top: the label nodes
/// that name a switch of the On column.
fn target_rows(harness: &egui_kittest::Harness<'_, super::State>) -> Vec<String> {
    let mut rows: Vec<(f32, String)> = harness
        .query_all_by_role(Role::Switch)
        .filter_map(|node| {
            let name = node.accesskit_node().label()?;
            let label = name.strip_suffix(" On")?.to_owned();
            Some((node.rect().top(), label))
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, label)| label).collect()
}

/// The tabs of the game page that shows.
fn tabs(harness: &egui_kittest::Harness<'_, super::State>) -> Vec<String> {
    harness.query_all_by_role(Role::Tab).filter_map(|node| node.accesskit_node().label()).collect()
}

/// The acceptance walkthrough of the declared rows, with no word from the recorder: Counter-Strike
/// 2's page lists the kinds the game declares in declared order and no Bookmark, which only marks;
/// a switch stores one sparse choice in the game's entry and nothing else, and set back it leaves
/// none; a changed number stores its one value; Reset to defaults removes the entry; the tile's
/// line follows the same rows and the entry.
#[test]
fn the_cs2_page_lists_its_declared_kinds_and_a_change_is_one_sparse_choice() {
    let scratch = Scratch::new("games-declared");
    let mut harness = games(&scratch);
    let tile = |harness: &egui_kittest::Harness<'_, super::State>| {
        let page = harness.state().page();
        page.texts.tile(&cs2()).map(|tile| tile.status.0.clone()).expect("CS2's tile")
    };
    assert_eq!(tile(&harness), "Auto clips on, 1 target", "as shipped, before any status");
    open_cs2(&mut harness);
    assert_eq!(tabs(&harness), ["Auto clips", "Recording", "Audio"]);
    let declared = bsp_games::by_id(&cs2()).expect("CS2 is registered").events;
    let expected: Vec<&str> = declared.iter().map(|def| def.words.one).collect();
    assert_eq!(target_rows(&harness), expected, "declared order");
    let named = ["Multi-kill", "Headshot", "One-tap", "Kill", "Round won", "Match won", "Death"];
    assert_eq!(expected, named, "what the user reads");
    // A second line that only restated its label is gone.
    assert!(!shows(&harness, "Every single kill"), "Kill says it all");
    assert!(!shows(&harness, "A headshot with the first bullet"), "One-tap says it all");
    assert!(shows(&harness, "In one round"), "the streak's, from its condition");
    assert!(!has(&harness, Role::Label, "Bookmark"), "the bookmark is no target");
    let entry = |harness: &egui_kittest::Harness<'_, super::State>| {
        harness.state().page().settings().auto_clips.games.get(&cs2()).cloned()
    };
    assert_eq!(entry(&harness), None, "nothing changed yet");
    let reset = harness.get_by_role_and_label(Role::Button, "Reset to defaults");
    assert!(reset.accesskit_node().is_disabled(), "nothing to reset");

    press(&mut harness, Role::Switch, "Death On");
    harness.run_settled();
    let choice = |id: &str, choice: EventChoice| RuleChoices {
        events: [(id.to_owned(), choice)].into(),
        ..RuleChoices::default()
    };
    let death_on = choice("death", EventChoice { enabled: Some(true), ..EventChoice::default() });
    assert_eq!(entry(&harness), Some(death_on.clone()), "one choice and nothing else");
    assert_eq!(tile(&harness), "Auto clips on, 2 targets, own settings");
    settle(&mut harness);
    assert_eq!(saved(&scratch).auto_clips.games.get(&cs2()), Some(&death_on), "the file's entry");
    let others = saved(&scratch).auto_clips.games.len();
    assert_eq!(others, 1, "no other game got an entry");
    // Back at the shipped value: no choice is left, and the entry goes with it.
    press(&mut harness, Role::Switch, "Death On");
    harness.run_settled();
    assert_eq!(entry(&harness), None, "a value set back leaves no choice");
    assert_eq!(tile(&harness), "Auto clips on, 1 target");

    choose(&mut harness, "Round won After", "8 seconds");
    let after = EventChoice { post_roll: Some(TimeSpan::from_secs(8)), ..EventChoice::default() };
    assert_eq!(entry(&harness), Some(choice("round_win", after)), "its seconds alone");
    press(&mut harness, Role::Button, "2K");
    harness.run_settled();
    let tiers = entry(&harness).and_then(|own| own.events.get("multi_kill").cloned());
    let without_2k = EventChoice { tiers: Some(vec![3, 4, 5]), ..EventChoice::default() };
    assert_eq!(tiers, Some(without_2k), "the streak's chosen tiers");
    assert_eq!(entry(&harness).map(|own| own.events.len()), Some(2), "two kinds changed");
    press(&mut harness, Role::Button, "Reset to defaults");
    harness.run_settled();
    assert_eq!(entry(&harness), None, "Reset removes the game's entry");
    settle(&mut harness);
    assert!(saved(&scratch).auto_clips.games.is_empty(), "and the file's");
}

/// A game without rounds shows its streak's least count and no tiers, and its rows are its
/// own declared kinds; a game without sources has two tabs and no targets.
#[test]
fn a_game_without_rounds_shows_the_least_count_and_one_without_sources_two_tabs() {
    let scratch = Scratch::new("games-no-rounds");
    let mut start = settings();
    let fortnite = GameId::new("fortnite");
    start.per_game.add(&fortnite);
    // Taller than the page's usual area: the added game's tile is the last of eleven.
    let mut harness = harness(&scratch, start, vec2(AREA.x, 1400.0));
    show_page(&mut harness, Page::Games);
    open_game(&mut harness, "League of Legends");
    let rows = ["Multi-kill", "Kill", "Match won", "Death", "Assist"];
    assert_eq!(target_rows(&harness), rows);
    assert!(has(&harness, Role::TextInput, LEAST_KILLS), "the least count");
    assert!(!has(&harness, Role::Button, "2K") && !has(&harness, Role::Button, "Ace"));
    assert!(shows(&harness, "At least this many kills in one fight"));
    show_page(&mut harness, Page::Games);
    open_game(&mut harness, "KovaaK's");
    assert_eq!(target_rows(&harness), ["Highscore"]);
    assert!(!has(&harness, Role::TextInput, LEAST_KILLS), "no streak, no condition");
    assert!(!shows(&harness, "A run that beats your best"), "Highscore says it all");
    show_page(&mut harness, Page::Games);
    open_game(&mut harness, "Fortnite");
    assert_eq!(tabs(&harness), ["Recording", "Audio"], "no sources: two tabs");
    assert_eq!(target_rows(&harness), [""; 0], "and no targets");
    assert!(!has(&harness, Role::Label, "Clip targets"));
}

#[test]
fn a_game_page_edits_its_own_rules_and_leaves_the_defaults() {
    let scratch = Scratch::new("games-rules");
    let mut harness = games(&scratch);
    open_cs2(&mut harness);
    assert!(harness.query_by_role_and_label(Role::Label, "Clutch").is_none(), "not declared");
    press(&mut harness, Role::Switch, "Kill On");
    press(&mut harness, Role::Button, "2K");
    choose(&mut harness, "Multi-kill Before", "20 seconds");
    choose(&mut harness, "Join targets within", "30 seconds");
    let page = harness.state().page();
    let auto = &page.settings().auto_clips;
    let table = rules::table(auto, &cs2());
    let shipped = RuleTable::shipped(rules::events(&cs2()));
    assert!(is_target_on(&table, "kill"), "the game's own rule");
    assert!(!is_target_on(&shipped, "kill"), "what ships stays");
    let dota = rules::table(auto, &GameId::new("dota-2"));
    assert!(!is_target_on(&dota, "kill"), "and so does every other game");
    let has_2k = |table: &RuleTable| {
        let streak = table.target("multi_kill").and_then(|target| target.streak.as_ref());
        streak.is_some_and(|streak| streak.tiers().contains(&2))
    };
    assert_eq!(has_2k(&table), !has_2k(&shipped), "a tier chip");
    let multi_kill = table.target("multi_kill").expect("CS2's Multi-kill target");
    assert_eq!(multi_kill.pre_roll, TimeSpan::from_secs(20));
    assert_eq!(table.fight_span, TimeSpan::from_secs(30));
    settle(&mut harness);
    assert!(saved(&scratch).auto_clips.has_own_rules(&cs2()), "saved as the game's own");
    press(&mut harness, Role::Button, "Reset to defaults");
    harness.run_settled();
    assert!(!harness.state().page().settings().auto_clips.has_own_rules(&cs2()));
    // Kills are a kind both tables hold; THE FINALS' revives have no target in CS2, and its streak,
    // which declares no tier, leaves CS2's tiers alone.
    let finals = GameId::new("the-finals");
    rules::edit(&mut harness.state_mut().page_mut().draft.auto_clips, &finals, |table| {
        for id in ["kill", "revive"] {
            table.target_mut(id).expect("THE FINALS declares it").enabled = true;
        }
        table.cooldown = TimeSpan::from_secs(60);
    });
    choose(&mut harness, "Copy rules from", "THE FINALS");
    let auto = &harness.state().page().settings().auto_clips;
    let copied = rules::table(auto, &cs2());
    assert!(is_target_on(&copied, "kill"), "copied from THE FINALS");
    assert_eq!(copied.cooldown, TimeSpan::from_secs(60), "the grouping values");
    let own = auto.games.get(&cs2()).expect("CS2's entry");
    let ids: Vec<&str> = own.events.keys().map(String::as_str).collect();
    assert_eq!(ids, ["kill"], "only ids CS2's table holds, only what differs");
}

/// Whether the target of the kind `id` is on in `table`.
fn is_target_on(table: &RuleTable, id: &str) -> bool {
    table.target(id).is_some_and(|target| target.enabled)
}

/// The entries of the list the number box `name` opens, joined by ", ", and the one checked; the
/// list closes again.
fn number_list(
    harness: &mut egui_kittest::Harness<'_, super::State>,
    name: &str,
) -> (String, Option<usize>) {
    press(harness, Role::ComboBox, name);
    harness.run_settled();
    let items: Vec<(String, bool)> = harness
        .query_all_by_role(Role::MenuItemCheckBox)
        .map(|node| {
            let node = node.accesskit_node();
            (node.label().unwrap_or_default(), node.toggled() == Some(Toggled::True))
        })
        .collect();
    harness.key_press(egui::Key::Escape);
    harness.run_settled();
    assert_eq!(harness.query_all_by_role(Role::MenuItemCheckBox).count(), 0, "{name} closed");
    let checked = items.iter().position(|(_, is_on)| *is_on);
    let words: Vec<String> = items.into_iter().map(|(words, _)| words).collect();
    (words.join(", "), checked)
}

/// What the number box `name` reads.
fn number_box(harness: &egui_kittest::Harness<'_, super::State>, name: &str) -> String {
    let node = harness.get_by_role_and_label(Role::ComboBox, name);
    node.accesskit_node().value().unwrap_or_default()
}

/// KovaaK's Highscore's row: Before and After start at half a second, a pick stores its span
/// exactly and its box reads it uncut, and a span on no list (a hand-edited file) reads as it is
/// with no entry checked.
#[test]
fn a_targets_before_and_after_offer_half_seconds() {
    let scratch = Scratch::new("games-rolls");
    let mut harness = games(&scratch);
    open_game(&mut harness, "KovaaK's");
    let before = "None, 0.5 seconds, 1 second, 1.5 seconds, 2 seconds, 3 seconds, 5 seconds, \
                  8 seconds, 10 seconds, 12 seconds, 15 seconds, 20 seconds, 30 seconds, \
                  45 seconds, 60 seconds, 90 seconds, 2 minutes";
    assert_eq!(number_list(&mut harness, "Highscore Before").0, before);
    let after = "None, 0.5 seconds, 1 second, 1.5 seconds, 2 seconds, 3 seconds, 4 seconds, \
                 5 seconds, 8 seconds, 10 seconds, 15 seconds, 20 seconds, 30 seconds";
    assert_eq!(number_list(&mut harness, "Highscore After").0, after);
    choose(&mut harness, "Highscore Before", "1.5 seconds");
    choose(&mut harness, "Highscore After", "0.5 seconds");
    let kovaaks = GameId::new("kovaaks");
    let picked = (TimeSpan::from_millis(1_500), TimeSpan::from_millis(500));
    let rolls = |auto: &AutoClipSettings| {
        let table = rules::table(auto, &kovaaks);
        let highscore = table.target("highscore").expect("KovaaK's Highscore target");
        (highscore.pre_roll, highscore.post_roll)
    };
    let draft = rolls(&harness.state().page().settings().auto_clips);
    assert_eq!(draft, picked, "the spans picked");
    assert_eq!(number_box(&harness, "Highscore Before"), "1.5 s");
    assert_eq!(number_box(&harness, "Highscore After"), "0.5 s");
    assert_eq!(number_list(&mut harness, "Highscore Before").1, Some(3), "1.5 seconds checked");
    assert_eq!(clip_check::untold_elisions(&mut harness), Vec::<String>::new(), "no box cut");
    settle(&mut harness);
    assert_eq!(rolls(&saved(&scratch).auto_clips), picked, "saved as picked");
    let draft = &mut harness.state_mut().page_mut().draft.auto_clips;
    rules::edit(draft, &kovaaks, |table| {
        let highscore = table.target_mut("highscore").expect("KovaaK's Highscore target");
        highscore.post_roll = TimeSpan::from_millis(700);
    });
    harness.run_settled();
    assert_eq!(number_box(&harness, "Highscore After"), "0.7 s");
    assert_eq!(number_list(&mut harness, "Highscore After").1, None, "0.7 s is on no list");
}

/// CS2's page: the banner 120 high inside its 1 px line, seven match modes (Other stands for no
/// mode the user plays), no port on the page, and the page within 900.
#[test]
fn the_cs2_page_has_the_boards_banner_modes_and_height() {
    let scratch = Scratch::new("games-cs2-board");
    let mut harness = games(&scratch);
    open_cs2(&mut harness);
    let banner = harness.get_by_role_and_label(Role::Image, "Counter-Strike 2's banner").rect();
    assert_eq!(banner.height(), 122.0, "{banner:?}");
    let all = bsp_games::by_id(&cs2()).expect("CS2 is registered").modes;
    let modes: Vec<&str> = all
        .iter()
        .map(|mode| mode.label)
        .filter(|mode| harness.query_by_role_and_label(Role::Switch, mode).is_some())
        .collect();
    assert_eq!(modes.len(), 7, "{modes:?}");
    assert!(harness.query_by_role_and_label(Role::Switch, "Other modes").is_none());
    assert!(harness.query_by_role_and_label(Role::TextInput, PORT).is_none());
    let last = harness.get_by_role_and_label(Role::ComboBox, "Auto clips per day").rect();
    assert!(last.bottom() <= AREA.y, "the right column ends in the window: {last:?}");
    open_how_made(&mut harness, "Counter-Strike 2");
    let head = harness.get_by_role_and_label(Role::ListItem, "Game events: On").rect();
    assert!(head.top() > banner.top(), "the popover opens under its button: {head:?}");
    harness.key_press(egui::Key::Escape);
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::ListItem, "Game events: On").is_none());
}

#[test]
fn match_modes_save() {
    let scratch = Scratch::new("games-modes");
    let mut harness = games(&scratch);
    open_cs2(&mut harness);
    press(&mut harness, Role::Switch, "Deathmatch");
    settle(&mut harness);
    let file = saved(&scratch);
    let deathmatch = bsp_games::by_id(&cs2()).and_then(|cs2| cs2.mode("deathmatch")).unwrap();
    assert!(file.integrations.auto_clips_in(&cs2(), deathmatch));
}

/// The gallery's head holds its title alone; a game's pill is the only switch of its auto clips,
/// and it saves.
#[test]
fn the_gallery_head_has_no_switch_and_a_games_pill_saves() {
    let scratch = Scratch::new("games-switches");
    let mut harness = games(&scratch);
    assert!(harness.query_by_label("Auto clips in every game").is_none(), "no global switch");
    open_cs2(&mut harness);
    press(&mut harness, Role::Switch, "Auto clips in this game");
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(file.auto_clips.disabled_games.contains(&cs2()));
}

#[test]
fn a_broken_profile_reads_as_its_games_problem_on_its_tile() {
    let scratch = Scratch::new("games-problem");
    let mut harness = games(&scratch);
    let problem = screen_problem("the-finals", "the HUD profile did not load");
    harness.state_mut().page_mut().on_notice(&Notice::Integrations(vec![problem]));
    harness.run_settled();
    let tile = "THE FINALS, Problem: the HUD profile did not load.";
    assert!(harness.query_by_role_and_label(Role::Button, tile).is_some(), "{tile}");
}

#[test]
fn a_taken_port_offers_another_and_a_silent_integration_shows_on_its_game() {
    let scratch = Scratch::new("games-port");
    let mut harness = games(&scratch);
    let port = harness.state().page().settings().integrations.gsi_port;
    harness.state_mut().page_mut().on_notice(&Notice::Status {
        state: RecorderState::WaitingForGame,
        stats: PipelineStats::default(),
        health: vec![
            HealthIssue::GsiPortInUse { port },
            HealthIssue::IntegrationSilent { game: cs2() },
        ],
        version: "0.1.0".to_owned(),
        running: Vec::new(),
        switched_off: None,
    });
    let sign = harness.get_by_role_and_label(Role::Button, DETECTION);
    assert!(sign.rect().width() > 0.0, "Detection's button stands in the gallery's head");
    open_detection(&mut harness);
    let fix = harness
        .query_all_by_role(Role::Button)
        .find(|node| {
            node.accesskit_node().label().is_some_and(|label| label.starts_with("Use port "))
        })
        .and_then(|node| node.accesskit_node().label())
        .expect("the port's fix");
    press(&mut harness, Role::Button, &fix);
    harness.run_settled();
    assert_ne!(harness.state().page().settings().integrations.gsi_port, port, "another port");
    harness.key_press(egui::Key::Escape);
    harness.run_settled();
    open_cs2(&mut harness);
    let info = how_made("Counter-Strike 2");
    let sign = harness.get_by_role_and_label(Role::Button, &info);
    assert!(sign.rect().width() > 0.0, "the (i) stands after the chips");
    assert!(
        harness.state().page().message(crate::Field::Integration("cs2")).is_some(),
        "the silent integration's message"
    );
}

#[test]
fn the_activity_says_once_per_match_that_its_mode_is_off() {
    let scratch = Scratch::new("games-mode-off");
    let mut harness = games(&scratch);
    let mode_off = GameIntegration {
        game: cs2(),
        auto_clips: true,
        sources: vec![SourceStatus {
            source: GameSource::LocalApiPush,
            state: SourceState::ModeOff {
                mode: "deathmatch".to_owned(),
                map: "de_dust2".to_owned(),
            },
            last_event: None,
        }],
    };
    let before = harness.state().page().activity().len();
    for _ in 0..2 {
        harness.state_mut().page_mut().on_notice(&Notice::Integrations(vec![mode_off.clone()]));
    }
    assert_eq!(harness.state().page().activity().len(), before + 1, "once per match");
}

fn bf6() -> GameId {
    GameId::new("battlefield-6")
}

/// The Games page at `size`. The recorder reports nothing: the pages need no status.
fn fight_games(scratch: &Scratch, size: Vec2) -> egui_kittest::Harness<'static, super::State> {
    let mut harness = harness(scratch, settings(), size);
    show_page(&mut harness, Page::Games);
    harness
}

fn is_on(harness: &egui_kittest::Harness<'_, super::State>, switch: &str) -> bool {
    let node = harness.get_by_role_and_label(Role::Switch, switch);
    node.accesskit_node().toggled() == Some(Toggled::True)
}

fn has(harness: &egui_kittest::Harness<'_, super::State>, role: Role, label: &str) -> bool {
    harness.query_by_role_and_label(role, label).is_some()
}

/// The least kills of a fight in `game`'s rules.
fn least_kills(auto: &AutoClipSettings, game: &GameId) -> u32 {
    let table = rules::table(auto, game);
    let streak = table.target("multi_kill").and_then(|target| target.streak.as_ref());
    streak.expect("the game's Multi-kill target").least
}

/// The least kills of a fight in the draft's rules of Battlefield 6.
fn bf6_kills(harness: &egui_kittest::Harness<'_, super::State>) -> u32 {
    least_kills(&harness.state().page().settings().auto_clips, &bf6())
}

/// Types `words` into the least kills' number and takes them with Enter.
fn type_kills(harness: &mut egui_kittest::Harness<'_, super::State>, words: &str) {
    press(harness, Role::TextInput, LEAST_KILLS);
    harness.run_settled();
    harness.get_by_role_and_label(Role::TextInput, LEAST_KILLS).type_text(words);
    harness.run_settled();
    harness.key_press(egui::Key::Enter);
    harness.run_settled();
}

/// Presses the least kills' minus or plus button.
fn step_kills(harness: &mut egui_kittest::Harness<'_, super::State>, sign: &str) {
    press(harness, Role::Button, sign);
    harness.run_settled();
}

/// The badge of Battlefield 6's REDSEC fact.
const NO_REDSEC: &str = "No REDSEC";

/// Battlefield 6's page says that REDSEC is not supported, offers the Kill target beside a
/// Multi-kill target, and that one takes the least kills of a fight as a number the user steps or
/// types, which reaches the draft and the file. THE FINALS has the number and no note;
/// Counter-Strike 2 keeps its tiers.
#[test]
fn battlefield_6_notes_redsec_and_its_multi_kill_takes_the_least_kills_of_a_fight() {
    let scratch = Scratch::new("games-bf6");
    let mut harness = fight_games(&scratch, AREA);
    open_game(&mut harness, "Battlefield 6");
    let note = NO_REDSEC;
    let line = harness.get_by_role_and_label(Role::Label, note).rect();
    let banner = harness.get_by_role_and_label(Role::Image, "Battlefield 6's banner").rect();
    let targets = harness.get_by_role_and_label(Role::Label, "Clip targets").rect();
    assert!(line.top() > banner.bottom() && line.bottom() < targets.top(), "{line:?}");
    assert!(line.height() <= 24.0, "one badge, no paragraph: {line:?}");
    // Both targets, as shipped: a kill alone makes no clip, a fight of two does.
    assert!(!is_on(&harness, "Kill On") && is_on(&harness, "Multi-kill On"));
    assert!(!has(&harness, Role::Button, "2K"), "no tiers in a game without rounds");
    assert_eq!(bf6_kills(&harness), 2);
    let (less, more) = KILL_SIGNS;
    step_kills(&mut harness, more);
    step_kills(&mut harness, more);
    assert_eq!(bf6_kills(&harness), 4, "two steps up");
    let finals =
        least_kills(&harness.state().page().settings().auto_clips, &GameId::new("the-finals"));
    assert_eq!(finals, 2, "the game's own rule, no other game's");
    step_kills(&mut harness, less);
    assert_eq!(bf6_kills(&harness), 3, "one step down");
    // Above the tiers' five, typed.
    type_kills(&mut harness, "12");
    assert_eq!(bf6_kills(&harness), 12);
    press(&mut harness, Role::Switch, "Kill On");
    settle(&mut harness);
    let file = saved(&scratch).auto_clips;
    assert_eq!(least_kills(&file, &bf6()), 12, "saved");
    let table = rules::table(&file, &bf6());
    assert!(is_target_on(&table, "kill"), "the Kill target beside it");
    assert!(is_target_on(&table, "multi_kill"));
    shot(&mut harness, "game-bf6-wide");
    // A count past the range stops at its top.
    type_kills(&mut harness, "99");
    assert_eq!(bf6_kills(&harness), 30, "the range's top");
    assert_eq!(clip_check::untold_elisions(&mut harness), Vec::<String>::new(), "nothing cut");

    show_page(&mut harness, Page::Games);
    open_game(&mut harness, "THE FINALS");
    assert!(!has(&harness, Role::Label, note), "THE FINALS has no such badge");
    assert!(has(&harness, Role::Button, more), "its fights count too");
    assert!(has(&harness, Role::Switch, "Multi-kill On"), "kills make its multi-kill");
    shot(&mut harness, "game-finals-wide");
    show_page(&mut harness, Page::Games);
    open_cs2(&mut harness);
    assert!(has(&harness, Role::Button, "2K") && has(&harness, Role::Button, "Ace"));
    assert!(!has(&harness, Role::Button, more), "a round has tiers");
    assert!(!has(&harness, Role::Label, note));
    shot(&mut harness, "game-cs2-wide");
}

/// The same page on a card too narrow for the Condition column (UL-12): the badges stay inside
/// the page and the least kills stand under the Multi-kill label, clear of it and of the
/// seconds beside it.
#[test]
fn battlefield_6s_badge_and_least_kills_fit_a_narrow_page() {
    let scratch = Scratch::new("games-bf6-narrow");
    let size = vec2(560.0, 900.0);
    let mut harness = fight_games(&scratch, size);
    open_game(&mut harness, "Battlefield 6");
    let line = harness.get_by_role_and_label(Role::Label, NO_REDSEC).rect();
    assert!(line.left() >= 0.0 && line.right() <= size.x, "inside the page: {line:?}");
    let row = harness.get_by_role_and_label(Role::Label, "Multi-kill").rect();
    let less = harness.get_by_role_and_label(Role::Button, KILL_SIGNS.0).rect();
    let before = harness.get_by_role_and_label(Role::ComboBox, "Multi-kill Before").rect();
    assert!(row.contains_rect(less), "in the target's row: {less:?} in {row:?}");
    assert!(!less.intersects(before), "clear of the seconds: {less:?} {before:?}");
    step_kills(&mut harness, KILL_SIGNS.1);
    assert_eq!(bf6_kills(&harness), 3);
    assert_eq!(clip_check::untold_elisions(&mut harness), Vec::<String>::new(), "nothing cut");
    shot(&mut harness, "game-bf6-narrow");
}

/// The banner in a narrow window: the state's words give way with an ellipsis and a tooltip, so its
/// words, its chips, Remove and the (i) stay clear of the pill at the right, and the picture chip
/// above the pill shares its right edge.
#[test]
fn the_banner_state_gives_way_to_the_pill_in_a_narrow_window() {
    let scratch = Scratch::new("games-banner-narrow");
    let mut harness = harness(&scratch, settings(), vec2(560.0, 900.0));
    show_page(&mut harness, Page::Games);
    open_cs2(&mut harness);
    let rect = |role, label: &str| harness.get_by_role_and_label(role, label).rect();
    let switch = rect(Role::Switch, "Auto clips in this game");
    let pill = rect(Role::Label, "Auto clips in this game");
    let detection = rect(Role::Button, &how_made("Counter-Strike 2"));
    let remove = rect(Role::Button, "Remove the integration of Counter-Strike 2");
    assert!(detection.right() < pill.left(), "the (i) {detection:?} before the pill {pill:?}");
    assert!(remove.right() < detection.left(), "Remove {remove:?} before the (i)");
    let chip = rect(Role::Label, "Game events, on");
    assert!(chip.right() < remove.left(), "the chip {chip:?} before Remove");
    let chip = rect(Role::Button, "Choose picture of Counter-Strike 2");
    // The pill's right edge: the switch, the pill's 14 px padding and its 1 px line.
    let edge = switch.right() + 14.0 + 1.0;
    assert!((chip.right() - edge).abs() < 0.5, "chip {chip:?} on the pill's edge {edge}");
    assert_eq!(clip_check::untold_elisions(&mut harness), Vec::<String>::new(), "nothing cut");
    shot(&mut harness, "game-banner-narrow");
}

/// A game with a match report shows the card "Match data" with its switch, what the switch does and
/// what the held match costs, and the switch saves; a game without one has no such card.
#[test]
fn a_game_with_a_match_report_shows_its_switch_and_words_and_saves_the_choice() {
    use crate::logic::integrations::report;
    use bsp_model::settings::{BufferStorage, RateControl};
    use bsp_model::units::Bitrate;

    let scratch = Scratch::new("games-report-none");
    let mut plain = games(&scratch);
    open_cs2(&mut plain);
    let reported = plain.query_all_by_role(Role::Switch).any(|node| {
        node.accesskit_node().label().is_some_and(|label| label.starts_with("Match data"))
    });
    assert!(!reported, "CS2 has no report");
    drop(plain);

    let _report = report::test_game::with_report("cs2");
    let scratch = Scratch::new("games-report");
    let mut settings = settings();
    settings.recording.buffer_storage = BufferStorage::Ssd;
    settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(40));
    let mut harness = harness(&scratch, settings, AREA);
    show_page(&mut harness, Page::Games);
    open_cs2(&mut harness);
    let profile = bsp_games::catalog().by_id(&cs2()).cloned().unwrap();
    let words = report::words(&profile, harness.state().page().settings()).unwrap();
    assert_eq!(words.row, "Match data from Acme");
    assert!(words.disk.starts_with("Holds the match on the SSD"), "{}", words.disk);
    assert!(words.disk.contains("\u{a0}GB for 75\u{a0}min."), "{}", words.disk);
    let switch = harness.get_by_role_and_label(Role::Switch, &words.row);
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::True), "on until switched off");
    let switch = switch.rect();
    let hint = harness.get_by_role_and_label(Role::Label, &words.hint).rect();
    let disk = harness.get_by_role_and_label(Role::Label, &words.disk).rect();
    let modes = harness.get_by_role_and_label(Role::Switch, "Deathmatch").rect();
    assert!(switch.bottom() <= hint.top() && hint.bottom() <= disk.top(), "{hint:?} {disk:?}");
    assert!(disk.bottom() < modes.top(), "before the match modes: {disk:?} {modes:?}");
    assert_eq!(clip_check::untold_elisions(&mut harness), Vec::<String>::new(), "nothing cut");
    shot(&mut harness, "game-match-report");

    press(&mut harness, Role::Switch, &words.row);
    settle(&mut harness);
    assert!(!saved(&scratch).integrations.report_on(&cs2(), true), "the switch saved");
    let switch = harness.get_by_role_and_label(Role::Switch, &words.row);
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False));
}

/// VALORANT's banner names where its sources run and has one chip per source, each with its state
/// in words; the (i) lists every source with what it delivers, when and where, and the HUD's
/// elements. With Riot match data off, the kinds only Riot states read muted and say what they need
/// (Knife kill); switched on, the chips turn, the HUD rests and Knife kill reads as any target.
#[test]
fn valorant_names_its_sources_and_a_target_says_it_needs_riot_match_data() {
    const NAMES: [&str; 3] = ["HUD", "Game log", "Riot match data"];
    const NEEDS: &str = "Needs Riot match data";
    let scratch = Scratch::new("games-valorant-report");
    let mut harness = games(&scratch);
    open_game(&mut harness, "VALORANT");
    assert!(has(&harness, Role::Label, "On this PC"), "the report is off by default");
    assert_eq!(chips(&harness, &NAMES), ["HUD, on", "Game log, on", "Riot match data, off"]);
    let knife = harness.get_by_role_and_label(Role::Label, "Knife kill").rect();
    // Knife kill's hint, among those of every kind only Riot states.
    let hints: Vec<egui::Rect> = harness
        .query_all_by_role(Role::Label)
        .filter(|node| node.accesskit_node().value().as_deref() == Some(NEEDS))
        .map(|node| node.rect())
        .collect();
    // A row's label node is the whole row: the hint stands inside Knife kill's.
    let under = |hint: &egui::Rect| knife.contains_rect(*hint);
    assert!(hints.iter().any(under), "Knife kill needs Riot: {hints:?}");
    assert!(hints.len() > 1, "Clutch and the rest too: {hints:?}");
    assert!(!has(&harness, Role::Label, "Kill feed"), "the list waits behind the (i)");
    // Clip targets: a second line only where it says more than its label.
    for gone in ["Every single kill", "A kill with the knife", "Your kill that opens a round"] {
        assert!(!shows(&harness, gone), "{gone}");
    }
    open_how_made(&mut harness, "VALORANT");
    assert_eq!(
        list_rows(&harness),
        [
            "HUD: On",
            "Kill feed, top right: Kills, deaths",
            "Kill banner, below the crosshair: When a kill landed",
            "Spectator prompt, bottom left: Pauses while you are out",
            "Game log: On",
            "Riot match data: Off",
        ]
    );
    assert!(shows(&harness, "Your kills and deaths, live. On this PC."));
    assert!(shows(&harness, "after each match. Online from Riot."));
    assert!(!has(&harness, Role::TextInput, PORT), "the port is the gallery's");
    shot(&mut harness, "game-valorant-list");
    harness.key_press(egui::Key::Escape);
    harness.run_settled();

    let profile = bsp_games::catalog().by_id(&GameId::new("valorant")).cloned().unwrap();
    let words =
        crate::logic::integrations::report::words(&profile, harness.state().page().settings());
    let row = words.expect("VALORANT's report has its card").row;
    assert_eq!(row, "Match data from Riot");
    press(&mut harness, Role::Switch, &row);
    settle(&mut harness);
    let lead = harness.get_by_role_and_label(Role::Label, "Partly online").rect();
    assert!(lead.left() >= 0.0 && lead.right() <= AREA.x, "inside the page: {lead:?}");
    assert_eq!(chips(&harness, &NAMES), ["Riot match data, on", "Game log, on", "HUD, paused"]);
    assert!(!has(&harness, Role::Label, NEEDS), "Riot states the knife kill");
    assert!(shows(&harness, "You won a round as your team's last player alive"), "Clutch");
    open_how_made(&mut harness, "VALORANT");
    let rows = list_rows(&harness);
    assert_eq!(rows.first().map(String::as_str), Some("Riot match data: On"));
    assert!(rows.contains(&"HUD: Paused".to_owned()), "{rows:?}");
    shot(&mut harness, "game-valorant-report");
}

/// The same structure on every game: THE FINALS and CS2 show where their sources run, their chips
/// and the same list behind the (i); THE FINALS with its HUD elements, CS2 with its game events.
#[test]
fn the_finals_and_cs2_show_their_sources_as_valorant_does() {
    let scratch = Scratch::new("games-sources");
    let mut harness = games(&scratch);
    open_game(&mut harness, "THE FINALS");
    assert!(has(&harness, Role::Label, "On this PC"));
    assert_eq!(chips(&harness, &["HUD"]), ["HUD, on"]);
    shot(&mut harness, "game-finals-sources");
    open_how_made(&mut harness, "THE FINALS");
    assert_eq!(
        list_rows(&harness),
        [
            "HUD: On",
            "Event banner, below the crosshair: Kills, assists, revives",
            "Kill marker, around the crosshair: When a kill landed",
            "Respawn bar, bottom right: Pauses while you are out",
        ]
    );
    assert!(shows(&harness, "Your kills, assists and revives, live. On this PC."));
    shot(&mut harness, "game-finals-list");
    harness.key_press(egui::Key::Escape);
    harness.run_settled();
    press(&mut harness, Role::Switch, "Auto clips in this game");
    harness.run_settled();
    assert!(has(&harness, Role::Label, "Auto clips off"));
    assert_eq!(chips(&harness, &["HUD"]), ["HUD, off"], "the state in words, not the dot alone");

    show_page(&mut harness, Page::Games);
    open_cs2(&mut harness);
    assert_eq!(chips(&harness, &["Game events"]), ["Game events, on"]);
    open_how_made(&mut harness, "Counter-Strike 2");
    assert_eq!(list_rows(&harness), ["Game events: On"]);
    assert!(shows(&harness, "Your kills, deaths, rounds and wins, live. On this PC."));
    shot(&mut harness, "game-cs2-list");
}

/// The setting for every game sits in the gallery's head: its Detection opens the integration port,
/// with no verdict notes, and a game's (i) has no port.
#[test]
fn the_port_sits_in_the_gallerys_head_and_not_on_a_game() {
    let scratch = Scratch::new("games-detection");
    let mut harness = games(&scratch);
    open_detection(&mut harness);
    assert!(has(&harness, Role::TextInput, PORT), "the port");
    let notes = harness.query_all_by_role(Role::Switch).filter(|node| {
        node.accesskit_node().label().is_some_and(|label| label.contains("choices"))
    });
    assert_eq!(notes.count(), 0, "no verdict notes switch");
    shot(&mut harness, "games-detection");
    harness.key_press(egui::Key::Escape);
    harness.run_settled();
    open_cs2(&mut harness);
    assert!(!has(&harness, Role::Button, DETECTION), "the gallery's own");
    open_how_made(&mut harness, "Counter-Strike 2");
    assert!(has(&harness, Role::ListItem, "Game events: On"), "the (i) lists CS2's source");
    assert!(!has(&harness, Role::TextInput, PORT), "no port on a game");
}

/// Saves `name` when `BSP_SHOTS` names a folder.
fn shot(harness: &mut egui_kittest::Harness<'_, super::State>, name: &str) {
    harness.run_settled();
    let picture = ui_theme::test_support::shots::save(harness, name);
    assert!(picture.is_ok(), "{name}: {picture:?}");
}
