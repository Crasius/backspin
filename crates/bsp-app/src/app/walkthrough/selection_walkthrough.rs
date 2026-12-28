//! A multi-selection that mixes clips here and clips only on their copy (both Bring back and the
//! upload are offered when the selection holds a clip for either), against the add-on in memory:
//! the menu of any selected clip holds the add-on's upload and its Bring back as soon as one
//! selected clip offers each; a pick runs for the clips that offer it and for a clip the add-on has
//! not answered for, which the add-on ends with nothing to say; no clip the entry does not fit gets
//! a job, a pill or a toast; and Escape closes the menu, not the selection.

use std::sync::{Arc, Mutex};

use bsp_addon::message::action::{
    Action, BRING_BACK, DELETE_REMOTE, Does, REMOVE_FROM_PC, UPLOAD_NOW,
};
use bsp_addon::message::slot::{ClipSlot, Phase, Tone};
use bsp_addon::message::{FromAddon, Outcome, ToAddon};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::addons_walkthrough::found;
use super::{Clip, Stage, World};
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::LinkState;
use crate::app::parts::AddonParts;

const ID: &str = "cloud-s3";
const UPLOAD: &str = "Upload to Backblaze B2 (backspin)";
const BACK: &str = "Move back to this PC";
const REMOVE: &str = "Remove from this PC";

/// Round 1 is here without a copy, Round 2 here and up, Round 3 only on its copy, and Round 4
/// is here and up like Round 2, but the add-on never answers what it offers for it.
const HERE: u128 = 1;
const UP: u128 = 2;
const AWAY: u128 = 3;
const SILENT: u128 = 4;

fn clip(n: u128) -> String {
    ClipId::from_u128(n).to_string()
}

fn entry(id: &str, label: &str) -> Action {
    Action {
        id: id.to_owned(),
        label: label.to_owned(),
        icon: None,
        disabled: None,
        does: Does::Runs,
    }
}

/// What the add-on offers for `clip`, as the S3 add-on does (module doc of the constants).
fn offered(clip: &str) -> Option<Vec<Action>> {
    let delete = || entry(DELETE_REMOTE, "Delete in the cloud storage");
    match clip {
        clip if clip == self::clip(HERE) => Some(vec![entry(UPLOAD_NOW, UPLOAD)]),
        clip if clip == self::clip(UP) => Some(vec![entry(REMOVE_FROM_PC, REMOVE), delete()]),
        clip if clip == self::clip(AWAY) => Some(vec![entry(BRING_BACK, BACK), delete()]),
        _ => None,
    }
}

/// The add-on in memory. An upload it has a video to send for is queued and shows in its slots;
/// one it has nothing to do for ends the same way, done with nothing to say, and the slots go
/// out again unchanged. A Bring back of the clip that is away runs until the test ends it; one
/// of a clip whose video is here is done at once with nothing to say.
fn dial() -> Arc<FakeDial> {
    let queued: Arc<Mutex<Vec<String>>> = Arc::default();
    FakeDial::new(Arc::new(move |message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::ClipActions { ask, clips, .. } => fake::offers(*ask, clips, offered),
        ToAddon::Invoke { job, action, clip: Some(clip), .. } => {
            let nothing = FromAddon::Done {
                job: *job,
                outcome: Outcome::Nothing,
                sentence: None,
                copies: None,
            };
            match action.as_str() {
                UPLOAD_NOW => {
                    let mut queued = queued.lock().unwrap();
                    if *clip == self::clip(HERE) {
                        queued.push(clip.clone());
                    }
                    let slots = queued.iter().map(|clip| {
                        let text = "Queued for Backblaze B2".to_owned();
                        ClipSlot::upload(clip.clone(), Phase::Queued, text, Tone::Neutral)
                    });
                    vec![nothing, FromAddon::Slots(slots.collect())]
                }
                BRING_BACK if *clip == self::clip(AWAY) => Vec::new(),
                _ => vec![nothing],
            }
        }
        _ => Vec::new(),
    }))
}

/// The four rounds of the constants, the add-on switched on and ready, every clip selected.
fn started(name: &str, dial: &Arc<FakeDial>) -> Stage {
    let world = World::new(name);
    for n in [HERE, UP, AWAY, SILENT] {
        let entry = Clip::new(n).write(&world.scratch.paths());
        if n == HERE {
            continue;
        }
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
        if n == AWAY {
            std::fs::remove_file(&entry.video_path).unwrap();
        }
    }
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::cloud_s3(), true);
    world.write_settings(&settings);
    let mut parts = world.parts();
    parts.addons = AddonParts {
        found: vec![found(ID, "Cloud S3", bsp_addon::CONTRACT)],
        dial: Arc::clone(dial) as _,
    };
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.until("the add-on to be watched", |_| dial.sent().contains(&ToAddon::Watch { on: true }));
    // The first slots of a connection: nothing on them yet.
    dial.push(FromAddon::Slots(Vec::new()));
    stage.settle();
    // Ctrl+A: a click on a card here would hit the veil of its undecodable test video.
    stage.harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    stage.settle();
    stage
}

