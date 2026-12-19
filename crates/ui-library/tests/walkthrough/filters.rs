//! The wall's filter: the head with the search and the one filter button, the popover's fields
//! and values (a game, its sub-filters, a long list with its search), the chips over the wall,
//! the empty wall's ways back, the kept filter across a restart of the page, the keyboard alone,
//! the wheel over the hover overlay, and what closes the popover from outside: a press on the
//! wall, the head or the date rail, and the window losing the focus.

use bsp_model::clip::{ClipKind, Facet, FacetKind};
use bsp_model::game::GameId;
use bsp_store::AppPaths;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, TouchPhase, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::Action;
use ui_library::logic::filter::{Field, Filter, Pick};
use ui_library::ui::PAGE_PADDING;

use crate::grid::plain;
use crate::support::{self, App, Clip, Scratch, WINDOW, card_rect, cards, settle};

/// Four clips of Counter-Strike 2 (two on each of two maps, one in Premier, three ways of
/// saving, a triple, a kill and a headshot) and two of THE FINALS (a favourite, a tagged one).
fn library(paths: &AppPaths) {
    let map = FacetKind::Map;
    let auto = ClipKind::Auto;
    Clip::new(1)
        .kind(auto)
        .on(FacetKind::Mode, "Premier")
        .on(map, "de_nuke")
        .valued("multi_kill", 3)
        .write(paths);
    Clip::new(2).on(map, "de_nuke").with(&["kill"]).write(paths);
    Clip::new(3).kind(auto).on(map, "de_mirage").with(&["headshot"]).write(paths);
    Clip::new(4).kind(ClipKind::Recording).on(map, "de_mirage").write(paths);
    Clip::new(5).of("the-finals").favourite().write(paths);
    Clip::new(6).of("the-finals").tagged("funny").write(paths);
}

fn started(scratch: &Scratch) -> Harness<'static, App> {
    let mut harness = support::harness(plain(scratch), WINDOW);
    settle(&mut harness);
    harness
}

fn keeping(scratch: &Scratch, filter: Filter) -> Harness<'static, App> {
    let mut harness = support::harness(App::keeping(scratch, filter), WINDOW);
    settle(&mut harness);
    harness
}

fn picked(picks: impl IntoIterator<Item = Pick>) -> Filter {
    let mut filter = Filter::default();
    picks.into_iter().for_each(|pick| filter.pick(pick));
    filter
}

fn game(id: &str) -> Pick {
    Pick::Game(GameId::new(id))
}

fn map(value: &str) -> Pick {
    Pick::Facet(Facet { kind: FacetKind::Map, value: value.to_owned() })
}

fn button<'h>(harness: &'h Harness<'_, App>, name: &'h str) -> egui_kittest::Node<'h> {
    harness.get_by_role_and_label(Role::Button, name)
}

fn row<'h>(harness: &'h Harness<'_, App>, name: &'h str) -> egui_kittest::Node<'h> {
    harness.get_by_role_and_label(Role::MenuItemCheckBox, name)
}

fn has_row(harness: &Harness<'_, App>, name: &str) -> bool {
    harness.query_by_role_and_label(Role::MenuItemCheckBox, name).is_some()
}

fn open(harness: &mut Harness<'_, App>) {
    button(harness, "Filter").click();
    harness.run();
}

/// Opens the values of the field `name` in the open popover.
fn field(harness: &mut Harness<'_, App>, name: &str) {
    button(harness, name).click();
    harness.run();
}

/// Clicks the value row `name` ("`de_nuke`, 2 clips").
fn value(harness: &mut Harness<'_, App>, name: &str) {
    row(harness, name).click();
    settle(harness);
}

fn press(harness: &mut Harness<'_, App>, key: Key) {
    harness.key_press(key);
    harness.run();
}

/// The clips on the wall, by id (a day's best clip is drawn first, whatever its place).
fn shown_ids(harness: &Harness<'_, App>) -> Vec<u128> {
    let mut ids: Vec<u128> = cards(harness).iter().map(|(clip, _)| clip.as_u128()).collect();
    ids.sort_unstable();
    ids
}

