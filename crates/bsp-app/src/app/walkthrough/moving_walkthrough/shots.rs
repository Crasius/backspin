//! The page and the window of a move in their states, in German, dark and light, in a normal and the
//! smallest window (`BSP_SHOTS`).

use std::io;
use std::path::Path;

use bsp_ipc::storage::message::FromStorage;
use bsp_ipc::storage::message::action::{FETCH_VIDEO, UPLOAD_NOW};
use bsp_ipc::storage::message::status::{Activity, Space, Status};
use bsp_model::settings::Theme;
use bsp_model::units::ByteSize;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::hard::{MINIMUM, NORMAL, card_states, window_states};
use super::yard::*;
use crate::app::host::fake::FakeHost;
use crate::app::walkthrough::{Clip, Stage, World, shots_on};

const LOOKS: [(Theme, &str); 2] = [(Theme::Dark, "dark"), (Theme::Light, "light")];

fn shoot(stage: &mut Stage, name: &str) {
    for (size, window) in [(MINIMUM, "small"), (NORMAL, "normal")] {
        stage.harness.set_size(size);
        for (theme, look) in LOOKS {
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            stage.settle();
            shots::save(&mut stage.harness, &format!("{name}-{look}-{window}")).unwrap();
        }
    }
    ui_theme::theme::activate(&stage.harness.ctx, Theme::Dark);
}

/// Clips of a size a user has, in the first place.
fn clips(world: &World, yard: &Yard, bytes: u64) {
    for n in 1..=24 {
        let clip = Clip::new(n).sized(bytes + u64::try_from(n).unwrap() * bytes / 20);
        yard.put(world, n, &clip, S3, n > 18);
    }
}

fn german_words() -> &'static bsp_i18n::Language {
    bsp_i18n::LANGUAGES.iter().find(|language| language.tag == "de").unwrap()
}

/// The app in German on 24 clips of about `bytes`, with a drive that has `free`.
fn german(name: &str, bytes: u64, free: fn(&Path) -> io::Result<ByteSize>) -> (Stage, Kept) {
    let (world, yard) = (world(name), Yard::new());
    clips(&world, &yard, bytes);
    let folder = world.scratch.paths().local_dir().with_file_name("nas-clips");
    std::fs::create_dir_all(&folder).unwrap();
    yard.off.lock().unwrap().push(SHARE);
    let (mut stage, dials, host) = start_beside(world, &yard, &[S3, CLOUD, SHARE], |parts| {
        picks(parts, &folder);
        parts.free_space = free;
    });
    stage.speak(german_words());
    let space = Some(Space { used: 120 * GB, limit: 250 * GB, full: false });
    let status = Status { activity: Activity::Waiting, space, ..Status::default() };
    dials.of(CLOUD).push(FromStorage::Status(status));
    stage.settle();
    (stage, Kept { yard, dials, host })
}

struct Kept {
    yard: std::sync::Arc<Yard>,
    dials: std::sync::Arc<Dials>,
    host: FakeHost,
}

#[expect(clippy::unnecessary_wraps, reason = "the seam's type")]
fn plenty(_: &Path) -> io::Result<ByteSize> {
    Ok(ByteSize::from_bytes(612 * GB))
}

#[expect(clippy::unnecessary_wraps, reason = "the seam's type")]
fn little(_: &Path) -> io::Result<ByteSize> {
    Ok(ByteSize::from_bytes(3 * GB))
}

/// A clip of a minute, and one the folder's copies take in no time.
const LARGE: u64 = 180_000_000;
const SMALL: u64 = 2_000_000;
const OPENS: &str = "Clips verschieben\u{2026}";

/// Picks the tile named `name`.
fn to(stage: &mut Stage, name: &str) {
    pick(stage, name);
}

