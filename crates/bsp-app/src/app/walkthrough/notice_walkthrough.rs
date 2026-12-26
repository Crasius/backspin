//! The notice at the top of Clips: an open issue of the recorder shows as one sentence with the
//! action that fixes it, and the title row's dot turns to the warning; the action opens the
//! destination that holds the section, scrolled to it, and Back returns to Clips. The notice shows
//! on Clips only. "Hide" puts it away until the set of issues changes, and a cleared issue removes
//! it, room and all.

use bsp_model::settings::HotkeyAction;
use bsp_model::stats::HealthIssue;
use bsp_model::units::ByteSize;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use ui_widgets::feedback::status_line::Dot;

use super::language_walkthrough::choose;
use super::recorder::buffering;
use super::{Stage, World, clips};
use crate::app::App;
use crate::app::nav::{Page, Section};

const HOTKEY: &str = "Another program holds the hotkey for Save clip. Choose another key.";

fn hotkey_taken() -> HealthIssue {
    HealthIssue::HotkeyTaken { action: HotkeyAction::SaveClip }
}

fn shows(stage: &Stage, sentence: &str) -> bool {
    stage.harness.query_by_role_and_label(Role::Alert, sentence).is_some()
}

fn health_count(app: &App) -> usize {
    app.link.status().map_or(0, |status| status.health.len())
}

fn started(name: &str) -> Stage {
    let world = World::new(name);
    world.write_clips(&clips::rounds(1..=6));
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage
}

#[test]
fn the_notices_action_opens_the_destination_that_holds_the_section() {
    let mut stage = started("notice-action");
    assert!(!shows(&stage, HOTKEY));
    // Where a page's title sits with the page scrolled to the top.
    stage.open(Page::Settings(Section::Recording));
    let top = stage.harness.get_by_role_and_label(Role::Heading, "Recording").rect().top();
    stage.open(Page::Library);
    stage.world.recorder.set_status(buffering(), vec![hotkey_taken()]);
    stage.until("the issue to arrive", |app| health_count(app) == 1);
    stage.settle();
    assert!(shows(&stage, HOTKEY), "the issue in one sentence");
    assert_eq!(stage.harness.state().words.state.dot, Dot::Warning, "the title row says so too");
    stage.check_frame();
    let button = stage.harness.get_by_role_and_label(Role::Button, "Hotkey settings");
    let sentence = stage.harness.get_by_role_and_label(Role::Alert, HOTKEY);
    let (button_at, row) = (button.rect(), sentence.rect());
    assert!(row.contains_rect(button_at), "the button sits in its row: {button_at:?} {row:?}");
    assert!(button_at.center().x > row.center().x, "at its end, beside the words");
    button.click();
    stage.settle();
    assert_eq!(stage.page(), Page::Settings(Section::Keys), "Keys holds the hotkeys");
    let keys = stage.harness.get_by_role_and_label(Role::Heading, "Keys").rect();
    assert!((keys.top() - top).abs() < 1.0, "the page of the section: {keys:?}, not {top}");
    assert!(!shows(&stage, HOTKEY), "the notice belongs to the library");
    stage.check_frame();
    stage.harness.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    stage.settle();
    assert_eq!(stage.page(), Page::Library, "Alt+Left goes back");
    assert!(shows(&stage, HOTKEY));
    stage.audit("Clips with a health issue");
}

#[test]
fn a_hidden_notice_comes_back_when_the_issues_change_and_goes_when_they_clear() {
    let mut stage = started("notice-hide");
    let without = stage.cards();
    stage.world.recorder.set_status(buffering(), vec![hotkey_taken()]);
    stage.until("the issue to arrive", |app| health_count(app) == 1);
    stage.settle();
    assert_ne!(stage.cards(), without, "the notice takes its room above the library");
    stage.harness.get_by_role_and_label(Role::Button, "Hide until something changes").click();
    stage.settle();
    assert!(!shows(&stage, HOTKEY), "hidden");
    let disk = HealthIssue::DiskLow { free: ByteSize::from_gib(2) };
    stage.world.recorder.set_status(buffering(), vec![hotkey_taken(), disk]);
    stage.until("the second issue to arrive", |app| health_count(app) == 2);
    stage.settle();
    assert!(shows(&stage, HOTKEY), "a new set of issues shows again");
    assert!(shows(&stage, "The clips drive has only 2.1\u{a0}GB free, so new clips may not fit."));
    stage.check_frame();
    stage.audit("Clips with two health issues");
    stage.world.recorder.set_status(buffering(), Vec::new());
    stage.until("the issues to clear", |app| health_count(app) == 0);
    stage.settle();
    assert!(!shows(&stage, HOTKEY), "a cleared issue leaves the notice");
    assert_eq!(stage.harness.state().words.state.dot, Dot::Live);
    assert_eq!(stage.cards(), without, "the notice is gone, room and all");
}

/// A switch of the language changes the notice's words and the settings, not the problem.
#[test]
fn a_hidden_notice_stays_hidden_in_another_language() {
    let mut stage = started("notice-hide-language");
    let without = stage.cards();
    stage.world.recorder.set_status(buffering(), vec![hotkey_taken()]);
    stage.until("the issue to arrive", |app| health_count(app) == 1);
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Hide until something changes").click();
    stage.settle();
    assert_eq!(stage.cards(), without, "hidden");
    choose(&mut stage, "de");
    assert_eq!(stage.cards(), without, "still hidden");
}
