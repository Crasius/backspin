//! The map of the window for whoever writes an add-on: every screen of the app with the areas
//! (`backspin_contract::area`) and the places (`gallery::place`) that are on it, and where.
//!
//! Add-ons that stand at every place are in the app, and the walk goes to each of them. Where one
//! is comes out of the frame: an area from the mark the app leaves as it draws it
//! (`ui_theme::surfaces`), a place from the words the add-on has there. So an area that is no more
//! drawn, or a place that shows nothing, ends the test.
//!
//! With `BSP_SHOTS` set each screen is written there ([`pictured`]), and `scripts/catalog.py` makes the
//! map of the documentation from them.

use std::sync::Arc;

use backspin_contract::area;
use bsp_ipc::Notice;
use bsp_model::control::{DeviceInfo, MicLevel};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_model::time::{ManualClock, TimeSpan};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, Rect, Vec2, pos2, vec2};
use egui_kittest::kittest::Queryable;
use gallery::place::{self, GAME, Place, Places, Posting};
use ui_library::logic::filter::Filter;
use ui_player::{Player, PlayerState};
use ui_theme::surfaces;

use super::host_walkthrough::{click, of_game, press};
use super::pictured::{self, Part, Screen, card, painted, rest};
use super::scenery::SECONDS;
use super::settings_shots::FOLDER;
use super::shots_walkthrough::pick_tiles;
use super::viewer_walkthrough::viewer_shown;
use super::{Stage, World};
use crate::app::frame::QUICK_SETTINGS;
use crate::app::nav::{Page, Section};
use crate::app::ui_state::UiState;

const SIZE: Vec2 = vec2(1500.0, 920.0);
/// Of the settings: a row and its control at the other end are seen together.
const SETTINGS: Vec2 = vec2(1100.0, 920.0);

/// The app with the add-ons at every place.
fn open(world: World, left: &UiState) -> (Stage, Arc<ManualClock>) {
    let team = |stage: bsp_addon_stage::Stage| {
        let stage = stage.with::<Places>("team", "Team pages", "users").by_somebody_else();
        stage.with::<Posting>("posting", "Posting", "megaphone").by_somebody_else()
    };
    pictured::open(world, (left, SIZE), team)
}

/// What the walk found.
#[derive(Default)]
struct Map {
    areas: Vec<&'static str>,
    places: Vec<&'static str>,
}

