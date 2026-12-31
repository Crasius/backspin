//! The card at the top of a storage's page: what the clips use there, by their copies' records.

use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use bsp_store::library::ClipEntry;
use bsp_store::library::catalogue::Catalogue;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::moving_walkthrough::yard::{self, S3, Yard, open_page};
use super::{Clip, Stage};
use crate::app::addons::ui::storage;
use crate::app::nav::Page;

fn shows(stage: &Stage, text: &str) -> bool {
    stage.harness.query_by_label_contains(text).is_some()
}

/// A copy of `entry`'s video at `addon`'s target `target`, labelled `label`, that stands for it.
fn copy_at(entry: &ClipEntry, addon: AddonId, (target, label): (&str, &str)) -> ClipCopy {
    ClipCopy {
        addon,
        label: label.to_owned(),
        target: target.to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: true,
        plays: true,
        detail: serde_json::Value::Null,
    }
}

/// A storage add-on's page says, above its own view, what the clips' copies use on each of its
/// targets and what lives only there; a copy of another add-on is not its. Once a clip's video
/// leaves this PC the figures follow at the library's next read, though the number of clips stays
/// the same.
#[test]
fn a_storage_add_ons_page_says_what_the_clips_use_there() {
    let world = yard::world("addons-storage");
    let paths = world.scratch.paths();
    let b2 = ("main", "Backblaze B2 \u{b7} backspin");
    let (kept, gone) = (300_000_000, 200_000_000);
    let first = Clip::new(1).sized(kept).write(&paths);
    let second = Clip::new(2).sized(gone).write(&paths);
    let third = Clip::new(3).write(&paths);
    for entry in [&first, &second] {
        let copy = copy_at(entry, AddonId::new(S3).unwrap(), b2);
        bsp_store::library::update_sidecar(&Catalogue::of(&paths), entry, |sidecar| {
            sidecar.copies.push(copy);
        })
        .unwrap();
    }
    let nas = copy_at(&third, AddonId::new("share").unwrap(), ("nas", "Network share · NAS"));
    bsp_store::library::update_sidecar(&Catalogue::of(&paths), &third, |sidecar| {
        sidecar.copies.push(nas);
    })
    .unwrap();
    std::fs::remove_file(&second.video_path).unwrap();
    // The page holds the stand-in view, so it answers and rests.
    let (mut stage, _dials, _host) = yard::start(world, &Yard::default(), &[S3]);
    let size = |bytes| bsp_model::units::ByteSize::from_bytes(bytes);
    let there = format!("2 clips, {}", size(kept + gone));
    let line =
        |only: u32, saved: u64| format!("{only} only there, saving {} on this PC", size(saved));
    // What lives only there stands under what is there.
    let under = |stage: &Stage| {
        let row = stage.harness.get_by_role_and_label(Role::Label, &there);
        row.accesskit_node().description()
    };
    assert_eq!(under(&stage), Some(line(1, gone)));
    assert!(!shows(&stage, "Network share · NAS"), "another add-on's copy is not this page's");
    assert!(!shows(&stage, storage::NONE_YET.get()));

    for (width, name) in [(1280.0, "addon-storage-1280"), (1920.0, "addon-storage-1920")] {
        stage.harness.set_size(egui::vec2(width, 900.0));
        for (theme, suffix) in [(Theme::Dark, ""), (Theme::Light, "-light")] {
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            stage.settle();
            if let Some(path) = shots::save(&stage.harness, &format!("{name}{suffix}")).unwrap() {
                assert!(path.is_file(), "{}", path.display());
            }
        }
    }

    // The add-on removed clip 1's video from this PC: the library holds as many clips as before.
    // The library takes its scans while it shows, so the user sees the change from there.
    std::fs::remove_file(&first.video_path).unwrap();
    stage.open(Page::Library);
    let app = &mut **stage.harness.state_mut();
    app.library.refresh(&app.background);
    let id = ClipId::from_u128(1);
    stage.until("the library to read the clip again", |app| !app.library.is_here(id));
    stage.settle();
    open_page(&mut stage, S3);
    assert_eq!(under(&stage), Some(line(2, kept + gone)), "the figures follow");
}
