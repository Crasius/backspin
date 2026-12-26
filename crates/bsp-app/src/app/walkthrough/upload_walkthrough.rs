//! An upload's life on the wall and in the Viewer (that it worked, how far it is, and no lasting
//! label once it is done), against the add-on in memory: the user's pick shows the clip queued at
//! once, on one clip and on each of a selection of three, before the add-on says anything; the
//! add-on's slots move it from 0 through 50 to 100 %, each message costing a bounded number of
//! frames; a waiting clip says why; a failed one says why and offers "Try again", which asks the
//! add-on again; a clip that went up says "Uploaded" for its moment and then carries only the quiet
//! cloud, with no lasting words. The Viewer's header says the same for the open clip. Shots of each
//! state in both themes.

use std::path::PathBuf;
use std::sync::Arc;

use bsp_addon::message::action::{Action, Does, UPLOAD_NOW};
use bsp_addon::message::slot::{ClipSlot, Phase, Tone};
use bsp_addon::message::{FromAddon, Outcome, Progress, ToAddon};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::settings::{Settings, Theme};
use bsp_store::addons::Discovered;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::viewer_walkthrough::open_viewer;
use super::{Clip, Stage, World};
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::LinkState;
use crate::app::parts::AddonParts;

const ID: &str = "cloud-s3";
const UPLOAD: &str = "Upload to Backblaze B2 (backspin)";
const PLACE: &str = "Backblaze B2";
/// Frames one message of the add-on may cost the wall (our own bound: the frame the link's wake
/// asks for, and one the egui pass may ask for after a change of the tree).
const FRAMES_PER_MESSAGE: u64 = 3;

/// The add-on in memory: every clip's menu holds the upload, and each upload is queued at once
/// (`Done` without a sentence), as the S3 add-on does; its slots come only when the test pushes
/// them.
fn dial() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::ClipActions { ask, clips, .. } => {
            let upload = Action {
                id: UPLOAD_NOW.to_owned(),
                label: UPLOAD.to_owned(),
                icon: None,
                disabled: None,
                does: Does::Runs,
            };
            fake::offers(*ask, clips, |_| Some(vec![upload.clone()]))
        }
        ToAddon::Invoke { job, .. } => {
            vec![FromAddon::Done {
                job: *job,
                outcome: Outcome::Nothing,
                sentence: None,
                copies: None,
            }]
        }
        _ => Vec::new(),
    }))
}

fn clip(n: u128) -> String {
    ClipId::from_u128(n).to_string()
}

/// A slot of round `n` in `phase` saying `text`.
fn slot(n: u128, phase: Phase, text: &str) -> ClipSlot {
    let tone = if phase == Phase::Failed { Tone::Bad } else { Tone::Neutral };
    ClipSlot::upload(clip(n), phase, text.to_owned(), tone)
}

/// The sentence of a wait for a game, as the S3 add-on says it (`bsp_cloud::gate::WaitReason`).
const GAME: &str = "A game is running. The upload starts a minute after the game ends.";

/// Round `n` waiting for a game: the badge and the sentence.
fn waits(n: u128) -> ClipSlot {
    ClipSlot { badge: Some("Waits: game running".to_owned()), ..slot(n, Phase::Waiting, GAME) }
}

/// Round `n` going up: `done` of 1000 bytes at 2 MB/s.
fn going(n: u128, done: u64) -> ClipSlot {
    ClipSlot {
        progress: Some(Progress { done, total: 1_000 }),
        rate: Some(2_000_000),
        portrait: None,
        group: None,
        feed: None,
        ..slot(n, Phase::Going, &format!("Uploading to {PLACE}"))
    }
}

/// Three real clips, the add-on switched on and ready.
fn started(name: &str, dial: &Arc<FakeDial>) -> Stage {
    let world = World::new(name);
    for n in 1..=3 {
        Clip::new(n).real().write(&world.scratch.paths());
    }
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::cloud_s3(), true);
    world.write_settings(&settings);
    let mut parts = world.parts();
    let mut manifest = fake::manifest(ID);
    manifest.name = "Cloud S3".to_owned();
    let folder = PathBuf::from(format!(r"C:\nowhere\addons\{ID}"));
    let found = vec![Discovered { folder, manifest: Ok(manifest) }];
    parts.addons = AddonParts { found, dial: Arc::clone(dial) as _ };
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.until("the add-on to be watched", |_| dial.sent().contains(&ToAddon::Watch { on: true }));
    // The first slots of a connection: nothing on them yet.
    dial.push(FromAddon::Slots(Vec::new()));
    stage.settle();
    stage
}