/// The chips over the wall by their words, left to right.
fn chips(harness: &Harness<'_, App>) -> Vec<String> {
    let mut found: Vec<(f32, String)> = harness
        .query_all_by_label_contains("Remove filter ")
        .filter_map(|node| {
            let name = node.accesskit_node().label()?;
            Some((node.rect().left(), name.strip_prefix("Remove filter ")?.to_owned()))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn the_head_holds_the_search_and_one_filter_button() {
    let scratch = Scratch::new("filter-head");
    support::write_clips(&scratch.paths(), 1..=3);
    let harness = started(&scratch);
    let first_tile = card_rect(&harness, 1);
    let above: Vec<String> = harness
        .query_all_by(|node| {
            matches!(node.role(), Role::Heading | Role::Button | Role::TextInput | Role::ComboBox)
        })
        .filter(|node| node.rect().bottom() <= first_tile.top())
        .map(|node| {
            let node = node.accesskit_node();
            let name = node.label().or_else(|| node.placeholder().map(str::to_owned));
            format!("{:?} {}", node.role(), name.unwrap_or_default())
        })
        .collect();
    // The walkthroughs keep the rail closed, so the head offers it.
    let expected = [
        "TextInput Search clips or tags",
        "Button Filter",
        "Button Show collections (Ctrl+B)",
        "Heading Today, 3 clips",
    ];
    assert_eq!(above, expected, "the head's controls and the first day; no chip row at rest");
    // The search is 324 wide where the row has the room; the button stands 10 after it, 34 square,
    // on the head's centre line.
    let filter = button(&harness, "Filter");
    assert_eq!(filter.value().as_deref(), Some("0 active"));
    let square = filter.rect();
    assert!((square.left() - (support::HEAD_LEFT + 324.0 + 10.0)).abs() < 0.5, "{square:?}");
    assert!((square.width() - 34.0).abs() < 0.5 && (square.height() - 34.0).abs() < 0.5);
    assert!((square.center().y - support::HEAD / 2.0).abs() < 0.5, "on the head's centre line");
}

#[test]
fn a_game_and_its_sub_filters_narrow_the_wall_and_another_game_resets_them() {
    let scratch = Scratch::new("filter-narrow");
    library(&scratch.paths());
    let mut harness = started(&scratch);
    open(&mut harness);
    assert!(harness.query_by_role_and_label(Role::Button, "Map").is_none(), "no game, no map");
    assert!(has_row(&harness, "THE FINALS, 2 clips"), "the games' list is open first");
    value(&mut harness, "Counter-Strike 2, 4 clips");
    assert_eq!(shown_ids(&harness), [1, 2, 3, 4]);
    assert!(has_row(&harness, "All games"), "a pick leaves the popover open");
    for sub in ["Mode", "Map", "Moment", "Saved as"] {
        assert!(harness.query_by_role_and_label(Role::Button, sub).is_some(), "{sub} is offered");
    }
    assert!(harness.query_by_role_and_label(Role::Button, "Scenario").is_none(), "no clip has one");
    field(&mut harness, "Map");
    let maps: Vec<String> = harness
        .query_all_by_role(Role::MenuItemCheckBox)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|name| name.contains("de_") || name == "All maps")
        .collect();
    assert_eq!(maps, ["All maps", "de_mirage, 2 clips", "de_nuke, 2 clips"]);
    value(&mut harness, "de_nuke, 2 clips");
    assert_eq!(shown_ids(&harness), [1, 2]);
    field(&mut harness, "Moment");
    assert!(has_row(&harness, "Kills, 3 clips"), "counted over the game's clips, not the map's");
    value(&mut harness, "3K, 1 clip");
    assert_eq!(shown_ids(&harness), [1], "the map and the moment narrow together");
    assert_eq!(chips(&harness), ["Counter-Strike 2", "Map de_nuke", "Moment 3K"]);
    assert_eq!(button(&harness, "Filter").value().as_deref(), Some("3 active"));
    assert_eq!(button(&harness, "Map").value().as_deref(), Some("de_nuke"), "the field's value");
    value(&mut harness, "3K, 1 clip");
    assert_eq!(shown_ids(&harness), [1, 2], "a click on the chosen value takes it back");
    field(&mut harness, "Game");
    value(&mut harness, "THE FINALS, 2 clips");
    assert_eq!(shown_ids(&harness), [5, 6]);
    assert_eq!(chips(&harness), ["THE FINALS"], "the other game drops the sub-filters");
    assert!(harness.query_by_role_and_label(Role::Button, "Map").is_none(), "nothing to offer");
    press(&mut harness, Key::Escape);
    assert!(!has_row(&harness, "All games"), "Escape closes the popover");
    assert!(button(&harness, "Filter").is_focused(), "and gives the focus back");
}

#[test]
fn a_chip_removes_its_filter_and_clear_all_removes_them_together() {
    let scratch = Scratch::new("filter-chips");
    library(&scratch.paths());
    let kept = picked([game("cs2"), map("de_nuke"), Pick::SavedAs(ClipKind::Manual)]);
    let mut harness = keeping(&scratch, kept.clone());
    assert_eq!(shown_ids(&harness), [2]);
    assert_eq!(chips(&harness), ["Counter-Strike 2", "Map de_nuke", "Saved as Clip"]);
    let under_chips = card_rect(&harness, 2).top();
    button(&harness, "Remove filter Saved as Clip").click();
    settle(&mut harness);
    assert_eq!(shown_ids(&harness), [1, 2]);
    assert_eq!(chips(&harness), ["Counter-Strike 2", "Map de_nuke"]);
    button(&harness, "Clear all").click();
    settle(&mut harness);
    assert_eq!(shown_ids(&harness), [1, 2, 3, 4, 5, 6]);
    assert_eq!(chips(&harness), Vec::<String>::new());
    assert!(!harness.state().library.filter().is_scoped());
    assert!(harness.query_by_role_and_label(Role::Button, "Clear all").is_none());
    assert!(card_rect(&harness, 2).top() < under_chips, "the wall takes the row's room back");
    let mut harness = keeping(&scratch, kept);
    button(&harness, "Remove filter Counter-Strike 2").click();
    settle(&mut harness);
    assert_eq!(chips(&harness), Vec::<String>::new(), "the game's chip takes its sub-filters");
    assert_eq!(shown_ids(&harness).len(), 6);
}

#[test]
fn an_empty_wall_names_the_filters_and_drops_one_in_one_click() {
    let scratch = Scratch::new("filter-empty");
    library(&scratch.paths());
    let kept = picked([game("cs2"), map("de_nuke"), Pick::SavedAs(ClipKind::Recording)]);
    let mut harness = keeping(&scratch, kept);
    assert_eq!(shown_ids(&harness), Vec::<u128>::new());
    assert!(harness.query_by_label("No clips match").is_some());
    let detail = "No clip matches Counter-Strike 2, Map de_nuke and Saved as Recording.";
    assert!(harness.query_by_label(detail).is_some(), "it names what narrows the wall");
    for way in ["All maps", "All kinds", "Show all clips"] {
        assert!(harness.query_by_role_and_label(Role::Button, way).is_some(), "{way}");
    }
    assert_eq!(chips(&harness).len(), 3, "the chips stay over the empty wall");
    button(&harness, "All kinds").click();
    settle(&mut harness);
    assert_eq!(shown_ids(&harness), [1, 2], "one click drops the filter that emptied the wall");
    let filter = harness.state().library.filter();
    assert!(filter.is_set(Field::Facet(FacetKind::Map)) && !filter.is_set(Field::SavedAs));
    // No single filter is the cause: only the way back to everything.
    harness.get_by_role(Role::TextInput).focus();
    harness.run();
    harness.get_by_role(Role::TextInput).type_text("no clip says this");
    settle(&mut harness);
    assert!(harness.query_by_role_and_label(Role::Button, "All maps").is_none());
    button(&harness, "Show all clips").click();
    settle(&mut harness);
    assert_eq!(shown_ids(&harness).len(), 6, "every filter and the search are gone");
    let filter = harness.state().library.filter();
    assert!(!filter.is_scoped() && !filter.is_searching(), "{filter:?}");
}

#[test]
fn the_filter_comes_back_after_a_restart_and_an_older_state_still_loads() {
    let scratch = Scratch::new("filter-kept");
    library(&scratch.paths());
    let mut harness = started(&scratch);
    open(&mut harness);
    value(&mut harness, "Counter-Strike 2, 4 clips");
    field(&mut harness, "Saved as");
    value(&mut harness, "Auto clip, 2 clips");
    assert_eq!(shown_ids(&harness), [1, 3]);
    let stored = serde_json::to_string(harness.state().library.filter()).unwrap();
    drop(harness);
    let kept: Filter = serde_json::from_str(&stored).unwrap();
    let harness = keeping(&scratch, kept);
    assert_eq!(shown_ids(&harness), [1, 3], "the same wall after the restart: {stored}");
    assert_eq!(chips(&harness), ["Counter-Strike 2", "Saved as Auto clip"]);
    assert_eq!(button(&harness, "Filter").value().as_deref(), Some("2 active"));
    let before = r#"{"favourites":true,"game":"the-finals","tag":null}"#;
    let harness = keeping(&scratch, serde_json::from_str(before).unwrap());
    assert_eq!(shown_ids(&harness), [5], "a state from before the sub-filters");
    assert_eq!(chips(&harness), ["THE FINALS", "Favourites"]);
}

#[test]
fn the_keyboard_alone_opens_the_filter_picks_and_closes_it() {
    let scratch = Scratch::new("filter-keys");
    library(&scratch.paths());
    let mut harness = started(&scratch);
    button(&harness, "Filter").focus();
    harness.run();
    press(&mut harness, Key::Enter);
    assert!(button(&harness, "Game").is_focused(), "Enter opens it on its first field");
    press(&mut harness, Key::ArrowRight);
    assert!(row(&harness, "All games").is_focused(), "Right goes into the field's values");
    press(&mut harness, Key::ArrowDown);
    assert!(row(&harness, "Counter-Strike 2, 4 clips").is_focused());
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert_eq!(shown_ids(&harness), [1, 2, 3, 4], "Enter picks");
    press(&mut harness, Key::ArrowLeft);
    assert!(button(&harness, "Game").is_focused(), "Left comes back to the field");
    press(&mut harness, Key::ArrowUp);
    assert!(button(&harness, "Clear all filters").is_focused(), "Up wraps to the last row");
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::ArrowDown);
    assert!(button(&harness, "Map").is_focused(), "Down walks the fields: Game, Mode, Map");
    press(&mut harness, Key::Enter);
    assert!(row(&harness, "All maps").is_focused(), "Enter on a field goes into its values");
    press(&mut harness, Key::ArrowDown);
    harness.key_press(Key::Space);
    settle(&mut harness);
    assert_eq!(shown_ids(&harness), [3, 4], "Space picks the first map");
    press(&mut harness, Key::Escape);
    assert!(!has_row(&harness, "All maps"), "Escape closes it");
    assert!(button(&harness, "Filter").is_focused(), "and the focus is back on the button");
    assert_eq!(chips(&harness), ["Counter-Strike 2", "Map de_mirage"]);
}

/// The head's "All tags" list went into the popover: Tag is a field of its own, with or without
/// a game.
#[test]
fn a_tag_is_picked_in_the_popover_and_narrows_with_a_game() {
    let scratch = Scratch::new("filter-tag");
    let paths = scratch.paths();
    library(&paths);
    Clip::new(7).tagged("funny").write(&paths);
    Clip::new(8).tagged("clutch").write(&paths);
    let mut harness = started(&scratch);
    open(&mut harness);
    field(&mut harness, "Tag");
    let tags: Vec<String> = harness
        .query_all_by_role(Role::MenuItemCheckBox)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|name| name != "Favourites")
        .collect();
    assert_eq!(tags, ["All tags", "funny, 2 clips", "clutch, 1 clip"]);
    value(&mut harness, "funny, 2 clips");
    assert_eq!(shown_ids(&harness), [6, 7]);
    assert_eq!(chips(&harness), ["Tag funny"]);
    field(&mut harness, "Game");
    value(&mut harness, "Counter-Strike 2, 6 clips");
    assert_eq!(shown_ids(&harness), [7], "the tag and the game narrow together");
    assert_eq!(button(&harness, "Tag").value().as_deref(), Some("funny"), "the tag stays offered");
    button(&harness, "Remove filter Tag funny").click();
    settle(&mut harness);
    assert_eq!(shown_ids(&harness), [1, 2, 3, 4, 7, 8]);
    let scratch = Scratch::new("filter-no-tag");
    support::write_clips(&scratch.paths(), 1..=2);
    let mut harness = started(&scratch);
    open(&mut harness);
    assert!(harness.query_by_role_and_label(Role::Button, "Tag").is_none(), "no tag, no field");
}

