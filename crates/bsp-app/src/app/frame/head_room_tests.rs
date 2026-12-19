//! The library head with the wall's filter (module doc of `super`, Library): the row begins with
//! the app's mark, an image the window drags by, and keeps its drag room at the window's minimum
//! width and at 1280 px while a game and two sub-filters are on, read from the caption the last frame published through the window's own hit test; a
//! sub-filter picked in the app reaches the UI state file and comes back; a press on the head's
//! drag area, which the window takes, closes the open filter; and the filter's shots
//! (`BSP_SHOTS`), with the app's real head over the wall.

use bsp_model::clip::{ClipKind, Facet, FacetKind};
use bsp_model::game::GameId;
use egui::accesskit::Role;
use egui::{Event, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::kittest::Queryable;
use ui_base::platform::hit_test::{self, Hit, WindowFrame};
use ui_library::HEAD_DRAG_ROOM;
use ui_library::logic::filter::{Filter, Pick};
use ui_library::logic::moment::Moment;
use ui_theme::test_support::shots;
use ui_theme::theme::tokens;

use crate::app::MINIMUM_WINDOW;
use crate::app::ui_state::UiState;
use crate::app::walkthrough::{Clip, Stage, WINDOW, World};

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

/// Writes `clip` with the facets of its session.
fn write(world: &World, clip: &Clip, facets: &[(FacetKind, &str)]) {
    clip.seed(&world.scratch.paths(), None, |sidecar| {
        sidecar.facets =
            facets.iter().map(|&(kind, value)| Facet { kind, value: value.to_owned() }).collect();
    });
}

/// Six clips of Counter-Strike 2 on three maps in two modes, thirteen `KovaaK's` runs of twelve
/// scenarios and two clips of THE FINALS.
fn library(world: &World) {
    let (mode, map) = (FacetKind::Mode, FacetKind::Map);
    let (kill, headshot) = ("kill", "headshot");
    let auto = |id: u128| Clip::new(id).kind(ClipKind::Auto);
    let triple = auto(1).counted("multi_kill", 3, 20);
    write(world, &triple, &[(mode, "Premier"), (map, "de_nuke")]);
    write(world, &auto(2).moments(kill, &[12, 30]), &[(mode, "Premier"), (map, "de_nuke")]);
    write(world, &Clip::new(3).moments(headshot, &[8]), &[(mode, "Wingman"), (map, "de_nuke")]);
    write(world, &auto(4).moments(headshot, &[31]), &[(mode, "Premier"), (map, "de_mirage")]);
    write(world, &Clip::new(5).kind(ClipKind::Recording), &[(map, "de_mirage")]);
    write(world, &auto(6).moments(kill, &[5]), &[(mode, "Wingman"), (map, "de_ancient")]);
    for (id, scenario) in (20_u128..).zip(SCENARIOS) {
        let run = Clip::new(id).of("kovaaks", "KovaaK's").days_ago(1);
        write(world, &run.titled(scenario), &[(FacetKind::Scenario, scenario)]);
    }
    let again = Clip::new(40).of("kovaaks", "KovaaK's").days_ago(2).titled(SCENARIOS[0]);
    write(world, &again, &[(FacetKind::Scenario, SCENARIOS[0])]);
    let finals = |id: u128| Clip::new(id).of("the-finals", "THE FINALS").days_ago(2);
    write(world, &finals(50).tagged(&["funny"]), &[]);
    write(world, &finals(51), &[]);
}

fn picked(picks: impl IntoIterator<Item = Pick>) -> Filter {
    let mut filter = Filter::default();
    picks.into_iter().for_each(|pick| filter.pick(pick));
    filter
}

fn facet(kind: FacetKind, value: &str) -> Pick {
    Pick::Facet(Facet { kind, value: value.to_owned() })
}

/// Counter-Strike 2 on `de_nuke` with a kill: a game and two sub-filters.
fn nuke_kills() -> Filter {
    let kills = Pick::Moment(Moment::any("kill"));
    picked([Pick::Game(GameId::new("cs2")), facet(FacetKind::Map, "de_nuke"), kills])
}

/// The app over the library with `filter` kept from its last run, in a window of `size`.
fn started(name: &str, filter: Filter, size: [f32; 2], is_recorder_up: bool) -> Stage {
    let world = World::new(name);
    library(&world);
    world.write_ui_state(&UiState { library: filter, ..UiState::default() });
    if is_recorder_up {
        world.recorder.serve();
    }
    let mut stage = world.start();
    stage.harness.set_size(vec2(size[0], size[1]));
    stage.settle();
    stage
}

/// The widest stretch of the head's centre line that drags the window, in points, and where it
/// starts: what the window's hit test answers from the caption the last frame published.
#[expect(clippy::cast_possible_truncation, reason = "points of a window at most 1280 wide")]
fn widest_drag(width: f32) -> (i32, i32) {
    let regions = ui_base::platform::published_caption().expect("a published title bar");
    let width = width.round() as i32;
    let frame = WindowFrame { is_maximized: false, resize_border: 8, width };
    let y = (tokens::HEADER_HEIGHT / 2.0) as i32;
    let (mut best, mut run) = ((0, 0), 0);
    for x in 0..width {
        run = if hit_test::hit_test(x, y, &regions, frame) == Hit::Caption { run + 1 } else { 0 };
        if run > best.0 {
            best = (run, x + 1 - run);
        }
    }
    best
}

#[test]
fn the_head_keeps_its_drag_room_with_a_game_and_two_sub_filters_on() {
    for is_recorder_up in [true, false] {
        let name = format!("head-room-{is_recorder_up}");
        let mut stage = started(&name, nuke_kills(), MINIMUM_WINDOW, is_recorder_up);
        for size in [MINIMUM_WINDOW, [WINDOW.x, WINDOW.y]] {
            if size != MINIMUM_WINDOW {
                stage.harness.set_size(vec2(size[0], size[1]));
                stage.settle();
            }
            let filter = stage.harness.get_by_role_and_label(Role::Button, "Filter");
            assert_eq!(filter.value().as_deref(), Some("3 active"), "a game and two sub-filters");
            let button = filter.rect();
            assert!(button.width() <= tokens::HEAD_CONTROL + 0.5, "one square: {button:?}");
            // The app's mark stands where the wordmark stood: an image, no control, and the
            // window still drags by it.
            let mark = stage.harness.get_by_role_and_label(Role::Image, "Backspin").rect();
            assert!((mark.left() - tokens::HEAD_PAD).abs() < 0.5, "{mark:?}");
            assert!((mark.width() - 28.0).abs() < 0.5 && (mark.height() - 28.0).abs() < 0.5);
            assert!((mark.center().y - button.center().y).abs() < 0.5, "on the controls' line");
            assert_eq!(crate::app::walkthrough::hit(mark.center()), Hit::Caption);
            assert_eq!(stage.harness.query_all_by_label("Backspin").count(), 1, "no wordmark");
            // The room the mark won went to the drag stretch: the search is its narrowest that
            // keeps the drag room, 202 at the minimum width (the shared page head's gaps gave it
            // 12 more than the 190 of before), and 324 at 1440 by 900.
            let search = button.left() - tokens::GAP_10 - (mark.right() + tokens::GAP_14);
            let expected = if size == MINIMUM_WINDOW { 202.0 } else { 324.0 };
            assert!((search - expected).abs() < 0.5, "the search is {search} at {}", size[0]);
            let (free, from) = widest_drag(size[0]);
            println!(
                "head drag room at {} wide, recorder {is_recorder_up}: {free} from {from}",
                size[0]
            );
            assert!(
                f64::from(free) >= f64::from(HEAD_DRAG_ROOM),
                "{free} points drag the window at {} wide (from x {from})",
                size[0]
            );
            assert!(
                f64::from(from) >= f64::from(button.right()),
                "the room follows the filter: {from}"
            );
            let chips = stage.harness.query_all_by_label_contains("Remove filter ").count();
            assert_eq!(chips, 3, "the active filters show over the wall");
        }
    }
}

/// A sub-filter alone is a change the app keeps: the UI state file takes it, and the next start
/// shows the same wall.
#[test]
fn a_sub_filter_picked_in_the_app_is_written_and_comes_back_after_a_restart() {
    let game = picked([Pick::Game(GameId::new("cs2"))]);
    let mut stage = started("head-kept-sub-filter", game, [WINDOW.x, WINDOW.y], false);
    click_on(&mut stage, Role::Button, "Filter");
    click_on(&mut stage, Role::Button, "Map");
    click_on(&mut stage, Role::MenuItemCheckBox, "de_nuke, 3 clips");
    let file = stage.world.scratch.paths().ui_state_file();
    let kept = |file: &std::path::Path| {
        let written = bsp_store::json_file::load_json::<UiState>(file).value;
        written.library.sub.facet(FacetKind::Map).map(str::to_owned)
    };
    stage.until("the sub-filter in the UI state file", |_| kept(&file).is_some());
    assert_eq!(kept(&file).as_deref(), Some("de_nuke"));
    stage.settle();
    let mut stage = stage.into_world().start();
    stage.settle();
    let filter = stage.harness.get_by_role_and_label(Role::Button, "Filter");
    assert_eq!(filter.value().as_deref(), Some("2 active"), "the game and its map are back");
    let chips = stage.harness.query_all_by_label_contains("Remove filter ").count();
    assert_eq!(chips, 2);
}

/// A primary click at `at`: the pointer's, so no focus ring shows in a shot.
fn click(stage: &mut Stage, at: Pos2) {
    stage.harness.hover_at(at);
    for pressed in [true, false] {
        let button = PointerButton::Primary;
        stage.harness.event(Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    stage.settle();
}

fn click_on(stage: &mut Stage, role: Role, name: &str) {
    let at = stage.harness.get_by_role_and_label(role, name).rect().center();
    click(stage, at);
}

fn shoot(stage: &mut Stage, name: &str) {
    shots::save(&mut stage.harness, name).unwrap();
}

/// The filter's shots: the head at rest, the open filter with a game and its sub-filters, the
/// wall with active filters, a long list with a typed search, and the empty wall.
#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_filter_shots() {
    let size = [WINDOW.x, WINDOW.y];
    let mut stage = started("filter-shots", Filter::default(), size, true);
    shoot(&mut stage, "wall-filters-1-head-at-rest");
    click_on(&mut stage, Role::Button, "Filter");
    click_on(&mut stage, Role::MenuItemCheckBox, "Counter-Strike 2, 6 clips");
    click_on(&mut stage, Role::Button, "Map");
    click_on(&mut stage, Role::MenuItemCheckBox, "de_nuke, 3 clips");
    stage.harness.hover_at(Pos2::new(8.0, 700.0));
    stage.settle();
    shoot(&mut stage, "wall-filters-2-open-with-sub-filters");
    click(&mut stage, Pos2::new(8.0, 700.0));
    assert!(stage.harness.query_by_role_and_label(Role::MenuItemCheckBox, "All maps").is_none());
    shoot(&mut stage, "wall-filters-3-wall-with-active-filters");
    click_on(&mut stage, Role::Button, "Filter");
    click_on(&mut stage, Role::MenuItemCheckBox, "KovaaK's, 13 clips");
    click_on(&mut stage, Role::Button, "Scenario");
    let search = stage
        .harness
        .query_all_by_role(Role::TextInput)
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap();
    search.type_text("vol");
    stage.settle();
    shoot(&mut stage, "wall-filters-4-long-list-typed-search");
    let mut stage = started("filter-shots-narrow", nuke_kills(), MINIMUM_WINDOW, true);
    shoot(&mut stage, "wall-filters-3b-minimum-window");
    let recording = Pick::SavedAs(ClipKind::Recording);
    let none =
        picked([Pick::Game(GameId::new("cs2")), facet(FacetKind::Map, "de_nuke"), recording]);
    let mut stage = started("filter-shots-empty", none, size, true);
    assert!(stage.harness.query_by_label("No clips match").is_some());
    shoot(&mut stage, "wall-filters-5-empty-state");
}

/// Regression: a press outside the filter's popover did not close it. Beside the filter button the
/// head is the window's drag area: the window's hit test answers the caption there, so the system
/// takes the press and egui gets no pointer event. The window procedure counts that press, and the
/// open filter closes on it.
#[test]
fn a_press_on_the_heads_drag_area_closes_the_open_filter() {
    let size = [WINDOW.x, WINDOW.y];
    let mut stage = started("head-press-closes-filter", Filter::default(), size, false);
    let is_open =
        |stage: &Stage| stage.harness.query_all_by_role(Role::MenuItemCheckBox).next().is_some();
    click_on(&mut stage, Role::Button, "Filter");
    assert!(is_open(&stage), "the filter is open");
    let button = stage.harness.get_by_role_and_label(Role::Button, "Filter").rect();
    let beside = Pos2::new(button.right() + 40.0, button.center().y);
    assert_eq!(crate::app::walkthrough::hit(beside), Hit::Caption, "the window's, not egui's");
    // All egui learns of a press there is where the pointer is.
    stage.harness.hover_at(beside);
    stage.harness.run();
    assert!(is_open(&stage), "the pointer over the head closes nothing");
    ui_base::platform::press_caption();
    stage.harness.run();
    assert!(!is_open(&stage), "the press on the head's free part closes the filter");
}
