//! The app with the real add-on host: the program, its pipe, the add-on compiler and the shipped
//! `discord`. Everything else about the host is walked through with a played one
//! (`host_walkthrough`).
//!
//! It needs the built programs, so it runs when asked for: `BSP_HOST_PROGRAMS` names a folder that
//! holds them the way a ship lays them out, and `BACKSPIN_PROFILE` a Backspin of its own, since the
//! host reads the profile's folders and opens the profile's pipe. No secret is given and nothing is
//! sent.

use std::path::PathBuf;

use backspin_contract::link::{About, AddonState, Condition};
use backspin_contract::place::Place;
use bsp_input::synthetic;
use bsp_media::Mp4File;
use bsp_model::clip::layers::{Layers, Own};
use bsp_model::clip::{VideoCodec, VideoInfo};
use bsp_model::ids::ClipId;
use bsp_model::units::{Bitrate, FrameRate};
use bsp_store::library::input::input_path;
use bsp_store::{AppPaths, json_file, settings_file};
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::{Clip, Stage, World, shots_on};
use crate::app::App;
use crate::app::host::line::State;
use crate::app::host::{HostParts, contract_id, pages};
use crate::app::nav::Page;
use crate::app::ui_state::UiState;

fn is_as(app: &App, is_it: impl Fn(&AddonState) -> bool) -> bool {
    app.host.places.addons().iter().any(|own| own.package.id == "discord" && is_it(own))
}

fn click(stage: &mut Stage, role: Role, name: &str) {
    stage.harness.get_by_role_and_label(role, name).click();
    stage.settle();
}

pub(super) fn shoot(stage: &mut Stage, name: &str) {
    if shots_on() {
        shots::save(&mut stage.harness, name).unwrap();
    }
}

/// The app in a new profile's own folders with the programs at `BSP_HOST_PROGRAMS`.
pub(super) fn start(name: &str, state: &UiState) -> Stage {
    let programs = PathBuf::from(std::env::var_os("BSP_HOST_PROGRAMS").expect("the programs"));
    bsp_model::profile::profile().expect("a profile, never the user's own Backspin");
    let paths = AppPaths::for_user().unwrap();
    let world = World::new(name);
    world.recorder.serve();
    json_file::save_json(&paths.ui_state_file(), state).unwrap();
    let mut parts = world.parts();
    parts.settings = settings_file::load(&paths);
    parts.ui_state = json_file::load_json(&paths.ui_state_file());
    parts.host = HostParts::in_folder(&paths, programs);
    parts.paths = paths;
    let mut stage = world.start_with(parts);
    stage.harness.set_size(vec2(1440.0, 900.0));
    stage.settle();
    stage
}

#[test]
#[ignore = "needs the built host (BSP_HOST_PROGRAMS) and a profile (BACKSPIN_PROFILE)"]
fn only_record_lets_go_of_the_real_host_for_good() {
    let mut stage = start("circle-record", &UiState { setup_seen: false, ..UiState::default() });
    click(&mut stage, Role::RadioButton, "Only record");
    click(&mut stage, Role::Button, "Skip");
    stage.until("the host is let go", |app| {
        app.host.places.is_known() && matches!(app.host.state(), State::Quiet)
    });
    let addons = stage.harness.state().host.places.addons();
    assert!(!addons.is_empty(), "it said what there is");
    assert!(addons.iter().all(|own| !own.is_on), "every add-on is off");
    drop(stage);
    let again = start("circle-record", &UiState::default());
    let state = again.harness.state().host.state();
    assert!(matches!(state, State::Quiet), "the next start asks for none: {state:?}");
}

#[test]
#[ignore = "needs the built host (BSP_HOST_PROGRAMS) and a profile (BACKSPIN_PROFILE)"]
fn an_add_on_from_the_disk_is_switched_on_set_up_and_run() {
    Clip::new(1).seed(&AppPaths::for_user().unwrap(), None, |_| {});
    let mut stage = start("circle", &UiState::default());
    stage.open(Page::Addons);
    stage.until("the host says what there is", |app| is_as(app, |_| true));
    stage.settle();
    shoot(&mut stage, "circle-addons");
    click(&mut stage, Role::Switch, "Discord");
    stage.until("it is on", |app| is_as(app, |own| own.is_on));
    click(&mut stage, Role::Button, "About Discord");
    shoot(&mut stage, "circle-discord");
    assert!(
        stage.harness.query_all_by_label("Webhook address").next().is_some(),
        "its settings are drawn"
    );

    let app = stage.harness.state();
    let entries = app.host.places.at(&Place::ClipMenu, Some("cs2"));
    let entry = entries.iter().find(|own| own.addon == "discord").expect("its line in the menu");
    assert_eq!(entry.contribution.title, "Send to Discord");
    app.host.places.run(entry, About::Clips(vec![contract_id(ClipId::from_u128(1))]));
    stage.until("it asks for the address", |app| app.host.asks.is_open());
    stage.settle();
    shoot(&mut stage, "circle-secret");
    assert!(is_as(stage.harness.state(), |own| own.condition == Condition::Working), "it works");
    click(&mut stage, Role::Button, "Cancel");
    shoot(&mut stage, "circle-after");
    assert!(!stage.harness.state().host.asks.is_open());
    assert!(stage.harness.state().host.places.jobs().is_empty(), "a no starts nothing");
    stage.open(Page::Library);
    shoot(&mut stage, "circle-library");
}