/// What a screen reader hears of the card of round `n`.
pub(super) fn spoken(stage: &Stage, n: u128) -> String {
    let label = format!("Round {n},");
    let card = stage.harness.get_by_label_contains(&label);
    card.accesskit_node().label().unwrap_or_default().to_lowercase()
}

/// Whether the card of round `n` is selected.
fn is_selected(stage: &Stage, n: u128) -> bool {
    let label = format!("Round {n},");
    let card = stage.harness.get_by_label_contains(&label);
    card.accesskit_node().is_selected() == Some(true)
}

/// Opens the menu of round `n` and waits for the add-on's entries.
fn open_menu(stage: &mut Stage, n: u128) {
    // The pointer leaves first: the overlay of the tile it rested on grows over its neighbours, and
    // with the collections rail open it covers the next card's middle.
    stage.harness.remove_cursor();
    stage.settle();
    stage.harness.get_by_label_contains(&format!("Round {n},")).click_secondary();
    stage.settle();
}

/// The clips the add-on was asked to run `action` on, sorted.
pub(super) fn invoked(dial: &FakeDial, action: &str) -> Vec<u128> {
    let asked = dial.sent().into_iter().filter_map(|sent| match sent {
        ToAddon::Invoke { action: sent, clip, .. } if sent == action => clip,
        _ => None,
    });
    let mut clips: Vec<u128> =
        asked.filter_map(|clip| clip.parse::<ClipId>().ok()).map(ClipId::as_u128).collect();
    clips.sort_unstable();
    clips
}

pub(super) fn toasts(stage: &Stage) -> Vec<String> {
    stage.harness.state().toasts.standing().map(|toast| toast.text().to_owned()).collect()
}

#[test]
fn a_mixed_selection_offers_the_upload_and_bring_back_from_any_of_its_clips() {
    let dial = dial();
    let mut stage = started("selection-mixed", &dial);
    let has = |stage: &Stage, label: &str| {
        stage.harness.query_by_role_and_label(Role::MenuItem, label).is_some()
    };
    // Both entries from the clip that is here, from the one that is away and from one that
    // offers neither itself; its own entry for one clip stays beside them.
    for n in [HERE, AWAY, UP] {
        open_menu(&mut stage, n);
        assert!(has(&stage, UPLOAD) && has(&stage, BACK), "both in the menu of round {n}");
        assert_eq!(has(&stage, REMOVE), n == UP, "an entry for one clip, round {n}");
        // Escape is the open menu's: the selection stays.
        stage.harness.key_press(egui::Key::Escape);
        stage.settle();
        assert!(!has(&stage, UPLOAD), "the menu closed");
        assert!([HERE, UP, AWAY, SILENT].into_iter().all(|n| is_selected(&stage, n)));
    }

    // The upload, picked on the clip that is away: for the clip with a video to send and for
    // the one the add-on has not answered for, which it ends with nothing to say.
    open_menu(&mut stage, AWAY);
    stage.harness.get_by_role_and_label(Role::MenuItem, UPLOAD).click();
    stage.settle();
    assert_eq!(invoked(&dial, UPLOAD_NOW), [HERE, SILENT]);
    assert!(spoken(&stage, HERE).contains("queued for"), "{}", spoken(&stage, HERE));
    for n in [UP, AWAY, SILENT] {
        assert!(!spoken(&stage, n).contains("queued"), "round {n}: {}", spoken(&stage, n));
    }
    assert_eq!(toasts(&stage), [""; 0], "nothing to say about the clips it does not fit");

    // Bring back, picked on the clip that is here: a job for the clip that is away, which
    // shows on its card; the unanswered clip's ends at once; none for the other two.
    open_menu(&mut stage, HERE);
    stage.harness.get_by_role_and_label(Role::MenuItem, BACK).click();
    stage.until("the Bring back to run", |app| app.addons.job_on(&clip(AWAY)).is_some());
    stage.settle();
    assert_eq!(invoked(&dial, BRING_BACK), [AWAY, SILENT]);
    assert!(spoken(&stage, AWAY).contains("bringing back to this pc"), "{}", spoken(&stage, AWAY));
    for n in [HERE, UP, SILENT] {
        assert!(stage.harness.state().addons.job_on(&clip(n)).is_none(), "no job on round {n}");
        assert!(!spoken(&stage, n).contains("bringing back"), "round {n}: {}", spoken(&stage, n));
    }
    assert_eq!(toasts(&stage), [""; 0], "no error and no success for the clips that are here");

    // Picked again while it runs: the clip that is being brought back gets no second job.
    open_menu(&mut stage, HERE);
    stage.harness.get_by_role_and_label(Role::MenuItem, BACK).click();
    stage.settle();
    assert_eq!(invoked(&dial, BRING_BACK), [AWAY, SILENT, SILENT]);
}
