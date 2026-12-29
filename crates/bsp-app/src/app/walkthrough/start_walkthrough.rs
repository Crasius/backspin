//! Starting the app: the library comes back as the last run left it and the link asks the
//! recorder for its status; a recorder that does not run is started once; one that is not
//! installed is named in the notice with its folder.

use bsp_ipc::Command;
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_library::logic::filter::Filter;

use super::clips::{self, Clip};
use super::{Stage, World};
use crate::app::link::LinkState;
use crate::app::nav::Page;
use crate::app::ui_state::UiState;

fn drawn_clips(stage: &Stage) -> Vec<ClipId> {
    stage.harness.state().library.drawn_cards().iter().filter_map(|card| card.clip).collect()
}

#[test]
fn the_app_starts_on_the_library_as_it_was_left_and_asks_the_recorder_for_its_status() {
    let world = World::new("start-last-state");
    world.write_clips(&clips::rounds(1..=6));
    // The newest clip, not a favourite: it would lead the grid if the scope let it through.
    world.write_clips(&[Clip::new(7).at(0), Clip::new(8).favourite()]);
    let favourites = Filter { favourites: true, ..Filter::default() };
    world.write_ui_state(&UiState { ui_scale: 1.25, library: favourites, ..UiState::default() });
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let app = stage.harness.state();
    assert_eq!(app.history.current(), Page::Library);
    assert!(app.library.filter().favourites, "the scope of the last run");
    assert_eq!(drawn_clips(&stage), [ClipId::from_u128(8)], "only the favourite shows");
    assert!((stage.harness.ctx.zoom_factor() - 1.25).abs() < 1e-4, "the zoom of the last run");
    assert_eq!(stage.world.recorder.status_queries(), 1, "one status after the connect");
    assert_eq!(stage.world.recorder.starts(), 0, "a running recorder is not started again");
    let words = "Counter-Strike 2, keeping the last 1:30";
    assert_eq!(stage.state_line(), words);
    assert!(stage.harness.query_by_label(words).is_some(), "the state reads as its words");
    assert!(stage.harness.query_by_role_and_label(Role::Button, "Minimize").is_some());
    stage.check_frame();
    // The audit's windows are at the default zoom (Ctrl+0 would show the zoom overlay).
    stage.harness.state_mut().ui_state.ui_scale = 1.0;
    stage.harness.run();
    stage.audit("library from the last state");
}

/// The app of a profile: the installed recorder may run beside it.
#[test]
fn a_recorder_that_does_not_start_with_the_app_starts_only_when_asked() {
    let world = World::new("start-only-when-asked");
    let mut parts = world.parts();
    parts.recorder.starts_with_app = false;
    let mut stage = world.start_with(parts);
    stage.until("the link to look", |app| *app.link.state() == LinkState::Offline);
    stage.settle();
    assert_eq!(stage.world.recorder.starts(), 0);
    stage.harness.get_by_role_and_label(Role::Button, "Start recorder").click();
    stage.until("the recorder to answer", |app| app.link.status().is_some());
    assert_eq!(stage.world.recorder.starts(), 1);
}

#[test]
fn a_recorder_that_does_not_run_is_started_once_and_answers() {
    let world = World::new("start-recorder");
    world.write_clips(&clips::rounds(1..=3));
    let mut stage = world.start();
    stage.settle();
    assert_eq!(stage.world.recorder.starts(), 1);
    assert_eq!(*stage.harness.state().link.state(), LinkState::Connected);
    assert_eq!(stage.world.recorder.status_queries(), 1);
    let commands = stage.world.recorder.commands();
    for asked in [Command::ListAudioDevices, Command::ListGpus] {
        assert!(commands.contains(&asked), "the settings page asks for {asked:?}");
    }
    assert_eq!(stage.state_line(), "Counter-Strike 2, keeping the last 1:30");
    stage.check_frame();
    stage.audit("library after a start of the recorder");
}

#[test]
fn a_recorder_that_is_not_installed_is_named_with_its_folder() {
    let world = World::new("start-missing");
    world.recorder.set_missing();
    let mut stage = world.start();
    stage.settle();
    assert_eq!(*stage.harness.state().link.state(), LinkState::Missing);
    assert_eq!(stage.state_line(), "Recorder not found");
    let folder = stage.world.recorder.exe().parent().unwrap().display().to_string();
    let sentence = format!(
        "Backspin Recorder.exe is missing from {folder}, so nothing is recorded. Install Backspin again to bring it back."
    );
    assert!(stage.harness.query_by_label(&sentence).is_some(), "the notice names the folder");
    // Not clicked: it would open Explorer.
    assert!(stage.harness.query_by_role_and_label(Role::Button, "Open folder").is_some());
    stage.check_frame();
    stage.audit("empty library with the missing recorder");
}