/// Every shipped add-on at once: each starts, its page here says what it adds, and its own pages
/// draw. The pictures (`BSP_SHOTS`) are for the eye.
#[test]
#[ignore = "needs the built host (BSP_HOST_PROGRAMS) and a profile (BACKSPIN_PROFILE)"]
fn every_shipped_add_on_starts_and_draws_its_pages() {
    let paths = AppPaths::for_user().unwrap();
    for id in 10..22 {
        Clip::new(id).seed(&paths, None, |_| {});
    }
    let mut stage = start("circle-all", &UiState::default());
    stage.open(Page::Addons);
    stage.until("the host says what there is", |app| app.host.places.is_known());
    stage.settle();
    shoot(&mut stage, "all-addons");
    let addons: Vec<(String, String)> = {
        let addons = stage.harness.state().host.places.addons();
        let named = |own: &AddonState| (own.package.id.clone(), own.package.name.clone());
        addons.iter().map(named).collect()
    };
    for (id, _) in &addons {
        stage.harness.state().host.places.switch(id, true);
    }
    stage.until("every switch is on", |app| {
        !app.host.places.is_switching() && app.host.places.addons().iter().all(|own| own.is_on)
    });
    for (id, name) in &addons {
        stage.open(Page::Addons);
        let about = format!("About {name}");
        stage.harness.get_by_role_and_label(Role::Button, &about).scroll_to_me();
        stage.settle();
        click(&mut stage, Role::Button, &about);
        shoot(&mut stage, &format!("all-about-{id}"));
    }
    stage.open(Page::Library);
    stage.settle();
    shoot(&mut stage, "all-library");
    let tabs = pages::tabs(&mut stage.harness.state_mut().host, &Place::Page);
    for tab in tabs {
        stage.open(tab.page);
        shoot(&mut stage, &format!("all-page-{}", tab.title.to_lowercase().replace(' ', "-")));
    }
    let app = stage.harness.state();
    for own in app.host.places.addons().iter() {
        let is_well = matches!(own.condition, Condition::Resting | Condition::Working);
        assert!(is_well, "{}: {:?}", own.package.name, own.condition);
    }
}

/// What the shipped overlays draw over a clip reaches the video its Export makes, through every
/// program on the way: the app's menu, the host, the two add-ons, the file of layers and the
/// recorder as the worker, which lies beside the test's own program. `BSP_SCENE` names a video of
/// 1280 by 720 at 60 fps to draw over, with its own recorded input if there is any beside it. For
/// the eye the new file stays in the profile's Exports folder.
#[test]
#[ignore = "gpu: the recorder encodes; needs the built programs (BSP_HOST_PROGRAMS, and the \
            recorder beside the test), a profile (BACKSPIN_PROFILE) and a video (BSP_SCENE)"]
fn an_export_holds_what_the_shipped_overlays_draw() {
    let paths = AppPaths::for_user().unwrap();
    let scene = PathBuf::from(std::env::var_os("BSP_SCENE").expect("a video"));
    let length = Mp4File::open(&scene).unwrap().duration();
    let (video, _) = Clip::new(1).real().seed(&paths, Some(&scene), |sidecar| {
        sidecar.duration = length;
        sidecar.video = VideoInfo {
            codec: VideoCodec::H264,
            width: 1280,
            height: 720,
            frame_rate: FrameRate::fps(60),
            bitrate: Bitrate::from_mbps(10),
            hdr: false,
        };
        // Off at first, as every layer.
        sidecar.layers = Own::These(Layers { on: true, ..Layers::default() });
    });
    let hands = std::fs::read(input_path(&scene)).unwrap_or_else(|_| synthetic::file(20, 7));
    std::fs::write(input_path(&video), hands).unwrap();

    let mut stage = start("circle-export", &UiState::default());
    // No window of Explorer opens over whoever sits at this PC.
    stage.harness.state_mut().exports.shell.reveal = Box::new(|_, _| Ok(()));
    stage.open(Page::Addons);
    stage.until("the host says what there is", |app| app.host.places.is_known());
    for id in ["keyboard-overlay", "mouse-overlay"] {
        stage.harness.state().host.places.switch(id, true);
    }
    stage.until("both are on", |app| {
        let layers = app.host.places.at(&Place::Overlay, Some("cs2"));
        !app.host.places.is_switching() && layers.len() == 2
    });

    stage.open(Page::Library);
    stage.settle();
    stage.harness.get_by_label_contains("Round 1,").click_secondary();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, "Export").hover();
    stage.settle();
    click(&mut stage, Role::MenuItem, "Compact");
    let shows = |stage: &Stage, words| stage.harness.query_all_by_label(words).next().is_some();
    stage
        .until_drawn("the export ends", |stage| shows(stage, "Exported") || shows(stage, "Failed"));
    shoot(&mut stage, "circle-exported");
    assert!(shows(&stage, "Exported"));

    let folder = paths.clips_dir().join("Exports");
    let made: Vec<PathBuf> =
        std::fs::read_dir(folder).unwrap().map(|file| file.unwrap().path()).collect();
    let [made] = made.as_slice() else { panic!("one file: {made:?}") };
    let made = Mp4File::open(made).unwrap();
    let frames = |file: &Mp4File| file.samples(file.video_track().unwrap()).len();
    assert_eq!(frames(&made), frames(&Mp4File::open(&scene).unwrap()));
    let left: Vec<_> = std::fs::read_dir(paths.local_dir())
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("export-"))
        .collect();
    assert!(left.is_empty(), "nothing of the job stays: {left:?}");
}
