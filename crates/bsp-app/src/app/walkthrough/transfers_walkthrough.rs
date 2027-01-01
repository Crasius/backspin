//! Many uploads and many downloads at once, against the storage in memory: a selection picked in
//! the menu gets one card that says how far all of its clips are, one clip alone gets none. Its X
//! stops what is open and keeps what went; at the end it names the clip that failed, "Try again"
//! asks for that one alone, and no clip has a toast of its own. Shots of the cards (`BSP_SHOTS`).

use std::sync::Arc;

use bsp_ipc::storage::message::action::{Action, BRING_BACK, STOP_UPLOAD, UPLOAD_NOW};
use bsp_ipc::storage::message::slot::{ClipSlot, Phase, Tone};
use bsp_ipc::storage::message::{FromStorage, Outcome, Progress, ToStorage};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::copies_walkthrough::ready_with;
use super::{Clip, Stage, World};
use crate::app::addons::fake::{self, FakeDial};

const ID: &str = "cloud-s3";
const UPLOAD: &str = "Upload to Backblaze B2";
const BACK: &str = "Bring back to this PC";
const MB: u64 = 1_000_000;

/// The storage in memory: every clip's menu holds `action`. An upload's job ends at once, as the
/// real one's does; the end of a Bring back comes from the test, or from a cancel.
fn dial(action: &'static str, label: &'static str) -> Arc<FakeDial> {
    FakeDial::new(Arc::new(move |message: &ToStorage| match message {
        ToStorage::Hello { .. } => fake::hello(ID),
        ToStorage::ClipActions { ask, clips, .. } => {
            let entry = Action { id: action.to_owned(), label: label.to_owned(), disabled: None };
            fake::offers(*ask, clips, |_| Some(vec![entry.clone()]))
        }
        ToStorage::Invoke { job, action, .. } if action != BRING_BACK => {
            vec![FromStorage::Done { job: *job, outcome: Outcome::Nothing, sentence: None }]
        }
        ToStorage::Cancel { job } => {
            vec![FromStorage::Failed { job: *job, sentence: "Stopped.".to_owned() }]
        }
        _ => Vec::new(),
    }))
}

/// The jobs of `action` the storage was asked for, each with its round.
fn asked(dial: &FakeDial, action: &str) -> Vec<(u128, u64)> {
    let asked = dial.sent().into_iter().filter_map(|sent| match sent {
        ToStorage::Invoke { job, action: own, clip } if own == action => Some((clip?, job)),
        _ => None,
    });
    let asked = asked.map(|(clip, job)| (clip.parse::<ClipId>().unwrap().as_u128(), job));
    let mut asked: Vec<(u128, u64)> = asked.collect();
    asked.sort_unstable();
    asked
}

fn slot(n: u128, phase: Phase) -> ClipSlot {
    let text = "Uploading to Backblaze B2".to_owned();
    ClipSlot::upload(ClipId::from_u128(n).to_string(), phase, text, Tone::Neutral)
}

fn shows(stage: &Stage, label: &str) -> bool {
    stage.harness.query_all_by_label_contains(label).next().is_some()
}

fn push(stage: &mut Stage, dial: &FakeDial, message: FromStorage) {
    dial.push(message);
    stage.settle();
}

/// Picks `entry` in the menu of round 3, of the whole selection when `all`.
fn pick(stage: &mut Stage, entry: &str, all: bool) {
    if all {
        stage.harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        stage.settle();
    }
    stage.harness.get_by_label_contains("Round 3,").click_secondary();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, entry).click();
    stage.settle();
}

/// The card as the user sees it, in both themes.
fn shoot(stage: &mut Stage, name: &str) {
    for (theme, suffix) in [(Theme::Light, "-light"), (Theme::Dark, "")] {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.harness.run();
        shots::save(&stage.harness, &format!("{name}{suffix}")).unwrap();
    }
}

