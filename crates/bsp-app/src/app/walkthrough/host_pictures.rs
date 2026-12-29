//! Pictures of the app as the prototype is: the invented library of `tools/demo-library`, the real
//! host and every shipped add-on, in the dark and the light look at 1440 by 900. They exist for the
//! eye; what they show is asserted by `host_circle` and `host_walkthrough`.
//!
//! `BACKSPIN_PROFILE` names a Backspin the demo library filled, `BSP_HOST_PROGRAMS` the folder of
//! the programs, `BSP_SHOTS` where the pictures go. The phone's code stands on a played host: a
//! real one would open a port in the user's network for it.

use std::path::PathBuf;

use backspin_contract::Blob;
use backspin_contract::link::FromHost;
use backspin_contract::op::Op;
use backspin_contract::place::Place;
use backspin_contract::view::{Align, Kind, Node, Space, TextStyle};
use bsp_model::clip::Layers;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{LayerSettings, Theme};
use bsp_store::{AppPaths, json_file};
use egui::accesskit::Role;
use egui::{
    Color32, ColorImage, Painter, PointerButton, Rect, TextureHandle, TextureOptions, pos2, vec2,
};
use egui_kittest::kittest::Queryable as _;
use ui_library::logic::filter::Pick;
use ui_player::{Picture, Sound, Surface};
use ui_settings::GameTab;
use ui_theme::test_support::shots;

use super::language_walkthrough::choose;
use super::settings_shots::steam_pictures;
use super::viewer_walkthrough::viewer_shown;
use super::{Stage, World};
use crate::app::host::HostParts;
use crate::app::host::fake::{self, FakeHost};
use crate::app::nav::{Move, Page, Section};
use crate::app::parts::Parts;
use crate::app::ui_state::UiState;
use crate::app::{App, MINIMUM_WINDOW};

/// The player's video as a texture of egui, in the colours `ui_player`'s own renderer makes.
#[derive(Default)]
struct Texture(Option<TextureHandle>);

impl Surface for Texture {
    fn show(&mut self, painter: &Painter, rect: Rect, upload: Option<Picture>) {
        if let Some(picture) = upload {
            let image = in_rgb(&picture);
            self.0 = Some(painter.ctx().load_texture("video", image, TextureOptions::LINEAR));
        }
        if let Some(texture) = &self.0 {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture.id(), rect, whole, Color32::WHITE);
        }
    }

    fn release(&mut self, _: &Painter) {
        self.0 = None;
    }

    fn release_again(&mut self, _: &Painter) {}

    fn has_picture(&self) -> bool {
        self.0.is_some()
    }
}

fn in_rgb(picture: &Picture) -> ColorImage {
    let (own, colour) = (picture.samples(), picture.colour());
    let [black, luma, centre, chroma] = colour.range(own.bit_depth);
    let [red_v, green_u, green_v, blue_u] = colour.matrix;
    let is_half = own.u.len() < own.luma.len();
    let pixels = own.luma.iter().enumerate().map(|(at, sample)| {
        let (x, y) = (at % own.width, at / own.width);
        let beside = if is_half { y / 2 * own.width.div_ceil(2) + x / 2 } else { at };
        let light = (f32::from(*sample) - black) / luma;
        let [u, v] = [&own.u, &own.v].map(|plane| (f32::from(plane[beside]) - centre) / chroma);
        let rgb = [light + red_v * v, light - green_u * u - green_v * v, light + blue_u * u];
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
        let [red, green, blue] = rgb.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
        Color32::from_rgb(red, green, blue)
    });
    ColorImage::new([own.width, own.height], pixels.collect())
}

/// The app on the profile's own library, its clips' real pictures and `host`.
fn start(name: &str, left: &UiState, host: impl FnOnce(&AppPaths) -> HostParts) -> Stage {
    bsp_model::profile::profile().expect("a profile, never the user's own Backspin");
    let paths = AppPaths::for_user().unwrap();
    let world = World::new(name);
    world.recorder.serve();
    json_file::save_json(&paths.ui_state_file(), left).unwrap();
    let host = host(&paths);
    let mut parts = Parts::for_shot(paths);
    parts.host = host;
    parts.recorder = world.recorder.recorder();
    parts.editor_out = (Sound::Off, Box::<Texture>::default());
    parts.reduced_motion = true;
    // Never a publisher's picture, which the user's own Steam would give.
    parts.steam = Some(steam_pictures(&world.scratch.root));
    let mut stage = world.start_with(parts);
    stage.harness.set_size(vec2(1440.0, 900.0));
    stage.settle();
    stage
}

