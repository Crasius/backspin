//! The page and the window of a move in their states, in German, dark and light, in a normal and the
//! smallest window (`BSP_SHOTS`). `BSP_STILLS` names a folder of JPEGs, which are the clips' pictures
//! then in place of plain ones.

use std::io;
use std::path::Path;

use backspin_contract::clip::ClipId;
use backspin_contract::link::FromHost;
use backspin_contract::moving::{ClipUnderWay, MovePage, MoveStand, MoveState, MoveTells};
use bsp_ipc::storage::message::FromStorage;
use bsp_ipc::storage::message::status::{Activity, Space, Status};
use bsp_model::settings::Theme;
use bsp_model::units::ByteSize;
use bsp_store::library::picture::picture_path;
use egui::accesskit::Role;
use egui::{Vec2, vec2};
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::hard::{MINIMUM, NORMAL, card_states, window_states};
use super::yard::*;
use crate::app::host::fake::FakeHost;
use crate::app::walkthrough::{Clip, Stage, World, shots_on};

const WIDTHS: [(Vec2, &str); 4] = [
    (MINIMUM, "small"),
    (vec2(720.0, 900.0), "narrow"),
    (vec2(1000.0, 800.0), "middle"),
    (NORMAL, "normal"),
];
const LOOKS: [(Theme, &str); 2] = [(Theme::Dark, "dark"), (Theme::Light, "light")];

fn shoot(stage: &mut Stage, name: &str) {
    shoot_in(stage, name, &[(MINIMUM, "small"), (NORMAL, "normal")]);
}

