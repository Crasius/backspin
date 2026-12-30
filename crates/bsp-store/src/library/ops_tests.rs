use std::fs;

use bsp_model::clip::{ClipKind, SIDECAR_VERSION};
use bsp_model::ids::ClipId;

use super::*;
use crate::library::{CopyPatch, input, patch_copy, picture, scan};
use crate::scratch::{Scratch, copy_of, marker, sidecar, write_clip};

fn only_entry(paths: &AppPaths) -> ClipEntry {
    let scan = scan(&Catalogue::of(paths));
    assert_eq!(scan.entries.len(), 1, "{:?}", scan.notes);
    scan.entries.into_iter().next().unwrap()
}

#[test]
fn a_sidecar_update_is_written_and_an_id_change_is_refused() {
    let scratch = Scratch::new("ops-update");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 1_000), b"a");
    let entry = only_entry(&paths);
    let updated = update_sidecar(&Catalogue::of(&paths), &entry, |s| s.favourite = true).unwrap();
    assert!(updated.sidecar.favourite);
    assert_eq!(only_entry(&paths), updated);
    let refused = update_sidecar(&Catalogue::of(&paths), &updated, |s| s.id = ClipId::from_u128(2))
        .unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(only_entry(&paths), updated);
}

#[test]
fn a_rename_moves_the_pair_keeps_the_id_and_sets_the_title() {
    let scratch = Scratch::new("ops-rename");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Manual, 1_000), b"video");
    let entry = only_entry(&paths);
    fs::write(picture::picture_path(&entry.video_path), b"jpeg").unwrap();
    let renamed = rename(&Catalogue::of(&paths), &entry, " Ace: on Mirage?. ").unwrap();
    assert_eq!(renamed.id, entry.id);
    assert_eq!(renamed.sidecar.title.as_deref(), Some("Ace: on Mirage?."));
    assert_eq!(renamed.video_path.file_name().unwrap(), "Ace_ on Mirage_.mp4");
    assert_eq!(fs::read(&renamed.video_path).unwrap(), b"video");
    assert!(!entry.video_path.exists() && !entry.sidecar_path.exists());
    let moved = fs::read(picture::picture_path(&renamed.video_path)).unwrap();
    assert_eq!(moved, b"jpeg", "the picture keeps its pair");
    assert!(!input::input_path(&renamed.video_path).exists(), "a clip without input has none");
    assert_eq!(only_entry(&paths), renamed);
    // Only the case changes: the same file on NTFS, not a collision.
    let recased = rename(&Catalogue::of(&paths), &renamed, "ACE_ ON MIRAGE_").unwrap();
    assert_eq!(recased.video_path.file_name().unwrap(), "ACE_ ON MIRAGE_.mp4");
}

