//! Losing the recorder and getting it back: a recorder the user quit is not started again on its
//! own; the title row's state says so in its error form, in the same row, and the notice says
//! nothing is recorded and starts it on request. A recorder of another version is restarted only
//! from the notice, and comes back as the app's own, also when the old one is slow to go.

use bsp_ipc::Command;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_widgets::feedback::status_line::Dot;

use super::{Stage, World, clips};
use crate::app::App;
use crate::app::link::LinkState;

const NOT_RUNNING: &str = "The recorder is not running, so nothing is recorded.";

fn started(name: &str) -> Stage {
    let world = World::new(name);
    world.write_clips(&clips::rounds(1..=6));
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage
}

#[test]
fn a_recorder_that_went_away_is_started_again_from_the_notice() {
    let mut stage = started("reconnect");
    assert_eq!(stage.world.recorder.status_queries(), 1);
    let row = stage.title_row();
    stage.world.recorder.stop();
    stage.until("the link to notice", |app| *app.link.state() == LinkState::Offline);
    stage.settle();
    assert_eq!(stage.state_line(), "Recorder not running");
    assert_eq!(stage.harness.state().words.state.dot, Dot::Error, "in its error form");
    let offline = stage.title_row();
    assert_eq!(offline.len(), row.len(), "the same parts in the title row");
    assert_eq!(offline[..3], row[..3], "the caption buttons stay where they were");
    assert_eq!(offline[3].right(), row[3].right(), "the state ends where it ended");
    assert!(stage.harness.query_by_role_and_label(Role::Alert, NOT_RUNNING).is_some());
    assert_eq!(stage.world.recorder.starts(), 0, "a recorder the user quit stays quit");
    stage.check_frame();
    stage.audit("library without the recorder");
    stage.harness.get_by_role_and_label(Role::Button, "Start recorder").click();
    stage.until("the recorder to answer", |app| app.link.status().is_some());
    stage.settle();
    assert_eq!(*stage.harness.state().link.state(), LinkState::Connected);
    assert_eq!(stage.world.recorder.starts(), 1);
    assert_eq!(stage.world.recorder.status_queries(), 2, "one status after each connect");
    assert!(stage.harness.query_by_role_and_label(Role::Alert, NOT_RUNNING).is_none());
    assert_eq!(stage.state_line(), "Counter-Strike 2, keeping the last 1:30");
    assert_eq!(stage.harness.state().words.state.dot, Dot::Live);
}

fn is_older(app: &App) -> bool {
    app.link.status().is_some_and(|status| status.version == "0.0.1")
}

fn is_current(app: &App) -> bool {
    app.link.status().is_some_and(|status| status.version == env!("CARGO_PKG_VERSION"))
}

#[test]
fn a_recorder_of_another_version_is_restarted_from_the_notice() {
    let mut stage = started("restart");
    stage.world.recorder.set_version("0.0.1");
    stage.until("the older version to show", is_older);
    stage.settle();
    let sentence = format!(
        "The recorder that runs is version 0.0.1, this app is {}. Restart it so both match.",
        env!("CARGO_PKG_VERSION")
    );
    assert!(stage.harness.query_by_role_and_label(Role::Alert, &sentence).is_some());
    assert_eq!(stage.world.recorder.starts(), 0, "never restarted on its own");
    stage.check_frame();
    stage.audit("library with a recorder of another version");
    stage.harness.get_by_role_and_label(Role::Button, "Restart recorder").click();
    stage.until("the restarted recorder to answer", is_current);
    stage.settle();
    assert!(stage.world.recorder.commands().contains(&Command::Shutdown), "asked to stop first");
    assert_eq!(stage.world.recorder.starts(), 1, "then started again");
    assert!(stage.harness.query_by_role_and_label(Role::Alert, &sentence).is_none());
    assert_eq!(stage.state_line(), "Counter-Strike 2, keeping the last 1:30");
}

/// The recorder asked to stop closes the app's connection before it has gone: another instance
/// of its pipe still takes a connection, and its single-instance marker outlasts the pipe, so the
/// first start after it steps aside. The restart waits for the pipe to go and starts again.
#[test]
fn a_restart_outlasts_the_old_recorder_s_slow_exit() {
    let mut stage = started("restart-slow");
    stage.world.recorder.set_version("0.0.1");
    stage.until("the older version to show", is_older);
    stage.settle();
    stage.world.recorder.hold_exit();
    stage.harness.get_by_role_and_label(Role::Button, "Restart recorder").click();
    stage.until_recorder("the stop to be asked", |recorder| {
        recorder.commands().contains(&Command::Shutdown)
    });
    stage.world.recorder.exit_slowly();
    // The real pipe closes on its last command. Each following start finishes in the
    // fake itself, so the link steps its retry clock on receipt of the start report.
    stage.until("the restarted recorder to answer", is_current);
    stage.settle();
    assert_eq!(*stage.harness.state().link.state(), LinkState::Connected);
    assert_eq!(stage.world.recorder.starts(), 2, "the first start stepped aside on the marker");
    assert_eq!(stage.state_line(), "Counter-Strike 2, keeping the last 1:30");
}