fn shoot_in(stage: &mut Stage, name: &str, windows: &[(Vec2, &str)]) {
    for &(size, window) in windows {
        stage.harness.set_size(size);
        for (theme, look) in LOOKS {
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            stage.settle();
            shots::save(&stage.harness, &format!("{name}-{look}-{window}")).unwrap();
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
    let Some(stills) = std::env::var_os("BSP_STILLS") else { return };
    let stills = std::fs::read_dir(stills).unwrap().map(|file| file.unwrap().path());
    let mut stills: Vec<_> = stills.collect();
    stills.sort();
    for (n, still) in (1..=24).zip(stills.iter().cycle()) {
        std::fs::copy(still, picture_path(&yard.entry(n).video_path)).unwrap();
    }
}

fn german_words() -> &'static bsp_i18n::Language {
    bsp_i18n::LANGUAGES.iter().find(|language| language.tag == "de").unwrap()
}

/// The app in German on 24 clips of about `bytes`, with a drive that has `free`.
fn german(name: &str, bytes: u64, free: fn(&Path) -> io::Result<ByteSize>) -> (Stage, Kept) {
    let (world, yard) = (world(name), Yard::default());
    clips(&world, &yard, bytes);
    let folder = world.scratch.paths().local_dir().with_file_name("nas-clips");
    std::fs::create_dir_all(&folder).unwrap();
    yard.off.lock().unwrap().push(SHARE);
    let (mut stage, dials, host) = start_with(world, &yard, &[S3, CLOUD, SHARE], |parts| {
        picks(parts, &folder);
        parts.free_space = free;
    });
    stage.speak(german_words());
    let space = Some(Space { used: 120 * GB, limit: 250 * GB, full: false });
    let status = Status { activity: Activity::Waiting, space, ..Status::default() };
    dials.of(CLOUD).push(FromStorage::Status(status));
    stage.settle();
    (stage, Kept { dials, host })
}

struct Kept {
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

/// A clip of a minute.
const LARGE: u64 = 180_000_000;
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

/// The end of a move with something to say of many clips, and what the host answers when the user wants to see
/// them.
fn many(end: &MoveState) -> (MoveState, Vec<MovePage>) {
    let damaged = "Das Video dort ist beschädigt.";
    let versions = "Private Cloud und Backspin Cloud haben zwei Versionen dieses Clips. Lösche im Menü \
                    des Clips die, die du nicht willst, und versuche es dann erneut.";
    let left = "Der Zugriff wurde verweigert.";
    let clips = |of, from: u128, count: u128, why: &str| MovePage {
        of,
        from: 0,
        clips: (from..from + count).map(|clip| (ClipId(clip), why.to_owned())).collect(),
    };
    let mut stayed = clips(MoveTells::Stayed, 1, 3, damaged);
    stayed.clips.extend(clips(MoveTells::Stayed, 4, 9, versions).clips);
    let pages =
        vec![stayed, clips(MoveTells::Left, 13, 4, left), clips(MoveTells::Twice, 17, 6, "")];
    let why_left = Some(left.to_owned());
    let state = MoveState {
        done: 1449,
        failed: 12,
        why: None,
        left_there: 4,
        why_left,
        twice: 6,
        ..end.clone()
    };
    (state, pages)
}

/// What the user hears of other PCs, of what stayed in the first place and of clips in two versions, on a
/// move that is `going` and one at its `end`.
fn words_of(going: &MoveState, end: &MoveState) -> [(&'static str, MoveState); 4] {
    let (failed, why, under_way) = (0, None, Vec::new());
    let other = "Ein anderer PC verschiebt gerade Clips in Backspin Cloud. Hier geht es von selbst \
                 weiter, sobald er fertig ist.";
    let left = "Der Zugriff wurde verweigert.";
    let versions = "Private Cloud und Backspin Cloud haben zwei Versionen dieses Clips. Lösche im Menü \
                    des Clips die, die du nicht willst, und versuche es dann erneut.";
    let waits = Some(other.to_owned());
    [
        ("other-pc", MoveState { waits, under_way, rate: 0, left_s: None, ..going.clone() }),
        (
            "end-left",
            MoveState {
                done: 1461,
                failed,
                why,
                left_there: 4,
                why_left: Some(left.to_owned()),
                ..end.clone()
            },
        ),
        ("end-twice", MoveState { done: 1461, failed, why: None, twice: 12, ..end.clone() }),
        ("end-versions", MoveState { why: Some(versions.to_owned()), ..end.clone() }),
    ]
}

/// The window with the clips of [`many`], which the user opens from the card.
fn list_shots(stage: &mut Stage, host: &FakeHost, (how, pages): (MoveState, Vec<MovePage>)) {
    says(stage, host, Some(how));
    press(stage, "Clips zeigen");
    for page in pages {
        host.say(FromHost::MovePage(page));
        stage.settle();
    }
    shoot_in(stage, "list", &WIDTHS);
    press(stage, "Schließen");
}

#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_progress_shots() {
    if !shots_on() {
        return;
    }
    let (mut stage, kept) = german("shots-progress", LARGE, plenty);
    let part = |(clip, done)| ClipUnderWay { clip: ClipId(clip), bytes: GB, done: done * GB / 100 };
    let going = MoveState {
        bytes: 312 * GB,
        done: 640,
        done_bytes: 137 * GB,
        rate: 290_000_000,
        left_s: Some(600),
        under_way: [(10, 82), (11, 55), (12, 31), (13, 8)].map(part).to_vec(),
        ..state(way(S3, to_storage(CLOUD), true), 1461, MoveStand::Goes)
    };
    let failed = |stand| MoveState {
        failed: 3,
        why: Some("Das Video dort ist beschädigt.".to_owned()),
        under_way: Vec::new(),
        rate: 0,
        left_s: None,
        stand,
        ..going.clone()
    };
    let full = MoveStand::Holds("Backspin Cloud ist voll.".to_owned());
    let end = MoveState {
        done: 1458,
        done_bytes: 312 * GB,
        took_s: Some(1080),
        ..failed(MoveStand::Ended)
    };
    let few = MoveState { under_way: going.under_way[..1].to_vec(), failed: 3, ..going.clone() };
    let waits = MoveState {
        waits: Some("Es gibt gerade keine Verbindung.".to_owned()),
        ..failed(MoveStand::Goes)
    };
    let words = words_of(&going, &end);
    let states = [
        ("progress", going.clone()),
        ("progress-few", few),
        ("progress-waits", MoveState { failed: 0, why: None, ..waits }),
        (
            "held",
            MoveState { failed: 0, why: None, done: 1204, done_bytes: 258 * GB, ..failed(full) },
        ),
        ("stopped", failed(MoveStand::Stopped)),
        ("end-failed", end.clone()),
        ("end", MoveState { done: 1461, failed: 0, why: None, ..end.clone() }),
        ("end-many", many(&end).0),
    ];
    for (name, state) in states.into_iter().chain(words) {
        says(&mut stage, &kept.host, Some(state));
        for _ in 0..4 {
            stage.harness.run_steps(4);
            stage.settle();
        }
        shoot_in(&mut stage, name, &WIDTHS);
    }
    list_shots(&mut stage, &kept.host, many(&end));
    says(&mut stage, &kept.host, Some(going));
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
