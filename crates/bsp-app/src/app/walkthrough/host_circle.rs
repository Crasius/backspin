//! The app with the real add-on host: the program, its pipe, the add-on compiler and the shipped
//! add-ons. Everything else about the host is walked through with a played one (`host_walkthrough`).
//!
//! It needs the built programs, so it runs when asked for: `BSP_HOST_PROGRAMS` names a folder that
//! holds them the way a ship lays them out, and `BACKSPIN_PROFILE` a Backspin of its own, since the
//! host reads the profile's folders and opens the profile's pipe. No secret is given and nothing is
//! sent.

use std::path::PathBuf;

use backspin_contract::link::{AddonState, Condition};
use backspin_contract::place::Place;
use bsp_input::synthetic;
use bsp_media::Mp4File;
use bsp_model::clip::{InputOverlay, VideoCodec, VideoInfo};
use bsp_model::units::{Bitrate, FrameRate};
use bsp_store::library::input::input_path;
use bsp_store::{AppPaths, json_file, settings_file};
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::{Clip, Stage, World, shots_on};
use crate::app::host::{HostParts, pages};
use crate::app::nav::Page;
use crate::app::ui_state::UiState;

fn click(stage: &mut Stage, role: Role, name: &str) {
    stage.harness.get_by_role_and_label(role, name).click();
    stage.settle();
}

pub(super) fn shoot(stage: &mut Stage, name: &str) {
    if shots_on() {
        shots::save(&stage.harness, name).unwrap();
    }
}

/// The app in a new profile's own folders with the programs at `BSP_HOST_PROGRAMS`.
pub(super) fn start(name: &str, left: &UiState) -> Stage {
    let programs = PathBuf::from(std::env::var_os("BSP_HOST_PROGRAMS").expect("the programs"));
    bsp_model::profile::profile().expect("a profile, never the user's own Backspin");
    let paths = AppPaths::for_user().unwrap();
    let world = World::new(name);
    world.recorder.serve();
    json_file::save_json(&paths.ui_state_file(), left).unwrap();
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
        let about = format!("Details of {name}");
        stage.harness.get_by_role_and_label(Role::Button, &about).scroll_to_me();
        stage.settle();
        click(&mut stage, Role::Button, &about);
        shoot(&mut stage, &format!("all-about-{id}"));
    }
    stage.open(Page::Library);
    stage.settle();
    shoot(&mut stage, "all-library");
    let tabs = pages::tabs(stage.harness.state_mut(), &Place::Page);
    for (page, name) in tabs.into_iter().flat_map(|tab| tab.pages) {
        stage.open(page);
        shoot(&mut stage, &format!("all-page-{}", name.to_lowercase().replace(' ', "-")));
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
        // Off at first, as for every clip.
        sidecar.overlay = Some(InputOverlay { on: true, ..InputOverlay::default() });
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