/// Twelve scenarios, the first on two runs.
const SCENARIOS: [&str; 12] = [
    "VT FlyTS Advanced S5",
    "Popcorn Goated",
    "1wall6targets TE",
    "Air Angelic 4 Voltaic",
    "B180 Voltaic Easy",
    "Close Long Strafes Invincible",
    "Ground Plaza Sparky v3",
    "Pasu Voltaic Easy",
    "Smoothbot Voltaic",
    "Tile Frenzy Mini",
    "VT Bounceshot Novice",
    "Whisphere Small Slow",
];

#[test]
fn a_long_list_is_searched_by_typing_and_enter_picks_its_first_row() {
    let scratch = Scratch::new("filter-long");
    let paths = scratch.paths();
    for (at, scenario) in (20_u128..).zip(SCENARIOS) {
        Clip::new(at).of("kovaaks").on(FacetKind::Scenario, scenario).write(&paths);
    }
    Clip::new(40).of("kovaaks").on(FacetKind::Scenario, SCENARIOS[0]).write(&paths);
    support::write_clips(&paths, 1..=2);
    let mut harness = started(&scratch);
    open(&mut harness);
    value(&mut harness, "KovaaK's, 13 clips");
    assert_eq!(harness.query_all_by_role(Role::TextInput).count(), 1, "a short list has no search");
    field(&mut harness, "Scenario");
    let search = harness
        .query_all_by_role(Role::TextInput)
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap();
    assert!(search.is_focused(), "the long list's search takes the keyboard");
    assert!(has_row(&harness, "VT FlyTS Advanced S5, 2 clips"), "the most used first");
    search.type_text("vol");
    harness.run();
    let left: Vec<String> = harness
        .query_all_by_role(Role::MenuItemCheckBox)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|name| name.ends_with("clip") || name.ends_with("clips"))
        .collect();
    let voltaic = [
        "Air Angelic 4 Voltaic, 1 clip",
        "B180 Voltaic Easy, 1 clip",
        "Pasu Voltaic Easy, 1 clip",
        "Smoothbot Voltaic, 1 clip",
    ];
    assert_eq!(left, voltaic, "typing narrows the list, without case");
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert_eq!(shown_ids(&harness), [23], "Enter picks the first row left");
    assert_eq!(chips(&harness), ["KovaaK's", "Scenario Air Angelic 4 Voltaic"]);
}