fn delete(stage: &mut Stage) {
    stage.harness.get_by_role_and_label(Role::RadioButton, "Danach löschen").click();
    stage.settle();
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_window_shots() {
    if !shots_on() {
        return;
    }
    let (mut stage, _kept) = german("shots-window", LARGE, plenty);
    shoot(&mut stage, "card");
    press(&mut stage, OPENS);
    stage.settle();
    shoot(&mut stage, "window-pc");
    to(&mut stage, CLOUD_NAME);
    shoot(&mut stage, "window-storage");
    to(&mut stage, "Ordner");
    shoot(&mut stage, "window-folder");
    delete(&mut stage);
    press(&mut stage, "24 Clips verschieben");
    stage.settle();
    shoot(&mut stage, "question-folder");
    press(&mut stage, "Abbrechen");
    stage.settle();
    to(&mut stage, "Dieser PC");
    press(&mut stage, "24 Clips verschieben");
    stage.settle();
    shoot(&mut stage, "question-pc");
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_obstacles_shots() {
    if !shots_on() {
        return;
    }
    let (mut stage, kept) = german("shots-obstacles", LARGE, little);
    press(&mut stage, OPENS);
    stage.settle();
    shoot(&mut stage, "window-too-little");
    let status =
        Status { activity: Activity::Waiting, can_delete: Some(false), ..Status::default() };
    kept.dials.of(S3).push(FromStorage::Status(status));
    delete(&mut stage);
    shoot(&mut stage, "window-no-right");
    kept.dials.of(CLOUD).kill();
    to(&mut stage, CLOUD_NAME);
    until_says(&mut stage, "wurde beendet");
    shoot(&mut stage, "window-stopped");
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_progress_shots() {
    if !shots_on() {
        return;
    }
    let (mut stage, kept) = german("shots-progress", SMALL, plenty);
    kept.yard.mood().hangs = Some(at(S3, FETCH_VIDEO, 9));
    kept.yard.mood().fails.insert(at(S3, FETCH_VIDEO, 14), "Die Leitung ist abgerissen.");
    press(&mut stage, OPENS);
    stage.settle();
    to(&mut stage, "Ordner");
    press(&mut stage, "24 Clips kopieren");
    until_hangs(&mut stage, &kept.yard);
    shoot(&mut stage, "progress");
    press(&mut stage, "Kopieren der Clips stoppen");
    until_says(&mut stage, "Gestoppt.");
    shoot(&mut stage, "stopped");
    kept.yard.mood().hangs = None;
    press(&mut stage, "Fortsetzen: Clips kopieren");
    until_says(&mut stage, "1 Clip wurde nicht kopiert.");
    shoot(&mut stage, "end-failed");
    kept.yard.mood().fails.clear();
    press(&mut stage, "Wiederholen: Clips kopieren");
    until_says(&mut stage, "Alle Clips sind kopiert.");
    shoot(&mut stage, "end");
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_storage_target_shots() {
    if !shots_on() {
        return;
    }
    let (mut stage, kept) = german("shots-target", LARGE, plenty);
    kept.yard.mood().hangs = Some(at(CLOUD, UPLOAD_NOW, 20));
    press(&mut stage, OPENS);
    stage.settle();
    to(&mut stage, CLOUD_NAME);
    press(&mut stage, "24 Clips kopieren");
    until_hangs(&mut stage, &kept.yard);
    let page = page(&mut stage, CLOUD);
    stage.harness.state_mut().history.open(page);
    stage.settle();
    shoot(&mut stage, "progress-target");
    kept.host.stop(CLOUD, "killed");
    kept.dials.of(CLOUD).kill();
    until_says(&mut stage, "wurde beendet");
    shoot(&mut stage, "progress-ended");
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_hard_window_shots() {
    if shots_on() {
        window_states("shots", german_words(), |stage, name| {
            shoot(stage, &format!("hard-window-{name}"));
        });
    }
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_hard_card_shots() {
    if shots_on() {
        card_states("shots", german_words(), |stage, name| {
            shoot(stage, &format!("hard-card-{name}"));
        });
    }
}