fn real(paths: &AppPaths) -> HostParts {
    let programs = PathBuf::from(std::env::var_os("BSP_HOST_PROGRAMS").expect("the programs"));
    HostParts::in_folder(paths, programs)
}

/// The page of every game's matches, in English and in German.
const MATCHES: &str = "Matches";

/// [`start`] on the real host in the language `tag`, once the add-ons speak it: `by_match` is what
/// they call that grouping.
fn speaking(name: &str, left: &UiState, tag: &str, by_match: &str) -> Stage {
    let mut stage = start(name, left, real);
    choose(&mut stage, tag);
    stage.until("the add-ons speak it", |app| {
        let own = app.host.places.at_every_game(&Place::Wall);
        own.iter().any(|added| added.contribution.title == by_match)
    });
    let is_there =
        |stage: &Stage| stage.harness.query_by_role_and_label(Role::Tab, MATCHES).is_some();
    stage.until_drawn("the matches' tab", is_there);
    stage.settle();
    stage
}

fn shoot(stage: &mut Stage, name: &str) {
    // The pointer rests in a corner, so nothing is hovered.
    stage.harness.hover_at(pos2(2.0, 898.0));
    save(stage, name);
}

/// [`shoot`] with the pointer where it is.
fn save(stage: &mut Stage, name: &str) {
    for (theme, look) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.settle();
        shots::save(&mut stage.harness, &format!("proto-{name}-{look}")).unwrap();
    }
    ui_theme::theme::activate(&stage.harness.ctx, Theme::Dark);
    stage.settle();
}

/// The clip of `game` that is on the screen and has the most moments.
fn richest(stage: &Stage, game: &str) -> ClipId {
    let entries = stage.harness.state().library.entries();
    let cards = stage.cards();
    let shown = entries.iter().filter(|own| cards.iter().any(|(id, _)| *id == own.sidecar.id));
    let own = shown.filter(|own| own.sidecar.game.as_str() == game);
    let best = own.max_by_key(|own| own.sidecar.markers.len()).expect("a clip of the game");
    best.sidecar.id
}

fn open(stage: &mut Stage, clip: ClipId) {
    let (_, card) = stage.cards().into_iter().find(|(id, _)| *id == clip).expect("its card");
    stage.click_at(card.center(), PointerButton::Primary);
    viewer_shown(stage);
}

/// Opens a clip of Counter-Strike with its keys and mouse moves, at its first moment.
fn open_with_layers(stage: &mut Stage) {
    let clip = richest(stage, "cs2");
    // Off at first, as every layer.
    let all_on = Some(Layers { on: true, ..Layers::default() });
    let app = stage.harness.state_mut();
    app.settings.set_layers(LayerSettings { all: all_on, ..LayerSettings::default() }, 0.0);
    open(stage, clip);
    let shown = |app: &App| app.stage.editor().player().shown().map(|own| own.at);
    let before = shown(stage.harness.state());
    stage.harness.key_press(egui::Key::L);
    stage.until("the moment's picture", |app| shown(app) > before);
    stage.settle();
}

#[test]
#[ignore = "needs the built host, a filled profile and BSP_SHOTS"]
fn the_prototype_with_its_library_and_every_add_on() {
    let _gpu = bsp_decode::test_support::hardware();
    let all = UiState { library_rail: true, ..UiState::default() };
    let mut stage = speaking("pictures", &all, "en", "By match");
    shoot(&mut stage, "wall");

    open_with_layers(&mut stage);
    shoot(&mut stage, "player");
    drop(stage);

    let mut league = all;
    league.library.pick(Pick::Game(GameId::new("league-of-legends")));
    let mut stage = speaking("pictures-league", &league, "en", "By match");
    shoot(&mut stage, "league");
    stage.open(Page::Addons);
    shoot(&mut stage, "addons");
}