/// What a screen reader hears of the card of round `n`.
fn spoken(stage: &Stage, n: u128) -> String {
    let label = format!("Round {n},");
    let card = stage.harness.get_by_label_contains(&label);
    card.accesskit_node().label().unwrap_or_default().to_lowercase()
}

/// The clips the add-on was asked to upload, in the order asked.
fn uploads_asked(dial: &FakeDial) -> Vec<u128> {
    let asked = dial.sent().into_iter().filter_map(|sent| match sent {
        ToAddon::Invoke { action, clip, .. } if action == UPLOAD_NOW => clip,
        _ => None,
    });
    asked.filter_map(|clip| clip.parse::<ClipId>().ok()).map(ClipId::as_u128).collect()
}

/// Pushes `message` as the add-on and runs the frames it asks for; how many there were.
fn told(stage: &mut Stage, dial: &FakeDial, message: FromAddon) -> u64 {
    dial.push(message);
    stage.harness.run()
}

/// The state as the user sees it, in both themes (`BSP_SHOTS`).
fn shoot(stage: &mut Stage, name: &str) {
    for (theme, suffix) in [(Theme::Dark, ""), (Theme::Light, "-light")] {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.harness.run();
        if let Some(path) = shots::save(&mut stage.harness, &format!("{name}{suffix}")).unwrap() {
            assert!(path.is_file(), "{}", path.display());
        }
    }
    ui_theme::theme::activate(&stage.harness.ctx, Theme::Dark);
    stage.harness.run();
}

#[test]
fn an_upload_shows_queued_at_once_then_its_progress_its_wait_its_failure_and_its_end() {
    let dial = dial();
    let mut stage = started("upload-feedback", &dial);
    stage.harness.set_size(egui::vec2(1440.0, 900.0));
    stage.harness.run();
    assert!(!spoken(&stage, 2).contains("queued"), "{}", spoken(&stage, 2));

    // One clip: queued from the frame after the pick, before the add-on said anything.
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, UPLOAD).click();
    stage.harness.run();
    assert_eq!(uploads_asked(&dial), [2]);
    assert!(spoken(&stage, 2).contains(", queued for upload"), "{}", spoken(&stage, 2));
    // A selection of three: each card says it at once.
    stage.harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    stage.harness.run();
    stage.harness.get_by_label_contains("Round 3,").click_secondary();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, UPLOAD).click();
    stage.harness.run();
    assert_eq!(uploads_asked(&dial).len(), 4, "{:?}", uploads_asked(&dial));
    for n in 1..=3 {
        assert!(spoken(&stage, n).contains(", queued for upload"), "{n}: {}", spoken(&stage, n));
    }
    stage.harness.key_press(egui::Key::Escape);
    stage.harness.run();
    shoot(&mut stage, "upload-queued");

    // The add-on's slots carry it on: 0, 50 and 100 %, each message a few frames at most.
    let queued = |n| slot(n, Phase::Queued, &format!("Queued for {PLACE}"));
    for done in [0, 500, 1_000] {
        let frames = told(&mut stage, &dial, FromAddon::Slots(vec![going(2, done), queued(1)]));
        assert!(frames <= FRAMES_PER_MESSAGE, "{frames} frames for one message");
        let percent = done / 10;
        let said = spoken(&stage, 2);
        assert!(said.contains(&format!("uploading to backblaze b2: {percent} %")), "{said}");
        if done == 500 {
            assert!(said.contains("2.0 mb/s, under a minute left"), "{said}");
            shoot(&mut stage, "upload-going");
        }
    }
    assert_eq!(stage.harness.run(), 1, "no frame asks for another while it goes");

    // Waiting: the reason on the card itself, the sentence with what ends it.
    told(&mut stage, &dial, FromAddon::Slots(vec![waits(1)]));
    let said = spoken(&stage, 1);
    assert!(said.contains(&format!("waiting to upload. {}", GAME.to_lowercase())), "{said}");
    shoot(&mut stage, "upload-waiting");

    // Done and failed: "Uploaded" for its moment; the failure with its reason and Try again.
    // The add-on writes the copy and says so before its last slots. The library's reread of the
    // sidecar runs on a worker, so its wait costs frames by the worker's real time; it ends
    // before the Done slot, whose moment then counts only the slot's own bounded frames.
    let refused = "The bucket refused the file.";
    let entry = stage.harness.state().library.entry(ClipId::from_u128(2)).unwrap().clone();
    bsp_store::library::update_sidecar(&entry, |sidecar| sidecar.copies.push(copy_of(&entry)))
        .unwrap();
    dial.push(FromAddon::ClipChanged { clip: clip(2) });
    stage.until("the library to read the clip again", |app| {
        app.library.entry(entry.id).is_some_and(|read| !read.sidecar.copies.is_empty())
    });
    stage.settle();
    let end = vec![
        slot(2, Phase::Done, &format!("Uploaded to {PLACE}")),
        slot(3, Phase::Failed, refused),
    ];
    let frames = told(&mut stage, &dial, FromAddon::Slots(end));
    assert!(frames <= FRAMES_PER_MESSAGE, "{frames} frames for one message");
    assert!(spoken(&stage, 2).contains("uploaded to backblaze b2"), "{}", spoken(&stage, 2));
    let said = spoken(&stage, 3);
    assert!(said.contains("upload failed. the bucket refused the file."), "{said}");
    shoot(&mut stage, "upload-done-and-failed");

    // The moment passes on the harness's clock (the card asks for the frame at its end): the
    // quiet cloud, its place only in its words, nothing lasting on it.
    stage.until_drawn("the Uploaded moment to pass", |stage| {
        !spoken(stage, 2).contains("uploaded to backblaze b2")
    });
    let said = spoken(&stage, 2);
    assert!(said.ends_with(", also on backblaze b2"), "{said}");
    assert!(stage.harness.query_by_label("Uploaded").is_none(), "no lasting label");
    shoot(&mut stage, "upload-quiet");

    // Try again asks the add-on again and shows the clip queued at once.
    stage.harness.get_by_role_and_label(Role::Button, "Try again").click();
    stage.harness.run();
    assert_eq!(uploads_asked(&dial).last(), Some(&3), "{:?}", uploads_asked(&dial));
    assert!(spoken(&stage, 3).contains(", queued for upload"), "{}", spoken(&stage, 3));
}

