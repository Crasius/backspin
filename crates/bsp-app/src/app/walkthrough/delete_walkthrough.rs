//! A delete of several clips that takes their copies along, against an add-on in memory whose jobs
//! end when the test says so: at most four copies go at once, every card says "Deleting" from the
//! click on, a clip goes only after its copy, a copy that stays keeps its clip with the add-on's
//! reason, and one toast counts the clips that went.

use std::sync::Arc;

use bsp_ipc::storage::message::action::{Action, DELETE_REMOTE};
use bsp_ipc::storage::message::{FromStorage, Outcome, ToStorage};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::copies_walkthrough::ready_with;
use super::selection_walkthrough::{invoked, spoken, toasts};
use super::{Clip, Stage, World};
use crate::app::App;
use crate::app::addons::fake::{self, FakeDial};

const ID: &str = "cloud-s3";
/// The clips, each here and with a copy.
const CLIPS: u128 = 6;
/// The clip whose copy the add-on cannot delete.
const KEPT: u128 = 1;
const WHY: &str = "The cloud storage refused it.";

/// An add-on that offers the delete of every copy and leaves the end of its jobs to the test.
fn dial() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToStorage| match message {
        ToStorage::Hello { .. } => fake::hello(ID),
        ToStorage::ClipActions { ask, clips, .. } => {
            let delete = Action {
                id: DELETE_REMOTE.to_owned(),
                label: "Delete in the cloud storage".to_owned(),
                disabled: None,
            };
            fake::offers(*ask, clips, |_| Some(vec![delete.clone()]))
        }
        _ => Vec::new(),
    }))
}

/// The jobs the add-on was given, each with its clip, in their order.
fn jobs(dial: &FakeDial) -> Vec<(u64, u128)> {
    let sent = dial.sent().into_iter().filter_map(|sent| match sent {
        ToStorage::Invoke { job, clip: Some(clip), .. } => {
            Some((job, clip.parse::<ClipId>().ok()?.as_u128()))
        }
        _ => None,
    });
    sent.collect()
}

fn end(dial: &FakeDial, (job, clip): (u64, u128)) {
    dial.push(if clip == KEPT {
        FromStorage::Failed { job, sentence: WHY.to_owned() }
    } else {
        FromStorage::Done {
            job,
            outcome: Outcome::Changed,
            sentence: Some("The clip was deleted in the cloud storage.".to_owned()),
        }
    });
}

fn started(dial: &Arc<FakeDial>) -> Stage {
    let world = World::new("delete-with-copies");
    for n in 1..=CLIPS {
        let entry = Clip::new(n).write(&world.scratch.paths());
        let copy = ClipCopy {
            addon: AddonId::cloud_s3(),
            label: "Backblaze B2 \u{b7} backspin".to_owned(),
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
    }
    ready_with(world, dial)
}

#[test]
fn several_clips_go_after_their_copies_and_one_whose_copy_stays_stays() {
    let dial = dial();
    let mut stage = started(&dial);
    stage.harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    stage.settle();
    let delete = "Delete the 6 clips selected";
    stage.harness.get_by_role_and_label(Role::Button, delete).click();
    stage.settle();
    let also = "Also delete the 6 copies on Backblaze B2";
    stage.harness.get_by_role_and_label(Role::CheckBox, also).click();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Delete 6 clips").click();
    stage.settle();
    assert_eq!(invoked(&dial, DELETE_REMOTE).len(), 4, "four copies at once");
    for n in 1..=CLIPS {
        assert!(spoken(&stage, n).contains("deleting"), "round {n}: {}", spoken(&stage, n));
        assert!(stage.harness.state().library.is_here(ClipId::from_u128(n)), "round {n} waits");
    }

    let first = jobs(&dial);
    for job in &first {
        end(&dial, *job);
    }
    stage.until("the two that waited to start", |_| jobs(&dial).len() == 6);
    for job in jobs(&dial).split_off(first.len()) {
        end(&dial, job);
    }
    let kept = ClipId::from_u128(KEPT);
    stage.until("the clips to go and the toast to count them", |app| {
        app.library.entries().len() == 1 && !app.library.is_in_batch(kept)
    });
    stage.settle();
    assert!(stage.harness.state().library.is_here(kept), "its copy stayed, so it stays");
    assert!(!spoken(&stage, KEPT).contains("deleting"), "{}", spoken(&stage, KEPT));
    let mut said = toasts(&stage);
    said.sort_unstable();
    assert_eq!(said, ["Deleted 5 clips permanently.", WHY]);
}

/// Regression (Astra, 30 December): a file the library could not use was noted, and nobody showed the note.
/// The activity says it once, with its folder, however often the library looks.
#[test]
fn a_file_the_library_leaves_out_is_in_the_activity_once() {
    let world = World::new("left-out");
    let entry = Clip::new(1).write(&world.scratch.paths());
    let folder = entry.video_path.parent().unwrap().to_owned();
    std::fs::write(folder.join("broken.json"), b"{").unwrap();
    let mut stage = world.start();
    let said = |app: &App| -> Vec<String> {
        let entries = app.settings.activity().newest_first();
        let about = entries.filter(|own| own.folder.as_ref() == Some(&folder));
        about.map(|own| own.text.clone()).collect()
    };
    stage.until("the first look", |app| !app.library.is_loading());
    stage.settle();
    assert_eq!(said(stage.harness.state()).len(), 1);
    let App { library, background, .. } = &mut **stage.harness.state_mut();
    library.refresh(background);
    stage.settle();
    let words = "\u{201c}broken.json\u{201d} is damaged or does not describe a clip, so the library leaves it out.";
    assert_eq!(said(stage.harness.state()), [words]);
}