#[test]
fn many_uploads_have_one_card_whose_x_stops_the_rest() {
    let world = World::new("transfers-up");
    for n in 1..=4 {
        Clip::new(n).sized(100 * MB).write(&world.scratch.paths());
    }
    let dial = dial(UPLOAD_NOW, UPLOAD);
    let mut stage = ready_with(world, &dial);

    pick(&mut stage, UPLOAD, false);
    assert!(!shows(&stage, "Uploading:"), "one clip says it on its own card");
    pick(&mut stage, UPLOAD, true);
    assert!(shows(&stage, "Uploading: 0 of 4 clips"), "the one on its way is among them");

    let going = ClipSlot {
        progress: Some(Progress { done: 50 * MB, total: 100 * MB }),
        ..slot(2, Phase::Going)
    };
    let queued = |n| slot(n, Phase::Queued);
    let now = vec![slot(1, Phase::Done), going, queued(3), queued(4)];
    push(&mut stage, &dial, FromStorage::Slots(now));
    assert!(shows(&stage, "Uploading: 1 of 4 clips"));
    assert!(shows(&stage, "37 %"), "150 of 400 MB");
    shoot(&mut stage, "transfers-uploading");

    stage.harness.get_by_role_and_label(Role::Button, "Cancel all").click();
    stage.settle();
    let stopped: Vec<u128> = asked(&dial, STOP_UPLOAD).into_iter().map(|(clip, _)| clip).collect();
    assert_eq!(stopped, [2, 3, 4]);
    assert!(shows(&stage, "1 of 4 clips uploaded"), "what went stays");
    shoot(&mut stage, "transfers-stopped");
    // The window has a Close of its own, at its top.
    let closes = stage.harness.query_all_by_role_and_label(Role::Button, "Close");
    closes.max_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap().click();
    stage.settle();
    assert!(!shows(&stage, "clips uploaded"));
}

#[test]
fn many_downloads_say_on_one_card_what_came_of_each() {
    let world = World::new("transfers-back");
    for n in 1..=3 {
        let entry = Clip::new(n).sized(100 * MB).write(&world.scratch.paths());
        let copy = ClipCopy {
            addon: AddonId::cloud_s3(),
            label: "Backblaze B2".to_owned(),
            target: "main".to_owned(),
            size: entry.size,
            file_modified: entry.modified,
            recorded: entry.modified,
            stands_for_video: true,
            plays: true,
            detail: serde_json::Value::Null,
        };
        bsp_store::library::update_sidecar(&world.library(), &entry, |sidecar| {
            sidecar.copies.push(copy);
        })
        .unwrap();
        std::fs::remove_file(&entry.video_path).unwrap();
    }
    let dial = dial(BRING_BACK, BACK);
    let mut stage = ready_with(world, &dial);
    pick(&mut stage, BACK, true);
    let jobs = asked(&dial, BRING_BACK);
    assert_eq!(jobs.len(), 3);
    let job = |n: usize| jobs[n - 1].1;
    assert!(shows(&stage, "Bringing back: 0 of 3 clips"));

    let done = |job| {
        let sentence = Some("The clip is back.".to_owned());
        FromStorage::Done { job, outcome: Outcome::Changed, sentence }
    };
    push(&mut stage, &dial, done(job(1)));
    let progress = Progress { done: 50 * MB, total: 100 * MB };
    push(&mut stage, &dial, FromStorage::Progress { job: job(2), progress });
    assert!(shows(&stage, "Bringing back: 1 of 3 clips"));
    assert!(shows(&stage, "50 %"), "150 of 300 MB");
    shoot(&mut stage, "transfers-downloading");

    push(&mut stage, &dial, done(job(2)));
    let sentence = "The bucket cannot be reached.".to_owned();
    push(&mut stage, &dial, FromStorage::Failed { job: job(3), sentence });
    assert!(shows(&stage, "2 of 3 clips brought back"));
    assert!(shows(&stage, "The bucket cannot be reached."));
    assert_eq!(stage.harness.state().toasts.standing().len(), 0, "the card says it all");
    shoot(&mut stage, "transfers-failed");

    stage.harness.get_by_role_and_label(Role::Button, "Try again").click();
    stage.settle();
    let again = asked(&dial, BRING_BACK);
    assert_eq!(again.iter().map(|(clip, _)| *clip).collect::<Vec<_>>(), [1, 2, 3, 3]);
    assert!(shows(&stage, "Bringing back: 2 of 3 clips"), "the same batch goes on");
    push(&mut stage, &dial, done(again[3].1));
    assert!(shows(&stage, "3 clips brought back"));
    shoot(&mut stage, "transfers-done");
}