/// The Viewer's panel says what the card says, and its "Try again" asks the add-on again.
#[test]
fn the_viewer_says_the_open_clips_upload_and_tries_again() {
    let dial = dial();
    let mut stage = started("upload-viewer", &dial);
    let refused = "The bucket refused the file.";
    told(&mut stage, &dial, FromAddon::Slots(vec![slot(3, Phase::Failed, refused)]));
    open_viewer(&mut stage, 3);
    let line = format!("Upload failed. {refused}");
    assert!(stage.harness.query_by_label(&line).is_some(), "the panel's line");
    shoot(&mut stage, "upload-viewer-failed");
    // The card under the Viewer has its own, out of reach: the panel's is the live one.
    let is_live = |node: &egui_kittest::Node<'_>| !node.accesskit_node().is_disabled();
    let tries = stage.harness.query_all_by_role_and_label(Role::Button, "Try again");
    tries.filter(is_live).for_each(|node| node.click());
    stage.harness.run();
    assert_eq!(uploads_asked(&dial), [3]);
    assert!(stage.harness.query_by_label("Queued for upload").is_some(), "queued at once");
    told(&mut stage, &dial, FromAddon::Slots(vec![going(3, 420)]));
    let going = format!("Uploading to {PLACE}: 42 %, 2.0 MB/s, under a minute left");
    assert!(stage.harness.query_by_label(&going).is_some(), "the rate and the time left");
    shoot(&mut stage, "upload-viewer-going");
    told(&mut stage, &dial, FromAddon::Slots(vec![waits(3)]));
    assert!(
        stage.harness.query_by_label(&format!("Waiting to upload. {GAME}")).is_some(),
        "its spoken name"
    );
    shoot(&mut stage, "upload-viewer-waiting");
}

/// The copy the add-on records on round 2's sidecar once it is up.
fn copy_of(entry: &bsp_store::library::ClipEntry) -> ClipCopy {
    ClipCopy {
        addon: AddonId::cloud_s3(),
        label: format!("{PLACE} \u{b7} backspin"),
        target: "main".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: true,
        plays: true,
        detail: serde_json::Value::Null,
    }
}
