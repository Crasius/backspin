//! Shots of library management and the cloud upload (`BSP_SHOTS`, rule `ui`, Acceptance), on the
//! library shots' wall and pictures (`shots_walkthrough`): a search, the filter with
//! several filters, the favourites; then each clip's upload state
//! against the cloud add-on in memory (queued, going, waiting for the game, failed with Try again,
//! in the cloud, only in the cloud) and the menu's Move back. They are ignored: they exist for the
//! pictures, and the states they drive are asserted by the walkthroughs of each feature; run them
//! with `BSP_SHOTS` set and `--ignored`.
//!
//! No real place is named: the add-on's place is "Cloud", with no endpoint, bucket or account.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use bsp_addon::message::action::{Action, Does, UPLOAD_NOW};
use bsp_addon::message::slot::{ClipSlot, Phase, Tone};
use bsp_addon::message::{FromAddon, Outcome, Progress, ToAddon};
use bsp_model::addon::AddonId;
use bsp_model::clip::{ClipCopy, ClipKind};
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_store::addons::Discovered;
use bsp_store::library::picture::{self, PICTURE_WIDTH, Stamp};
use bsp_store::library::{self, ClipEntry};
use egui::accesskit::Role;
use egui::{Event, PointerButton, pos2};
use egui_kittest::kittest::{NodeT, Queryable};

use super::shots_walkthrough::{Shot, count_as, hybrid, open_on, open_with, shoot, tile};
use super::{Stage, World};
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::LinkState;
use crate::app::parts::AddonParts;

/// The add-on's id and its place's name on the cards.
const ID: &str = "cloud-s3";
const PLACE: &str = "Cloud";
const UPLOAD: &str = "Upload to Cloud";
const BRING_BACK: &str = "Move back to this PC";
/// The clip only in the cloud, the one the menu's Move back is shot on.
const ONLY_THERE: u128 = 106;
/// Where the pointer rests out of the way: the wall's side padding at the foot.
const AWAY: egui::Pos2 = pos2(8.0, 880.0);

/// The library shots' wall with its heroes and every third clip saved as auto clips, a few more
/// favourites, and `on_disk` changing each clip's entry once it is written.
fn shelf_world(
    name: &str,
    settings: &Settings,
    on_disk: impl Fn(u128, &ClipEntry),
) -> (World, Vec<Shot>) {
    let mut shots = hybrid();
    for (n, shot) in shots.iter_mut().enumerate() {
        if n % 3 == 0 || shot.clip.favourite {
            shot.clip = shot.clip.clone().kind(ClipKind::Auto);
        }
        if matches!(shot.clip.id, 103 | 107 | 204) {
            shot.clip = shot.clip.clone().favourite();
        }
    }
    let world = World::new(name);
    world.write_settings(settings);
    for shot in &shots {
        let entry = shot.clip.write(&world.scratch.paths());
        on_disk(shot.clip.id, &entry);
    }
    world.recorder.serve();
    (world, shots)
}

fn rest_away(stage: &mut Stage) {
    stage.harness.event(Event::PointerMoved(AWAY));
    stage.settle();
}

fn click_button(stage: &mut Stage, name: &str) {
    let at = stage.harness.get_by_role_and_label(Role::Button, name).rect().center();
    stage.click_at(at, PointerButton::Primary);
    stage.settle();
}