/// Regression: with the hover overlay open over a tile the wheel did not scroll the wall, as the
/// overlay's layer took it.
#[test]
fn the_wheel_over_the_hover_overlay_scrolls_the_wall_and_closes_the_overlay() {
    let scratch = Scratch::new("filter-wheel");
    support::write_wall(&scratch.paths(), 60, 10);
    let mut harness = support::harness_stepping(plain(&scratch), WINDOW, 1.0 / 60.0);
    settle(&mut harness);
    let (clip, tile) = cards(&harness)[1];
    harness.hover_at(tile.center());
    for _ in 0..60 {
        harness.step();
    }
    let overlay = harness.state().library.overlay().map(|(over, rect, _)| (over, rect));
    assert!(matches!(overlay, Some((over, rect)) if over == clip && rect.contains(tile.center())));
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -120.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    for _ in 0..20 {
        harness.step();
    }
    let moved = tile.top() - card_rect(&harness, clip.as_u128()).top();
    assert!(moved > 60.0, "the wall scrolled under the overlay: {moved} points");
    assert_eq!(harness.state().library.overlay(), None, "it does not stay over another tile");
}

#[test]
fn favourites_a_game_and_the_search_narrow_together_and_escape_clears_the_search() {
    let scratch = Scratch::new("filter-search");
    let paths = scratch.paths();
    Clip::new(1).with(&["kill"]).write(&paths);
    Clip::new(2).with(&["headshot"]).favourite().write(&paths);
    Clip::new(3).of("the-finals").with(&["revive"]).favourite().write(&paths);
    Clip::new(4).of("the-finals").write(&paths);
    let mut harness = started(&scratch);
    open(&mut harness);
    value(&mut harness, "Favourites");
    assert_eq!(shown_ids(&harness), [2, 3], "the starred clips");
    value(&mut harness, "THE FINALS, 2 clips");
    assert_eq!(shown_ids(&harness), [3], "a game and Favourites narrow together");
    button(&harness, "Clear all filters").click();
    settle(&mut harness);
    assert_eq!(shown_ids(&harness), [1, 2, 3, 4], "Clear all in the popover");
    press(&mut harness, Key::Escape);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::F);
    harness.run();
    let search = harness.get_by_role(Role::TextInput);
    assert!(search.is_focused(), "Ctrl+F goes to the search");
    search.type_text("headshot");
    settle(&mut harness);
    assert_eq!(shown_ids(&harness), [2], "a search by event");
    harness.get_by_role(Role::TextInput).focus();
    harness.run();
    harness.key_press(Key::Escape);
    settle(&mut harness);
    assert_eq!(shown_ids(&harness), [1, 2, 3, 4], "Escape clears the search");
    let filter = harness.state().library.filter();
    assert!(!filter.is_scoped() && filter.search.is_empty(), "{filter:?}");
}