/// The first question and what the add-ons say in German: the wall, both games with their match history, a clip in the
/// player and the add-ons themselves.
#[test]
#[ignore = "needs the built host, a filled profile and BSP_SHOTS"]
fn the_prototype_in_german() {
    let _gpu = bsp_decode::test_support::hardware();
    let mut stage =
        start("german-first", &UiState { setup_seen: false, ..UiState::default() }, real);
    choose(&mut stage, "de");
    shoot(&mut stage, "german-first");
    drop(stage);

    let mut left = UiState { library_rail: true, ..UiState::default() };
    let mut stage = speaking("german-wall", &left, "de", "Nach Match");
    shoot(&mut stage, "german-wall");
    let clip = richest(&stage, "league-of-legends");
    let (_, card) = stage.cards().into_iter().find(|(id, _)| *id == clip).expect("its card");
    stage.click_at(card.center(), PointerButton::Secondary);
    save(&mut stage, "german-menu");
    drop(stage);
    // A game without matches stands by evening.
    left.library.pick(Pick::Game(GameId::new("valorant")));
    let mut stage = speaking("german-valorant", &left, "de", "Nach Match");
    shoot(&mut stage, "german-valorant");
    drop(stage);
    for (game, name) in GAMES {
        left.library.clear();
        left.library.pick(Pick::Game(GameId::new(game)));
        let mut stage = speaking(&format!("german-{game}"), &left, "de", "Nach Match");
        shoot(&mut stage, &format!("german-{game}"));
        open_matches(&mut stage, name);
        shoot(&mut stage, &format!("german-{game}-page"));
        if game == "cs2" {
            stage.open(Page::Library);
            open_with_layers(&mut stage);
            shoot(&mut stage, "german-player");
            stage.harness.get_by_role_and_label(Role::Tab, "Momente").click();
            stage.settle();
            // The fourth moment's sign on the timeline.
            stage.move_to(pos2(713.0, 661.0));
            stage.settle();
            save(&mut stage, "german-tab");
        } else {
            stage.open(Page::Addons);
            shoot(&mut stage, "german-addons");
        }
    }
}

/// The menus of the wall in German with every add-on on: of a clip, with what opens beside it, of
/// a selection and of a match.
#[test]
#[ignore = "needs the built host, a filled profile and BSP_SHOTS"]
fn the_menus_in_german() {
    let _gpu = bsp_decode::test_support::hardware();
    let left = UiState { library_rail: true, ..UiState::default() };
    let mut stage = speaking("german-menus", &left, "de", "Nach Match");
    let clips = ["league-of-legends", "cs2"].map(|game| richest(&stage, game));
    let at = |stage: &Stage, clip: ClipId| {
        let (_, card) = stage.cards().into_iter().find(|(id, _)| *id == clip).expect("its card");
        card.center()
    };
    let menu = |stage: &mut Stage, clip: ClipId| {
        stage.click_at(at(stage, clip), PointerButton::Secondary);
        // The add-ons that decide by the clip have answered.
        stage.until_drawn("the match", |stage| stage.harness.query_by_label("Match").is_some());
        stage.settle();
    };
    menu(&mut stage, clips[0]);
    save(&mut stage, "menu-clip");
    for (word, name) in [("Teilen", "share"), ("Erstellen", "make"), ("Match", "match")] {
        let line = stage.harness.get_by_role_and_label(Role::MenuItem, word).rect();
        stage.move_to(line.center());
        stage.settle();
        save(&mut stage, &format!("menu-{name}"));
    }
    stage.harness.key_press(egui::Key::Escape);
    stage.harness.key_press(egui::Key::Escape);
    stage.settle();
    let heading = stage.harness.get_by_label_contains("Ahri, ").rect();
    stage.click_at(heading.left_center() + vec2(40.0, 0.0), PointerButton::Secondary);
    stage.settle();
    save(&mut stage, "menu-heading");
    stage.harness.key_press(egui::Key::Escape);
    stage.settle();
    for clip in clips {
        stage.click_at(at(&stage, clip), PointerButton::Secondary);
        stage.harness.get_by_role_and_label(Role::MenuItem, "Auswählen").click();
        stage.settle();
    }
    stage.click_at(at(&stage, clips[1]), PointerButton::Secondary);
    save(&mut stage, "menu-many");
}

/// The games of the invented library with matches.
const GAMES: [(&str, &str); 2] =
    [("cs2", "Counter-Strike 2"), ("league-of-legends", "League of Legends")];