impl Map {
    /// Notes the screen `id`, called `title`: the areas in `areas` that are on it, and `places`,
    /// each looked for in an area, or in the whole window (`""`).
    fn screen(
        &mut self,
        stage: &mut Stage,
        (id, title): (&str, &str),
        areas: &[&str],
        places: &[(&'static str, &str)],
    ) {
        stage.harness.step();
        let ctx = &stage.harness.ctx;
        let is_asked =
            |name: &str| areas.iter().any(|asked| *asked == name || area::is_inside(name, asked));
        let own = area::ALL.iter().filter(|own| is_asked(own.name));
        let drawn: Vec<_> =
            own.filter_map(|own| Some((own, surfaces::area(ctx, own.name)?))).collect();
        self.areas.extend(drawn.iter().map(|(own, _)| own.name));
        let stood: Vec<_> = places
            .iter()
            .map(|(call, within)| {
                let place = place::ALL.iter().find(|place| place.call == *call).expect(call);
                let room = surfaces::area(ctx, within).unwrap_or(ctx.content_rect());
                (place, stands(stage, place, room))
            })
            .collect();
        self.places.extend(places.iter().map(|(call, _)| *call));
        let part = |(place, rect): &(&'static Place, Rect)| Part {
            call: place.call,
            title: place.title,
            rect: *rect,
        };
        let parts = stood.iter().map(part).collect();
        Screen { id, title, of: None, areas: drawn, parts }.keep(stage);
    }
}

/// Where in `room` the add-on stands at `place`: around all its words, and the control they name at the
/// end of their row.
fn stands(stage: &Stage, place: &Place, room: Rect) -> Rect {
    let found = place.words.iter().map(|words| {
        let topmost = |all: Vec<Rect>| {
            let here = all.into_iter().filter(|rect| room.intersects(*rect));
            here.min_by(|a, b| a.top().total_cmp(&b.top()))
        };
        let named = || stage.harness.query_all_by_label(words).map(|node| node.rect());
        let found = topmost(painted(stage, words)).or_else(|| topmost(named().collect()));
        let found =
            found.unwrap_or_else(|| panic!("`{}` shows nothing that says `{words}`", place.call));
        let in_its_row = named().filter(|rect| found.y_range().contains(rect.center().y));
        in_its_row.fold(found, Rect::union)
    });
    found.reduce(Rect::union).expect("a place in the window has words")
}

fn the_library(map: &mut Map, stage: &mut Stage) {
    rest(stage);
    let places = [
        ("page", ""),
        ("status", ""),
        ("rail", "backspin/library/rail"),
        ("wall_tool", ""),
        ("wall_head", ""),
        ("wall", ""),
        ("card", ""),
    ];
    map.screen(stage, ("library", "The library"), &["backspin/library"], &places);

    click(stage, Role::Tab, "Season");
    rest(stage);
    map.screen(stage, ("page", "A page of an add-on"), &[], &[("page", "")]);
    click(stage, Role::Tab, "Clips");

    let line = stage.harness.get_by_label_contains("Nova Quill, 4").rect();
    stage.click_at(line.center(), egui::PointerButton::Primary);
    rest(stage);
    let title = "The clips of a line in the list";
    map.screen(stage, ("library-line", title), &["backspin/library"], &[("shown_head", "")]);
    let all = stage.harness.get_by_label_contains("All clips").rect();
    stage.click_at(all.center(), egui::PointerButton::Primary);

    press(stage, Modifiers::COMMAND, Key::K);
    stage.harness.event(Event::Text("film".to_owned()));
    stage.settle();
    map.screen(stage, ("commands", "The command search"), &[], &[("command", "")]);
    press(stage, Modifiers::NONE, Key::Escape);
}

fn the_menus_of_the_library(map: &mut Map, stage: &mut Stage) {
    let clip = card(stage, "Four in a row").center();
    stage.click_at(clip, egui::PointerButton::Secondary);
    let places = [("clip_menu", ""), ("clip_entries", "")];
    map.screen(stage, ("clip-menu", "The menu of a clip"), &[], &places);
    press(stage, Modifiers::NONE, Key::Escape);

    let heading = painted(stage, "Old Mill").into_iter().next_back().expect("a group");
    stage.click_at(heading.center(), egui::PointerButton::Secondary);
    map.screen(stage, ("group-menu", "The menu of a group"), &[], &[("group_menu", "")]);
    press(stage, Modifiers::NONE, Key::Escape);

    pick_tiles(stage, &[1, 2, 3]);
    rest(stage);
    let areas = ["backspin/library/selection"];
    map.screen(stage, ("selection", "Selected clips"), &areas, &[]);
    press(stage, Modifiers::NONE, Key::Escape);

    assert!(stage.harness.state_mut().library.open_details(ClipId::from_u128(1)));
    rest(stage);
    let areas = ["backspin/library"];
    let places = [("clip_details", "backspin/library/details")];
    map.screen(stage, ("details", "The details of a clip"), &areas, &places);
    click(stage, Role::Button, "Close details");
}

fn the_player(map: &mut Map, stage: &mut Stage) {
    stage.harness.get_by_label_contains("Last stand at the mill,").click();
    viewer_shown(stage);
    stage.until("the strip", |app| app.stage.editor().held_strips() > 0);
    stage.harness.key_press(Key::T);
    rest(stage);
    let timeline = "backspin/player/timeline";
    let places = [
        ("player_details", "backspin/player/details"),
        ("moments", timeline),
        ("lane", timeline),
        ("overlay", "backspin/player/picture"),
    ];
    map.screen(stage, ("player", "The player"), &["backspin/player"], &places);

    click(stage, Role::Tab, "Round by round");
    rest(stage);
    let places = [("player_panel", "backspin/player")];
    map.screen(stage, ("player-panel", "A panel beside the player"), &["backspin/player"], &places);
    click(stage, Role::Tab, "Details");

    click(stage, Role::Button, "Speed settings");
    rest(stage);
    let places = [("overlay", "backspin/player/picture")];
    map.screen(stage, ("layer", "A layer in the overlay editor"), &["backspin/player"], &places);
    click(stage, Role::Button, "Back to clip details");

    stage.harness.key_press(Key::E);
    stage.until("Trim", |app| app.stage.editor().mode() == ui_editor::Mode::Trim);
    stage.until("its strip", |app| app.stage.editor().held_strips() > 0);
    rest(stage);
    let places = [("moments", "backspin/trim/timeline"), ("lane", "backspin/trim/timeline")];
    map.screen(stage, ("trim", "Trim"), &["backspin/trim"], &places);
    press(stage, Modifiers::NONE, Key::Escape);
}

fn full_screen(map: &mut Map, stage: &mut Stage, clock: &ManualClock) {
    click(stage, Role::Button, "Full screen");
    stage.move_to(pos2(720.0, 400.0));
    stage.harness.run_steps(2);
    map.screen(stage, ("full-screen", "Full screen"), &["backspin/full-screen"], &[]);

    stage.harness.key_press(Key::Space);
    let is_running =
        |player: &Player| player.state() == PlayerState::Playing && !player.waits_for_picture();
    stage.until("the clip to play", |app| is_running(app.stage.editor().player()));
    clock.advance(TimeSpan::from_secs(SECONDS));
    let has_ended = |stage: &Stage| stage.harness.query_by_label("Replay").is_some();
    stage.run_just_until(has_ended);
    map.screen(stage, ("clip-end", "The end of a clip"), &["backspin/full-screen"], &[]);
    press(stage, Modifiers::NONE, Key::Escape);
    press(stage, Modifiers::NONE, Key::Escape);
}

fn the_notes(map: &mut Map, stage: &mut Stage) {
    click(stage, Role::Button, QUICK_SETTINGS.get());
    rest(stage);
    let places = [("quick", "backspin/quick")];
    map.screen(stage, ("quick-settings", "The quick settings"), &["backspin/quick"], &places);
    press(stage, Modifiers::NONE, Key::Escape);

    let now = stage.harness.ctx.input(|input| input.time);
    let app = stage.harness.state_mut();
    app.toasts.saved(now, "Clip saved.", None, ClipId::from_u128(1));
    stage.harness.run_steps(2);
    map.screen(stage, ("saved", "The note about a saved clip"), &["backspin/saved"], &[]);
    stage.harness.get_by_role_and_label(Role::Button, "Dismiss").click();
    stage.settle();
}

fn the_settings(map: &mut Map, stage: &mut Stage) {
    let headset =
        DeviceInfo { id: "headset".to_owned(), name: "Headset".to_owned(), is_default: true };
    for (section, id) in [
        (Section::Recording, "recording"),
        (Section::Audio, "audio"),
        (Section::Keys, "keys"),
        (Section::Storage, "storage"),
        (Section::Export, "export"),
        (Section::General, "general"),
        (Section::About, "about"),
    ] {
        stage.open(Page::Settings(section));
        let page = &mut stage.harness.state_mut().settings;
        page.on_notice(&Notice::AudioDevices(vec![headset.clone()]));
        page.on_notice(&Notice::MicLevel(MicLevel::from_peak(0.024)));
        stage.until("the page", |app| !app.settings.is_loading());
        rest(stage);
        let area = format!("backspin/settings/{id}");
        let title = format!("The settings page {}", section.label());
        map.screen(stage, (&format!("settings-{id}"), &title), &[&area], &[]);
    }
    stage.open(Page::Settings(Section::Games));
    of_game(stage, GAME);
    rest(stage);
    let title = "The settings page of a game";
    map.screen(stage, ("settings-game", title), &["backspin/settings/games"], &[]);
    click(stage, Role::Tab, "Ranked");
    rest(stage);
    let title = "The tab of an add-on on the settings page of a game";
    map.screen(stage, ("settings-game-tab", title), &[], &[("game_settings", "")]);

    click(stage, Role::Button, "Sharing");
    rest(stage);
    let title = "A settings page of an add-on";
    map.screen(stage, ("settings-of-an-add-on", title), &[], &[("settings_page", "")]);
    stage.open(Page::Addons);
    click(stage, Role::Button, "Details of Posting");
    click(stage, Role::Button, "Open");
    rest(stage);
    let title = "The settings of an add-on from a struct";
    map.screen(stage, ("settings-from-a-struct", title), &[], &[("settings", "")]);
    stage.open(Page::Library);
}

#[test]
fn every_area_and_every_place_is_somewhere_in_the_window() {
    let mut map = Map::default();
    let game = Filter { game: Some(GameId::new(GAME)), ..Filter::default() };
    let left = UiState { library_rail: true, library: game, ..UiState::default() };
    let world = World::new("map");
    pictured::write_clips(&world);
    let (mut stage, clock) = open(world, &left);
    the_library(&mut map, &mut stage);
    the_menus_of_the_library(&mut map, &mut stage);
    the_player(&mut map, &mut stage);
    full_screen(&mut map, &mut stage, &clock);
    the_notes(&mut map, &mut stage);
    drop(stage);

    // It says where its clips go.
    let mut settings = Settings::default();
    settings.storage.clips_folder = Some(FOLDER.into());
    let world = World::new("map-new");
    world.write_settings(&settings);
    let new = UiState { setup_seen: false, library_rail: true, ..UiState::default() };
    let (mut stage, _) = open(world, &new);
    for way in ["Continue", "Next", "Next", "Next"] {
        click(&mut stage, Role::Button, way);
    }
    rest(&mut stage);
    let title = "The first start";
    map.screen(&mut stage, ("first-start", title), &[], &[("first_start", "")]);
    click(&mut stage, Role::Button, "Skip");
    rest(&mut stage);
    let title = "The library without a clip";
    map.screen(&mut stage, ("library-empty", title), &["backspin/library"], &[]);
    stage.harness.set_size(SETTINGS);
    stage.settle();
    the_settings(&mut map, &mut stage);

    let missing = area::ALL.iter().map(|own| own.name).filter(|own| !map.areas.contains(own));
    assert_eq!(missing.collect::<Vec<_>>(), [""; 0], "no screen has these areas");
    // The recorder draws the tray's menu.
    let missing = place::ALL.iter().map(|own| own.call).filter(|own| !map.places.contains(own));
    assert_eq!(missing.collect::<Vec<_>>(), ["tray"], "no screen has these places");
}