fn is_open(harness: &Harness<'_, App>) -> bool {
    harness.query_all_by_role(Role::MenuItemCheckBox).next().is_some()
}

/// Opens the popover as the user does, with a click of the pointer on the filter button.
fn open_by_pointer(harness: &mut Harness<'_, App>) {
    let at = button(harness, "Filter").rect().center();
    crate::states::click_at(harness, at);
    assert!(is_open(harness), "the click on the filter button opens the popover");
}

/// The primary button goes down at `at` and stays down: the frame of the press and the one it
/// asks for, so the release that follows still makes a click of it.
fn press_at(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.hover_at(at);
    harness.drag_at(at);
    harness.step();
    harness.step();
}

fn release_at(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.drop_at(at);
    settle(harness);
}

/// Regression: a press outside the popover did not close it. The popover waited for a finished
/// click (`clicked_elsewhere`), so a press that was held or became a drag left it open.
#[test]
fn a_press_outside_closes_the_popover_before_its_release_and_still_acts() {
    let scratch = Scratch::new("filter-press-outside");
    library(&scratch.paths());
    let mut harness = keeping(&scratch, picked([game("cs2")]));
    let popover_left = button(&harness, "Filter").rect().left();
    // A tile: the press closes the popover, the click still opens the clip.
    let (clip, tile) =
        cards(&harness).into_iter().min_by(|a, b| a.1.left().total_cmp(&b.1.left())).unwrap();
    let on_tile = tile.left_center() + vec2(40.0, 0.0);
    assert!(on_tile.x < popover_left, "not under the popover: {on_tile:?}");
    open_by_pointer(&mut harness);
    press_at(&mut harness, on_tile);
    assert!(!is_open(&harness), "the press on a tile closes it, before the release");
    release_at(&mut harness, on_tile);
    let asked = harness.state_mut().take_actions();
    assert!(asked.contains(&Action::Open(clip)), "the click still opens the clip: {asked:?}");
    // The wall's side padding, where nothing takes a click.
    open_by_pointer(&mut harness);
    let gap = pos2(PAGE_PADDING / 2.0, 450.0);
    press_at(&mut harness, gap);
    assert!(!is_open(&harness), "the press between the tiles closes it");
    release_at(&mut harness, gap);
    // The head's search: it takes the keyboard as on any click.
    open_by_pointer(&mut harness);
    let search = harness.get_by_role(Role::TextInput).rect().center();
    press_at(&mut harness, search);
    assert!(!is_open(&harness), "the press on the search closes it");
    release_at(&mut harness, search);
    assert!(harness.get_by_role(Role::TextInput).is_focused(), "and the search has the keyboard");
    // A chip over the wall: its filter goes with the same click.
    open_by_pointer(&mut harness);
    let remove = button(&harness, "Remove filter Counter-Strike 2").rect();
    assert!(remove.right() < popover_left, "the chip is not under the popover: {remove:?}");
    press_at(&mut harness, remove.center());
    assert!(!is_open(&harness), "the press on a chip closes it");
    release_at(&mut harness, remove.center());
    assert_eq!(chips(&harness), Vec::<String>::new(), "and the chip removed its filter");
}

