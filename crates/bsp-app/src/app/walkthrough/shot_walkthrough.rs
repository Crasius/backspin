//! A shot start writes nothing next to a clip ([`crate::shot`]): the app runs on the shot's write
//! seams ([`Parts::without_clip_writes`], what `Parts::for_shot` puts on the disk parts) over a
//! clips folder with two real clips. The library makes its thumbnails, Trim saves a new clip, keeps
//! its points in the sidecar and on the way out, the viewer deletes, and the writes no page offers
//! yet (tags) or that only retention makes are asked of the seams directly. The folder's files and
//! their bytes stay as they were; the pictures land in the shot's own cache.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_model::collection::{CollectionId, Collections, Edit};
use bsp_store::addons::UsableAddons;
use bsp_store::library::{ClipEntry, Trigger};
use bsp_store::retention::Limits;
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::{Clip, World, editor_walkthrough, viewer_walkthrough};
use crate::app::Parts;

/// Every file under `dir` with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for item in fs::read_dir(&folder).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let bytes = fs::read(&path).unwrap();
                found.insert(path, bytes);
            }
        }
    }
    found
}

#[test]
fn a_shot_start_changes_no_file_in_its_clips_folder() {
    let world = World::new("shot-writes");
    let paths = world.scratch.paths();
    let entries: Vec<ClipEntry> =
        [Clip::new(1).real(), Clip::new(2).real()].iter().map(|clip| clip.write(&paths)).collect();
    world.recorder.serve();
    let before = files(paths.clips_dir());
    let parts: Parts = world.parts().without_clip_writes();
    let (writes, editor_files) = (Arc::clone(&parts.writes), Arc::clone(&parts.editor_files));
    let collections = Arc::clone(&parts.collections);
    let delete = parts.delete;
    let mut stage = world.start_with(parts);
    stage.settle();
    let cached = files(&paths.thumbs_dir().unwrap());
    assert!(!cached.is_empty(), "the thumbnails went to the shot's own cache");

    // Trim: "Save as new clip" (the lossless export) is refused and says so, and so is "Trim
    // this clip" (the cut of the clip's own file).
    editor_walkthrough::open(&mut stage, 1);
    editor_walkthrough::trim_to_30(&mut stage);
    stage.harness.get_by_role_and_label(Role::Button, "Save as new clip").click();
    stage.harness.step();
    stage.until("the refused export", |app| !app.stage.editor().is_busy());
    stage.settle();
    let refused = stage.harness.query_by_label_contains("The new clip was not saved");
    assert!(refused.is_some(), "the export says why it wrote nothing");
    assert_eq!(stage.harness.state().library.entries().len(), 2, "no new clip");
    stage.harness.get_by_role_and_label(Role::Button, "Trim this clip").click();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Trim clip").click();
    stage.harness.step();
    stage.until("the refused cut", |app| !app.stage.editor().is_busy());
    stage.settle();
    let refused = stage.harness.query_by_label_contains("Could not trim");
    assert!(refused.is_some(), "the cut says why it changed nothing");
    stage.harness.key_press(Key::Escape);
    stage.harness.step();
    // Back from the editor keeps the selection in the Viewer. Escape there cancels it.
    stage.harness.key_press(Key::Escape);
    stage.harness.step();
    assert!(!stage.harness.state().stage.editor().has_unsaved());
    stage.harness.key_press(Key::Escape);
    stage.until("the stage closed", |app| !app.stage.is_open());
    stage.settle();

    // The viewer's delete is refused.
    viewer_walkthrough::open_viewer(&mut stage, 2);
    stage.harness.key_press(Key::Delete);
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    stage.until("the refused delete", |app| !app.stage.editor().is_busy());
    stage.settle();
    stage.harness.key_press(Key::Escape);
    stage.until("the viewer closed", |app| !app.stage.is_open());
    stage.settle();

    // What no page offers yet, or only retention does.
    let entry = &entries[1];
    let one = std::slice::from_ref(entry);
    assert!(writes.set_tags(entry, &["ace".to_owned()], None).is_err(), "tags");
    assert!(writes.set_favourite(entry, true, None).is_err(), "favourite");
    assert!(writes.rename(entry, "Renamed", None).is_err(), "rename");
    let none = Collections::default();
    assert!(collections.save_definitions(&none).is_err(), "collections file");
    let add = Edit::Add(CollectionId::from_u128(1));
    assert!(collections.edit_membership(entry, add, &none).is_err(), "membership");
    assert!(writes.delete(entry, Trigger::Owner).is_err(), "delete");
    assert!(writes.write_picture(&entry.video_path, b"jpeg").is_err(), "picture");
    assert!(editor_files.update_sidecar(entry, &mut |s| s.favourite = true).is_err(), "sidecar");
    assert!(editor_files.rename(entry, "Renamed").is_err(), "the editor's rename");
    assert!(editor_files.delete(one, Trigger::Owner).is_err(), "the editor's delete");
    let (usable, moving) = (UsableAddons::default(), PathBuf::new());
    let limits = Limits { usable, moving, rule: String::new() };
    assert!(delete(one, &limits).is_err(), "retention's delete");

    assert_eq!(files(paths.clips_dir()), before, "the clips folder as it was, byte for byte");
    stage.audit("library after a shot start's refused writes");
}
