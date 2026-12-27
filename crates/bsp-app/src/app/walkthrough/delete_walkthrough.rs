//! A delete of several clips that takes their copies along, against an add-on in memory whose jobs
//! end when the test says so: at most four copies go at once, every card says "Deleting" from the
//! click on, a clip goes only after its copy, a copy that stays keeps its clip with the add-on's
//! reason, and one toast counts the clips that went.

use std::sync::Arc;

use bsp_addon::message::action::{Action, DELETE_REMOTE, Does};
use bsp_addon::message::{FromAddon, Outcome, ToAddon};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::addons_walkthrough::ready_with;
use super::selection_walkthrough::{invoked, spoken, toasts};
use super::{Clip, Stage, World};
use crate::app::addons::fake::{self, FakeDial};

const ID: &str = "cloud-s3";
/// The clips, each here and with a copy.
const CLIPS: u128 = 6;
/// The clip whose copy the add-on cannot delete.
const KEPT: u128 = 1;
const WHY: &str = "The cloud storage refused it.";

/// An add-on that offers the delete of every copy and leaves the end of its jobs to the test.
fn dial() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::ClipActions { ask, clips, .. } => {
            let delete = Action {
                id: DELETE_REMOTE.to_owned(),
                label: "Delete in the cloud storage".to_owned(),
                icon: None,
                disabled: None,
                does: Does::Runs,
            };
            fake::offers(*ask, clips, |_| Some(vec![delete.clone()]))
        }
        _ => Vec::new(),
    }))
}

/// The jobs the add-on was given, each with its clip, in their order.
fn jobs(dial: &FakeDial) -> Vec<(u64, u128)> {
    let sent = dial.sent().into_iter().filter_map(|sent| match sent {
        ToAddon::Invoke { job, clip: Some(clip), .. } => {
            Some((job, clip.parse::<ClipId>().ok()?.as_u128()))
        }
        _ => None,
    });
    sent.collect()
}

fn end(dial: &FakeDial, (job, clip): (u64, u128)) {
    dial.push(if clip == KEPT {
        FromAddon::Failed { job, sentence: WHY.to_owned() }
    } else {
        FromAddon::Done {
            job,
            outcome: Outcome::Changed,
            sentence: Some("The clip was deleted in the cloud storage.".to_owned()),
            copies: None,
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
        bsp_store::library::update_sidecar(&entry, |sidecar| sidecar.copies.push(copy)).unwrap();
    }
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::cloud_s3(), true);
    world.write_settings(&settings);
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