#[test]
fn a_rename_onto_another_clip_fails_and_changes_nothing() {
    let scratch = Scratch::new("ops-rename-taken");
    let paths = scratch.paths();
    write_clip(&paths, "first", &sidecar(1, "cs2", ClipKind::Manual, 1_000), b"1");
    write_clip(&paths, "second", &sidecar(2, "cs2", ClipKind::Manual, 2_000), b"2");
    let before = scan(&Catalogue::of(&paths)).entries;
    let second = before.iter().find(|e| e.id.as_u128() == 2).unwrap();
    assert_eq!(
        rename(&Catalogue::of(&paths), second, "first").unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(
        rename(&Catalogue::of(&paths), second, " ... ").unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(scan(&Catalogue::of(&paths)).entries, before);
}

#[test]
fn a_new_clip_goes_to_the_fallback_folder_while_its_clips_folder_cannot_be_made() {
    let scratch = Scratch::new("ops-fallback");
    // A file where the clips folder's drive would be: no folder can be made under it.
    let unplugged = scratch.path().join("unplugged");
    fs::write(&unplugged, b"not a folder").unwrap();
    let base = scratch.paths();
    let (config, local) = (base.config_dir().to_owned(), base.local_dir().to_owned());
    let paths = AppPaths::new(config.clone(), local, unplugged.join("Clips"));
    let s = sidecar(5, "cs2", ClipKind::Auto, 1_794_000_615_250);
    let placed = new_clip_path_or_fallback(&paths, &s, s.created).unwrap();
    let video = placed.name.video();
    assert_eq!(video.parent(), Some(paths.fallback_clips_dir().join("cs2").as_path()));
    assert!(!video.exists(), "only the name; the writer makes the file");
    let fell_back = placed.fell_back.unwrap();
    assert_eq!(fell_back.clips_dir, unplugged.join("Clips"));
    assert_eq!(fell_back.fallback_dir, paths.fallback_clips_dir());
    assert!(fell_back.reason.contains("Clips"), "names the folder: {}", fell_back.reason);
    // Neither folder: both reasons.
    let nowhere = AppPaths::new(config, unplugged.join("local"), unplugged.join("Clips"));
    let refused = new_clip_path_or_fallback(&nowhere, &s, s.created).unwrap_err();
    assert!(refused.to_string().contains("the fallback folder"), "{refused}");
    // The drive is back: the next clip goes to the clips folder again.
    fs::remove_file(&unplugged).unwrap();
    let back = new_clip_path_or_fallback(&paths, &s, s.created).unwrap();
    assert_eq!(back.name.video().parent(), Some(paths.clips_dir().join("cs2").as_path()));
    assert_eq!(back.fell_back, None);
}

/// Regression: a clips folder that is there and holds no name ended the save, and the clip was lost.
#[test]
fn a_new_clip_goes_to_the_fallback_folder_when_no_name_can_be_held_in_its_own() {
    let scratch = Scratch::new("ops-fallback-name");
    let paths = scratch.paths();
    let s = sidecar(5, "cs2", ClipKind::Auto, 1_794_000_615_250);
    let held: Vec<_> = (0..99).map(|_| new_clip_path(&paths, &s, s.created).unwrap()).collect();
    let placed = new_clip_path_or_fallback(&paths, &s, s.created).unwrap();
    assert_eq!(
        placed.name.video().parent(),
        Some(paths.fallback_clips_dir().join("cs2").as_path())
    );
    assert_eq!(placed.fell_back.unwrap().clips_dir, paths.clips_dir());
    drop(held);
}

#[test]
fn new_clips_get_readable_free_names_and_their_sidecar_next_to_the_video() {
    let scratch = Scratch::new("ops-new");
    let paths = scratch.paths();
    let s = sidecar(5, "cs2", ClipKind::Auto, 1_794_000_615_250);
    let local = s.created.with_offset_minutes(60);
    let first = new_clip_path(&paths, &s, local).unwrap().video().to_owned();
    assert_eq!(first.file_name().unwrap(), "Game cs2 2026-11-06 22-30-15 Auto clip.mp4");
    fs::write(&first, b"v").unwrap();
    let second = new_clip_path(&paths, &s, local).unwrap().video().to_owned();
    assert_eq!(second.file_name().unwrap(), "Game cs2 2026-11-06 22-30-15 Auto clip (2).mp4");
    let entry = write_new(&Catalogue::of(&paths), &s, &first).unwrap();
    assert_eq!(entry.sidecar_path, first.with_extension("json"));
    assert_eq!(only_entry(&paths), entry);
    assert!(write_new(&Catalogue::of(&paths), &s, &second).is_err(), "the video must exist first");
}

/// The recorder writes sidecars only through `write_new`, which never replaces one, so a
/// sidecar the app edited (here: its tags) survives a second write of the same clip.
#[test]
fn a_new_sidecar_never_replaces_one_the_app_edited() {
    let scratch = Scratch::new("ops-new-twice");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 1_000), b"a");
    let entry = only_entry(&paths);
    let tagged = set_tags(&Catalogue::of(&paths), &entry, &["Funny".to_owned()]).unwrap();
    let again = write_new(
        &Catalogue::of(&paths),
        &sidecar(1, "cs2", ClipKind::Auto, 1_000),
        &entry.video_path,
    );
    assert_eq!(again.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(only_entry(&paths), tagged, "the app's tags stay");
}

#[test]
fn tags_are_stored_in_their_one_spelling_and_the_files_keep_their_names() {
    let scratch = Scratch::new("ops-tags");
    let paths = scratch.paths();
    let mut old = sidecar(1, "cs2", ClipKind::Auto, 1_000);
    old.version = 1;
    write_clip(&paths, "a", &old, b"a");
    let entry = only_entry(&paths);
    let raw = [" For Video ", "clutch", "for-video", "  "].map(str::to_owned);
    let tagged = set_tags(&Catalogue::of(&paths), &entry, &raw).unwrap();
    assert_eq!(tagged.sidecar.tags, ["for-video", "clutch"]);
    assert_eq!(tagged.sidecar.version, SIDECAR_VERSION, "written in today's version");
    assert_eq!(
        (&tagged.video_path, &tagged.sidecar_path),
        (&entry.video_path, &entry.sidecar_path)
    );
    assert_eq!(only_entry(&paths).sidecar.tags, ["for-video", "clutch"], "read back");
    assert_eq!(
        set_tags(&Catalogue::of(&paths), &tagged, &[]).unwrap().sidecar.tags,
        Vec::<String>::new()
    );
}

#[test]
fn a_clip_is_named_after_its_events() {
    let scratch = Scratch::new("ops-named");
    let paths = scratch.paths();
    let mut s = sidecar(5, "cs2", ClipKind::Auto, 1_794_000_615_250);
    s.keep_markers(vec![marker("headshot", 3)]);
    let local = s.created.with_offset_minutes(60);
    let named = new_clip_path(&paths, &s, local).unwrap();
    let file = named.video().file_name().unwrap();
    assert_eq!(file, "Game cs2 2026-11-06 22-30-15 Headshot.mp4");
}

/// Every rewrite of this build keeps the clip's copies (an older build's drops them,
/// `bsp_model::clip::copy`, An older build); a clip only on a copy keeps its card's edits and
/// renames without a video.
#[test]
fn edits_keep_the_copies_and_a_clip_only_on_a_copy_renames_without_its_video() {
    let scratch = Scratch::new("ops-copies");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 1_000), b"video");
    let entry = only_entry(&paths);
    let copy = copy_of(&entry, true);
    let entry =
        update_sidecar(&Catalogue::of(&paths), &entry, |s| s.copies.push(copy.clone())).unwrap();
    let entry = set_tags(&Catalogue::of(&paths), &entry, &["ace".to_owned()]).unwrap();
    let entry = update_sidecar(&Catalogue::of(&paths), &entry, |s| s.favourite = true).unwrap();
    assert_eq!(entry.sidecar.copies, std::slice::from_ref(&copy));
    fs::remove_file(&entry.video_path).unwrap();
    fs::write(picture::picture_path(&entry.video_path), b"jpeg").unwrap();
    let remote_only = scan(&Catalogue::of(&paths)).remote_only.remove(0);
    let renamed = rename(&Catalogue::of(&paths), &remote_only, "Ace").unwrap();
    assert_eq!(renamed.sidecar.copies, [copy], "the copy and its object stay");
    let library = scan(&Catalogue::of(&paths));
    assert_eq!((library.entries.len(), library.notes.len()), (0, 0), "{:?}", library.notes);
    let listed = &library.remote_only[0];
    assert_eq!(listed.sidecar_path.file_name().unwrap(), "Ace.json");
    assert!(listed.sidecar.favourite && listed.sidecar.tags == ["ace"]);
    assert!(picture::picture_path(&listed.video_path).exists(), "the picture followed");
}