/// The entry of an open filter list whose words start with `start`.
fn pick_entry(stage: &mut Stage, start: &str) {
    let at = stage
        .harness
        .query_all_by_role(Role::MenuItemCheckBox)
        .find(|node| node.accesskit_node().label().is_some_and(|label| label.starts_with(start)))
        .unwrap_or_else(|| panic!("an entry {start}"))
        .rect()
        .center();
    stage.click_at(at, PointerButton::Primary);
    stage.settle();
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn media_search_with_results() {
    let (world, shots) = shelf_world("media2-search", &Settings::default(), |_, _| {});
    let mut stage = open_on(world, &shots);
    let search = stage
        .harness
        .query_all_by_role(Role::TextInput)
        .find(|node| node.accesskit_node().label().is_some_and(|label| label.contains("Search")))
        .expect("the search field")
        .rect();
    stage.click_at(search.center(), PointerButton::Primary);
    stage.harness.event(Event::Text("round won".to_owned()));
    stage.settle();
    rest_away(&mut stage);
    let shown = stage.cards().len();
    assert!((1..10).contains(&shown), "the clips whose words hold round won: {shown}");
    shoot(&mut stage, "media2-search");
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn media_filter_with_several_filters() {
    let (world, shots) = shelf_world("media2-filters", &Settings::default(), |_, _| {});
    let mut stage = open_on(world, &shots);
    click_button(&mut stage, "Filter");
    click_button(&mut stage, "Game");
    pick_entry(&mut stage, "Counter-Strike 2");
    click_button(&mut stage, "Moment");
    pick_entry(&mut stage, "Headshot");
    click_button(&mut stage, "Saved as");
    let auto = stage
        .harness
        .query_all_by_role(Role::MenuItemCheckBox)
        .find(|node| node.accesskit_node().label().is_some_and(|label| label.starts_with("Auto")))
        .expect("Auto clip")
        .rect();
    stage.harness.event(Event::PointerMoved(auto.center()));
    stage.settle();
    shoot(&mut stage, "media2-filter-panel");
    stage.click_at(auto.center(), PointerButton::Primary);
    stage.settle();
    stage.click_at(AWAY, PointerButton::Primary);
    stage.settle();
    assert!(stage.harness.query_by_label_contains("Clear all").is_some(), "the chips");
    shoot(&mut stage, "media2-filter-chips");
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn media_favourites() {
    let (world, shots) = shelf_world("media2-favourites", &Settings::default(), |_, _| {});
    let mut stage = open_on(world, &shots);
    click_button(&mut stage, "Filter");
    let favourites =
        stage.harness.query_by_label("Favourites").expect("the favourites switch").rect();
    stage.click_at(favourites.center(), PointerButton::Primary);
    stage.settle();
    stage.click_at(AWAY, PointerButton::Primary);
    stage.settle();
    assert_eq!(stage.cards().len(), 5, "the two heroes and three more");
    shoot(&mut stage, "media2-favourites");
}

/// The cloud add-on in memory: every clip's menu holds the upload, the clip only in the cloud
/// Move back; each pick is taken at once.
fn dial() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::ClipActions { ask, clips, .. } => fake::offers(*ask, clips, |clip| {
            let only_there = clip == ClipId::from_u128(ONLY_THERE).to_string();
            let (id, label) =
                if only_there { ("bring_back", BRING_BACK) } else { (UPLOAD_NOW, UPLOAD) };
            let action = Action {
                id: id.to_owned(),
                label: label.to_owned(),
                icon: None,
                disabled: None,
                does: Does::Runs,
            };
            Some(vec![action])
        }),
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

/// A copy in the cloud that stands for `entry`'s video.
fn copy_of(entry: &ClipEntry) -> ClipCopy {
    ClipCopy {
        addon: AddonId::cloud_s3(),
        label: PLACE.to_owned(),
        target: "main".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: true,
        plays: true,
        detail: serde_json::Value::Null,
    }
}

/// Round 104 and 107 also in the cloud; [`ONLY_THERE`] only there, its picture kept on this PC
/// as the recorder leaves it when the video goes.
fn in_the_cloud(clip: u128, entry: &ClipEntry) {
    if !matches!(clip, 104 | 107 | ONLY_THERE) {
        return;
    }
    library::update_sidecar(entry, |sidecar| sidecar.copies.push(copy_of(entry))).unwrap();
    if clip != ONLY_THERE {
        return;
    }
    let still = ui_editor::test_support::picture_folder()
        .and_then(|folder| ui_editor::test_support::board_picture(&folder, 6))
        .and_then(|path| fs::read(path).ok());
    let (width, height, pixels) = match still
        .and_then(|jpeg| picture::decode(&jpeg, PICTURE_WIDTH).ok())
    {
        Some(still) => (still.width, still.height, still.pixels),
        None => (PICTURE_WIDTH, 459, vec![96; usize::try_from(PICTURE_WIDTH * 459 * 4).unwrap()]),
    };
    let jpeg = picture::encode(width, height, &pixels, Stamp::of(entry)).unwrap();
    picture::write_picture(&entry.video_path, &jpeg).unwrap();
    fs::remove_file(&entry.video_path).unwrap();
}

fn slot(n: u128, phase: Phase, text: &str) -> ClipSlot {
    let tone = if phase == Phase::Failed { Tone::Bad } else { Tone::Neutral };
    ClipSlot::upload(ClipId::from_u128(n).to_string(), phase, text.to_owned(), tone)
}

/// The library shots' wall with the cloud add-on on and ready, and every upload state on a clip.
fn cloud_stage(name: &str, dial: &Arc<FakeDial>) -> Stage {
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::cloud_s3(), true);
    let (world, shots) = shelf_world(name, &settings, in_the_cloud);
    let mut stage = open_with(world, &shots, |parts| {
        let found = vec![Discovered {
            folder: PathBuf::from(format!(r"C:\nowhere\addons\{ID}")),
            manifest: Ok(fake::manifest(ID)),
        }];
        parts.addons = AddonParts { found, dial: Arc::clone(dial) as _ };
    });
    dial.set_wake(stage.wakes.wake());
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.until("the add-on to be watched", |_| dial.sent().contains(&ToAddon::Watch { on: true }));
    count_as(&mut stage, &[(7, 16), (6, 23)]);
    let going = ClipSlot {
        progress: Some(Progress { done: 420, total: 1_000 }),
        rate: Some(4_200_000),
        ..slot(102, Phase::Going, &format!("Uploading to {PLACE}"))
    };
    let game = "A game is running. The upload starts a minute after the game ends.";
    let waits = ClipSlot {
        badge: Some("Waits: game running".to_owned()),
        ..slot(103, Phase::Waiting, game)
    };
    dial.push(FromAddon::Slots(vec![
        slot(101, Phase::Queued, &format!("Queued for {PLACE}")),
        going,
        waits,
        slot(105, Phase::Failed, "The upload stopped: the connection dropped."),
    ]));
    stage.settle();
    stage
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn media_cloud_every_upload_state_on_the_wall() {
    let dial = dial();
    let mut stage = cloud_stage("media2-cloud", &dial);
    rest_away(&mut stage);
    assert!(stage.harness.query_by_role_and_label(Role::Button, "Try again").is_some());
    shoot(&mut stage, "media2-cloud-states");
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn media_cloud_move_back_from_the_menu() {
    let dial = dial();
    let mut stage = cloud_stage("media2-cloud-back", &dial);
    let on = tile(&stage, ONLY_THERE).center();
    stage.click_at(on, PointerButton::Secondary);
    stage.settle();
    let back = stage.harness.get_by_role_and_label(Role::MenuItem, BRING_BACK).rect();
    stage.harness.event(Event::PointerMoved(back.center()));
    stage.harness.run();
    shoot(&mut stage, "media2-cloud-move-back");
}
