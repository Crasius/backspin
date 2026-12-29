//! Pictures of the app as the prototype is: the invented library of `tools/demo-library`, the real
//! host and every shipped add-on, in the dark and the light look at 1440 by 900. They exist for the
//! eye; what they show is asserted by `host_circle` and `host_walkthrough`.
//!
//! `BACKSPIN_PROFILE` names a Backspin the demo library filled, `BSP_HOST_PROGRAMS` the folder of
//! the programs, `BSP_SHOTS` where the pictures go. The phone's code stands on a played host: a
//! real one would open a port in the user's network for it.

use std::fs;
use std::path::PathBuf;

use backspin_contract::Blob;
use backspin_contract::link::FromHost;
use backspin_contract::op::Op;
use backspin_contract::view::{Align, Kind, Node, Space, TextStyle};
use bsp_model::clip::Layers;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{LayerSettings, Theme};
use bsp_store::library::input::input_path;
use bsp_store::{AppPaths, json_file};
use egui::accesskit::Role;
use egui::{PointerButton, pos2, vec2};
use egui_kittest::kittest::Queryable as _;
use ui_library::logic::filter::Pick;
use ui_player::Sound;
use ui_theme::test_support::shots;

use super::language_walkthrough::choose;
use super::viewer_walkthrough::viewer_shown;
use super::{Stage, World};
use crate::app::host::HostParts;
use crate::app::host::fake::{self, FakeHost};
use crate::app::nav::Page;
use crate::app::parts::Parts;
use crate::app::ui_state::UiState;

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
    parts.editor_sound = Sound::Off;
    parts.reduced_motion = true;
    let mut stage = world.start_with(parts);
    stage.harness.set_size(vec2(1440.0, 900.0));
    stage.settle();
    stage
}

fn real(paths: &AppPaths) -> HostParts {
    let programs = PathBuf::from(std::env::var_os("BSP_HOST_PROGRAMS").expect("the programs"));
    HostParts::in_folder(paths, programs)
}

fn shoot(stage: &mut Stage, name: &str) {
    // The pointer rests in a corner, so nothing is hovered.
    stage.harness.hover_at(pos2(2.0, 898.0));
    for (theme, look) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.settle();
        shots::save(&mut stage.harness, &format!("proto-{name}-{look}")).unwrap();
    }
    ui_theme::theme::activate(&stage.harness.ctx, Theme::Dark);
    stage.settle();
}

/// The clip of `game` that is on the screen and has the most moments.
fn richest(stage: &Stage, game: &str) -> (ClipId, PathBuf) {
    let entries = stage.harness.state().library.entries();
    let cards = stage.cards();
    let shown = entries.iter().filter(|own| cards.iter().any(|(id, _)| *id == own.sidecar.id));
    let own = shown.filter(|own| own.sidecar.game.as_str() == game);
    let best = own.max_by_key(|own| own.sidecar.markers.len()).expect("a clip of the game");
    (best.sidecar.id, best.video_path.clone())
}

fn open(stage: &mut Stage, clip: ClipId) {
    let (_, card) = stage.cards().into_iter().find(|(id, _)| *id == clip).expect("its card");
    stage.click_at(card.center(), PointerButton::Primary);
    viewer_shown(stage);
}

/// Opens a clip of Counter-Strike with keys and mouse moves as a recording holds them.
fn open_with_layers(stage: &mut Stage) {
    let (clip, video) = richest(stage, "cs2");
    let seconds = 40 + bsp_input::file::LEAD_MS.div_ceil(1000);
    fs::write(input_path(&video), bsp_input::synthetic::file(seconds, 7)).unwrap();
    // Off at first, as every layer.
    let all_on = Some(Layers { on: true, ..Layers::default() });
    let app = stage.harness.state_mut();
    app.settings.set_layers(LayerSettings { all: all_on, ..LayerSettings::default() }, 0.0);
    open(stage, clip);
}

#[test]
#[ignore = "needs the built host, a filled profile and BSP_SHOTS"]
fn the_prototype_with_its_library_and_every_add_on() {
    let _gpu = bsp_decode::test_support::hardware();
    let all = UiState { library_rail: true, ..UiState::default() };
    let mut stage = start("pictures", &all, real);
    stage.until("the host says what there is", |app| app.host.places.is_known());
    stage.settle();
    shoot(&mut stage, "wall");

    open_with_layers(&mut stage);
    shoot(&mut stage, "player");
    drop(stage);

    let mut league = all;
    league.library.pick(Pick::Game(GameId::new("league-of-legends")));
    let mut stage = start("pictures-league", &league, real);
    stage.until("the host says what there is", |app| app.host.places.is_known());
    stage.settle();
    shoot(&mut stage, "league");
    stage.open(Page::Addons);
    shoot(&mut stage, "addons");
}

/// What the add-ons say in German: the wall, both games with their match history, a clip in the
/// player and the add-ons themselves.
#[test]
#[ignore = "needs the built host, a filled profile and BSP_SHOTS"]
fn the_prototype_in_german() {
    let mut state = UiState { library_rail: true, ..UiState::default() };
    for (game, page) in [("cs2", "CS2-Matches"), ("league-of-legends", "League-Matches")] {
        state.library.clear();
        state.library.pick(Pick::Game(GameId::new(game)));
        let mut stage = start(&format!("german-{game}"), &state, real);
        choose(&mut stage, "de");
        let is_there =
            |stage: &Stage| stage.harness.query_by_role_and_label(Role::Tab, page).is_some();
        stage.until_drawn("the host to speak German", is_there);
        stage.settle();
        shoot(&mut stage, &format!("german-{game}"));
        stage.harness.get_by_role_and_label(Role::Tab, page).click();
        stage.until_drawn("the matches", |stage| {
            stage.harness.query_all_by_label_contains(" % gewonnen").next().is_some()
        });
        stage.settle();
        shoot(&mut stage, &format!("german-{game}-page"));
        if game == "cs2" {
            stage.open(Page::Library);
            open_with_layers(&mut stage);
            shoot(&mut stage, "german-player");
        } else {
            stage.open(Page::Addons);
            shoot(&mut stage, "german-addons");
        }
    }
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