#[test]
fn a_rename_takes_the_input_track_along_and_one_that_cannot_follow_leaves_the_clip_as_it_was() {
    let scratch = Scratch::new("ops-rename-input");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Manual, 1_000), b"video");
    let entry = only_entry(&paths);
    let track = input::input_path(&entry.video_path);
    assert_eq!(track.file_name().unwrap(), "a.bspinput");
    fs::write(&track, b"BSPI").unwrap();
    let renamed = rename(&Catalogue::of(&paths), &entry, "Ace").unwrap();
    let moved = input::input_path(&renamed.video_path);
    assert_eq!(fs::read(&moved).unwrap(), b"BSPI", "the input track keeps its pair");
    assert!(!track.exists());

    // A folder under the next name's track: the track cannot follow, so nothing is renamed.
    let blocked = input::input_path(&renamed.video_path.with_file_name("Clutch.mp4"));
    fs::create_dir(&blocked).unwrap();
    assert!(rename(&Catalogue::of(&paths), &renamed, "Clutch").is_err());
    assert!(renamed.video_path.exists() && renamed.sidecar_path.exists(), "the pair stays");
    assert_eq!(fs::read(&moved).unwrap(), b"BSPI", "and so does its input track");
    assert!(!renamed.video_path.with_file_name("Clutch.mp4").exists());
}

#[test]
fn a_clip_only_on_a_copy_renames_its_input_track_too() {
    let scratch = Scratch::new("ops-remote-input");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 1_000), b"video");
    let entry = only_entry(&paths);
    let copy = copy_of(&entry, true);
    let entry = update_sidecar(&Catalogue::of(&paths), &entry, |s| s.copies.push(copy)).unwrap();
    fs::write(input::input_path(&entry.video_path), b"BSPI").unwrap();
    fs::remove_file(&entry.video_path).unwrap();
    let remote_only = scan(&Catalogue::of(&paths)).remote_only.remove(0);
    let renamed = rename(&Catalogue::of(&paths), &remote_only, "Ace").unwrap();
    assert_eq!(fs::read(input::input_path(&renamed.video_path)).unwrap(), b"BSPI");
}

/// An add-on records a copy after the app scanned the clip; the app's edits from that older scan
/// keep it, because every writer changes the file as it is now.
#[test]
fn an_edit_in_the_app_keeps_a_copy_recorded_after_its_scan() {
    let scratch = Scratch::new("ops-late-copy");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 1_000), b"video");
    let scanned = only_entry(&paths);
    assert_eq!(scanned.sidecar.copies, []);
    let copy = copy_of(&scanned, true);
    let patch = CopyPatch::Record(copy.clone());
    assert!(patch_copy(&Catalogue::of(&paths), &scanned.sidecar_path, scanned.id, &patch).unwrap());

    let tagged = set_tags(&Catalogue::of(&paths), &scanned, &["ace".to_owned()]).unwrap();
    assert_eq!(tagged.sidecar.copies, std::slice::from_ref(&copy), "the entry it returns");
    let favourite =
        update_sidecar(&Catalogue::of(&paths), &scanned, |s| s.favourite = true).unwrap();
    let renamed = rename(&Catalogue::of(&paths), &scanned, "Ace").unwrap();
    assert!(favourite.sidecar.tags == ["ace"] && renamed.sidecar.favourite);
    let on_disk = only_entry(&paths);
    assert_eq!(on_disk.sidecar.copies, [copy], "the copy survived three stale edits");
    assert!(on_disk.sidecar.favourite && on_disk.sidecar.tags == ["ace"]);
    assert_eq!(on_disk.sidecar.title.as_deref(), Some("Ace"));
}