/// A press on the date rail starts a drag, which never becomes a click.
#[test]
fn a_drag_on_the_date_rail_closes_the_popover_and_scrolls_the_wall() {
    let scratch = Scratch::new("filter-press-rail");
    let paths = scratch.paths();
    support::write_wall(&paths, 60, 120);
    let mut harness = started(&scratch);
    let rail = harness.get_by_role_and_label(Role::ScrollBar, "Jump to a date").rect();
    let first = |harness: &Harness<'_, App>| cards(harness)[0].0.as_u128();
    assert_eq!(first(&harness), 1, "the wall starts at its top");
    open_by_pointer(&mut harness);
    let from = rail.center_top() + vec2(0.0, 40.0);
    press_at(&mut harness, from);
    assert!(!is_open(&harness), "the press on the rail closes it");
    let to = rail.center_bottom() - vec2(0.0, 40.0);
    // The wall follows the held thumb, so the frames are counted, not run until they rest.
    harness.hover_at(to);
    harness.run_steps(8);
    release_at(&mut harness, to);
    assert!(first(&harness) > 30, "the drag scrolled the wall: {}", first(&harness));
    assert!(!is_open(&harness));
}

#[test]
fn a_press_in_the_popover_or_on_its_button_keeps_it_and_a_lost_focus_closes_it() {
    let scratch = Scratch::new("filter-press-inside");
    library(&scratch.paths());
    let mut harness = started(&scratch);
    open_by_pointer(&mut harness);
    let inside = button(&harness, "Game").rect().center();
    press_at(&mut harness, inside);
    assert!(is_open(&harness), "a press in the popover");
    release_at(&mut harness, inside);
    assert!(is_open(&harness), "and its release");
    // The button toggles on its click: the press must not close what the click would reopen.
    let owner = button(&harness, "Filter").rect().center();
    press_at(&mut harness, owner);
    assert!(is_open(&harness), "a press on the filter button");
    release_at(&mut harness, owner);
    assert!(!is_open(&harness), "its click closes the popover");
    harness.run();
    assert!(!is_open(&harness), "and it stays closed");
    // The user goes to another window.
    open_by_pointer(&mut harness);
    harness.input_mut().focused = false;
    harness.run();
    assert!(!is_open(&harness), "the window lost the focus");
    harness.input_mut().focused = true;
    harness.run();
    assert!(!is_open(&harness), "coming back does not reopen it");
    open_by_pointer(&mut harness);
}