/// The matches of the game `name`, in German.
fn open_matches(stage: &mut Stage, name: &str) {
    // In the smallest window the navigation is a list; the page is open by then.
    if let Some(tab) = stage.harness.query_by_role_and_label(Role::Tab, MATCHES) {
        tab.click();
    }
    stage.settle();
    stage.harness.get_by_role_and_label(Role::RadioButton, name).click();
    stage.until_drawn("the matches", |stage| {
        stage.harness.query_all_by_label_contains(" % gewonnen").next().is_some()
    });
    stage.settle();
}

/// The one page of both games' matches, in German, large and in the smallest window.
#[test]
#[ignore = "needs the built host, a filled profile and BSP_SHOTS"]
fn the_matches_of_both_games_in_german() {
    let _gpu = bsp_decode::test_support::hardware();
    let mut stage = speaking("german-matches", &UiState::default(), "de", "Nach Match");
    for (size, name) in [([1440.0, 900.0], "large"), (MINIMUM_WINDOW, "small")] {
        stage.harness.set_size(size.into());
        stage.settle();
        for (game, title) in GAMES {
            open_matches(&mut stage, title);
            shoot(&mut stage, &format!("german-matches-{game}-{name}"));
        }
    }
}

/// What add-ons add to the settings, in German: a game's own values of them, at two sizes.
#[test]
#[ignore = "needs the built host, a filled profile and BSP_SHOTS"]
fn the_settings_of_add_ons_in_german() {
    let mut stage = speaking("german-settings", &UiState::default(), "de", "Nach Match");
    for (wide, name) in [(1440.0, "large"), (1280.0, "narrow")] {
        stage.harness.set_size(vec2(wide, 900.0));
        stage.settle();
        shoot(&mut stage, &format!("german-head-{name}"));
    }
    stage.open(Page::Settings(Section::Games));
    let settings = &mut stage.harness.state_mut().settings;
    ui_settings::quick::open_game(settings, &GameId::new("cs2"), GameTab::Recording);
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Tab, "Add-ons").click();
    stage.settle();
    let mut own = stage.harness.query_all_by_role_and_label(Role::Switch, "Eigenes Aussehen");
    own.next().expect("the mouse trail's").click();
    drop(own);
    stage.settle();
    for (size, name) in [([1440.0, 900.0], "large"), (MINIMUM_WINDOW, "small")] {
        stage.harness.set_size(size.into());
        stage.settle();
        stage.until("the game's picture", |app| !app.settings.is_loading());
        shoot(&mut stage, &format!("german-game-settings-{name}"));
        stage.harness.state_mut().settings_query = "tags".to_owned();
        stage.settle();
        shoot(&mut stage, &format!("german-search-{name}"));
        stage.harness.state_mut().settings_query.clear();
    }
    let slot = stage.harness.state_mut().host.slot("discord", "");
    let ctx = stage.harness.ctx.clone();
    let app = stage.harness.state_mut();
    crate::app::actions::navigate(app, &ctx, Move::Open(Page::OneAddon(slot)));
    shoot(&mut stage, "german-field-small");
}

#[test]
#[ignore = "needs a filled profile and BSP_SHOTS"]
fn the_code_for_the_phone() {
    // As `send-to-phone` draws it; the address is one of documentation.
    let words = |text: &str, style| Node::from(Kind::Text { text: text.to_owned(), style });
    let mut code = Node::from(Kind::Qr("http://192.0.2.7:8080/clip".to_owned()));
    code.look.width = Some(240.0);
    code.look.height = Some(240.0);
    let children = vec![
        code,
        words("Scan this with your phone's camera.", TextStyle::Body),
        words("Your phone has to be in the same network as this PC.", TextStyle::Small),
    ];
    let mut view = Node { children, ..Node::from(Kind::Column) };
    view.look.align = Align::Center;
    view.look.gap = Some(Space::Large);
    view.look.pad = Some(Space::Large);
    let _gpu = bsp_decode::test_support::hardware();
    let mut addons = fake::addons();
    addons[0].package.id = "send-to-phone".to_owned();
    addons[0].package.name = "Send to phone".to_owned();
    addons.truncate(1);
    let host = FakeHost::new(addons).with_view("send-to-phone/phone", view);
    let mut stage = start("pictures-phone", &UiState::default(), |_| host.parts());
    let op = Op::Sheet {
        id: "phone".to_owned(),
        title: "Send to phone".to_owned(),
        subject: Blob::default(),
        is_popup: false,
    };
    host.say(FromHost::Ask { ask: 1, addon: "send-to-phone".to_owned(), op });
    stage.settle();
    shoot(&mut stage, "phone");
}
