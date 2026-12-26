use std::fs;

use bsp_model::clip::ClipPlace;
use bsp_model::clip::{ClipKind, ClipMarker, Label, PartMark, Trim};
use bsp_model::event::Mark;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::ByteSize;

use super::*;
use crate::library::update_sidecar;
use crate::scratch::{
    Scratch, copy_of, fixture_text, marker, place_fixture, shown, sidecar, write_clip,
};

fn ids(scan: &LibraryScan) -> Vec<u128> {
    scan.entries.iter().map(|e| e.id.as_u128()).collect()
}

#[test]
fn sidecars_pair_with_their_videos_and_broken_files_become_notes() {
    let scratch = Scratch::new("scan-pair");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Manual, 1_000), b"aaaa");
    write_clip(&paths, "b", &sidecar(2, "cs2", ClipKind::Auto, 3_000), b"bb");
    write_clip(&paths, "c", &sidecar(3, "the-finals", ClipKind::Recording, 2_000), b"c");
    let cs2 = paths.game_dir(&GameId::new("cs2")).unwrap();
    fs::write(cs2.join("broken.json"), b"{\"version\": 1").unwrap();
    fs::write(
        cs2.join("orphan.json"),
        serde_json::to_vec(&sidecar(4, "cs2", ClipKind::Auto, 0)).unwrap(),
    )
    .unwrap();
    fs::write(cs2.join(".b.json.77-0.tmp"), b"half").unwrap();
    fs::write(cs2.join("notes.txt"), b"not a sidecar").unwrap();

    let scan = scan(&paths);
    assert_eq!(ids(&scan), [2, 3, 1], "newest first");
    let first = scan.entries.iter().find(|e| e.id.as_u128() == 1).unwrap();
    assert_eq!(first.size, ByteSize::from_bytes(4));
    assert_eq!(first.video_path, cs2.join("a.mp4"));
    assert_eq!(first.sidecar_path, cs2.join("a.json"));
    let mut problems: Vec<_> = scan
        .notes
        .iter()
        .map(|n| (n.path.file_name().unwrap().to_string_lossy().into_owned(), &n.problem))
        .collect();
    problems.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(
        matches!(problems[0], (ref name, ScanProblem::NotASidecar(_)) if name == "broken.json")
    );
    assert!(matches!(problems[1], (ref name, ScanProblem::VideoMissing) if name == "orphan.json"));
}

#[test]
fn a_rescan_parses_only_new_and_changed_sidecars() {
    let scratch = Scratch::new("scan-incremental");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Manual, 1_000), b"a");
    let gone = write_clip(&paths, "b", &sidecar(2, "cs2", ClipKind::Auto, 2_000), b"b");
    write_clip(&paths, "c", &sidecar(3, "cs2", ClipKind::Auto, 3_000), b"c");
    assert_eq!(scan(&paths).parsed, 3);
    let unchanged = scan(&paths);
    assert_eq!((unchanged.parsed, ids(&unchanged)), (0, vec![3, 2, 1]));

    let first = unchanged.entries.iter().find(|e| e.id.as_u128() == 1).unwrap();
    update_sidecar(first, |s| s.favourite = true).unwrap();
    write_clip(&paths, "d", &sidecar(4, "the-finals", ClipKind::Auto, 4_000), b"d");
    fs::remove_file(&gone).unwrap();
    fs::remove_file(gone.with_extension("json")).unwrap();
    let changed = scan(&paths);
    assert_eq!((changed.parsed, ids(&changed)), (2, vec![4, 3, 1]));
    assert!(changed.entries.iter().find(|e| e.id.as_u128() == 1).unwrap().sidecar.favourite);
    assert_eq!(scan(&paths).parsed, 0, "the removal was written to the index too");
}

#[test]
fn a_damaged_foreign_or_old_index_means_a_full_scan_not_a_failure() {
    let scratch = Scratch::new("scan-index");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Manual, 1_000), b"a");
    assert_eq!(scan(&paths).parsed, 1, "the first scan writes a valid index");
    let index = paths.library_index_file();
    for content in [
        &b"{ damaged"[..],
        br#"{"version":99,"clips_dir":"","entries":[]}"#,
        br#"{"version":1,"clips_dir":"C:\\elsewhere","entries":[]}"#,
    ] {
        fs::write(&index, content).unwrap();
        let scan = scan(&paths);
        assert_eq!((scan.parsed, scan.entries.len(), scan.notes.len()), (1, 1, 0));
    }
}

#[test]
fn a_copied_clip_with_the_same_id_is_listed_once() {
    let scratch = Scratch::new("scan-duplicate");
    let paths = scratch.paths();
    let original = sidecar(9, "cs2", ClipKind::Manual, 1_000);
    write_clip(&paths, "a", &original, b"a");
    write_clip(&paths, "a - Copy", &original, b"a");
    let scan = scan(&paths);
    assert_eq!(ids(&scan), [9]);
    assert_eq!(scan.notes.len(), 1);
    assert_eq!(scan.notes[0].problem, ScanProblem::DuplicateId(ClipId::from_u128(9)));
}

#[test]
fn the_scan_lists_the_fallback_folders_clips_beside_the_clips_folders() {
    let scratch = Scratch::new("scan-fallback");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Manual, 1_000), b"a");
    let fallback = paths.fallback_game_dir(&GameId::new("cs2")).unwrap();
    let saved = sidecar(2, "cs2", ClipKind::Auto, 2_000);
    fs::write(fallback.join("b.mp4"), b"bb").unwrap();
    fs::write(fallback.join("b.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
    let both = scan(&paths);
    assert_eq!((ids(&both), both.notes.len()), (vec![2, 1], 0));
    assert_eq!(both.entries[0].video_path, fallback.join("b.mp4"));
    assert_eq!(scan(&paths).parsed, 0, "the index holds the sidecars of both folders");
    // A clips folder that is the fallback folder lists each clip once.
    let local = paths.local_dir().to_owned();
    let same = AppPaths::new(paths.config_dir().to_owned(), local, paths.fallback_clips_dir());
    let once = scan(&same);
    assert_eq!((ids(&once), once.notes.len()), (vec![2], 0));
}

#[test]
fn the_version_1_sidecar_fixture_loads() {
    let scratch = Scratch::new("scan-fixture");
    let paths = scratch.paths();
    place_fixture(&paths, "sidecar_v1.json");
    let scan = scan(&paths);
    assert_eq!(scan.notes, []);
    let s = &scan.entries[0].sidecar;
    assert_eq!(s.id, "0190f3c2a1b04c5e9d7a6b5c4d3e2f10".parse().unwrap());
    assert_eq!((s.kind, s.game_name.as_str()), (ClipKind::Auto, "Counter-Strike 2"));
    assert_eq!(s.markers, [ClipMarker { value: 3, ..marker("multi_kill", 20) }]);
    assert_eq!(s.trim, Some(Trim { start: TimeSpan::from_secs(2), end: TimeSpan::from_secs(28) }));
    assert_eq!(s.labels, [Label::Correct { at: TimeSpan::from_secs(20) }, Label::Kept]);
    assert_eq!(s.title.as_deref(), Some("Triple on Mirage"));
    let mark = ("3K".to_owned(), Mark::Diamond);
    assert_eq!(shown(s), (Some("3 kills".to_owned()), vec![mark]), "as before version 6");
}

/// A sidecar of version 5 holds its markers in the shape before they described themselves: it
/// loads with the title and the marks it had, its one-tap and that one-tap's headshot kill as
/// one marker, and with the kinds its markers need.
#[test]
fn the_version_5_sidecar_fixture_loads_with_its_title_and_marks() {
    let scratch = Scratch::new("scan-fixture-5");
    let paths = scratch.paths();
    place_fixture(&paths, "sidecar_v5.json");
    let scan = scan(&paths);
    assert_eq!(scan.notes, []);
    let s = &scan.entries[0].sidecar;
    assert_eq!((s.version, s.copies.len()), (5, 1));
    let double = ClipMarker { value: 2, ..marker("multi_kill", 14) };
    let markers = [marker("one_tap", 12), marker("kill", 14), double, marker("round_win", 20)];
    assert_eq!(s.markers, markers, "one marker for the one-tap");
    let marks = [
        ("One-tap", Mark::Bullet),
        ("Kill", Mark::Diamond),
        ("2K", Mark::Diamond),
        ("Round won", Mark::Square),
    ];
    let marks: Vec<(String, Mark)> = marks.map(|(word, mark)| (word.to_owned(), mark)).into();
    assert_eq!(shown(s), (Some("2 kills, 1 one-tap".to_owned()), marks));
    let ids: Vec<&str> = s.kinds.iter().map(|kind| kind.id.as_str()).collect();
    assert_eq!(ids, ["one_tap", "kill", "multi_kill", "round_win", "headshot"]);
    let missed = Label::Missed { at: TimeSpan::from_secs(9), kind: "headshot".to_owned() };
    assert_eq!(s.labels, [missed, Label::Kept]);
}

/// A sidecar of version 6 describes its markers itself: it is written back as it was read,
/// byte for byte, and its own words win over every table (its highscore is a "Personal best").
#[test]
fn the_version_6_sidecar_fixture_is_written_back_byte_for_byte() {
    let scratch = Scratch::new("scan-fixture-6");
    let paths = scratch.paths();
    let path = place_fixture(&paths, "sidecar_v6.json");
    let scan = scan(&paths);
    assert_eq!(scan.notes, []);
    let s = &scan.entries[0].sidecar;
    assert_eq!(s.version, 6, "read as the file states it; only a write raises it");
    assert!(s.collections.is_empty(), "a file of version 6 is in no collection");
    let (title, marks) = shown(s);
    assert_eq!(title.as_deref(), Some("2 kills, 1 one-tap"));
    let words: Vec<&str> = marks.iter().map(|(word, _)| word.as_str()).collect();
    assert_eq!(words, ["One-tap", "Kill", "2K", "Round won", "Personal best"]);
    assert_eq!(s.markers[4].lead, TimeSpan::from_secs(60));
    crate::atomic::write_json(&path, s).unwrap();
    let written = fs::read_to_string(&path).unwrap();
    assert_eq!(written, fixture_text("sidecar_v6.json").trim_end(), "markers, kinds and the rest");
}

#[test]
fn one_saved_clip_reads_as_the_scan_lists_it() {
    let scratch = Scratch::new("scan-read-entry");
    let paths = scratch.paths();
    let video = write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Manual, 1_000), b"aaaa");
    let read = read_entry(&video).unwrap();
    assert_eq!(scan(&paths).entries, std::slice::from_ref(&read), "the same entry a scan finds");
    assert_eq!(read.size, ByteSize::from_bytes(4));
    fs::remove_file(&read.sidecar_path).unwrap();
    let missing = read_entry(&video).unwrap_err();
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    assert!(missing.to_string().contains("a.json"), "names the file: {missing}");
}

/// A sidecar without its video is a clip only on a copy when it records one that stands
/// for the video, and the problem it always was without one.
#[test]
fn a_sidecar_without_its_video_is_only_on_a_copy_that_stands_for_it() {
    let scratch = Scratch::new("scan-remote-only");
    let paths = scratch.paths();
    for (id, stem, created) in [(1, "kept", 1_000), (2, "up", 2_000), (3, "half", 3_000)] {
        write_clip(&paths, stem, &sidecar(id, "cs2", ClipKind::Auto, created), b"video");
    }
    let first = scan(&paths);
    let entry = |id: u128| first.entries.iter().find(|e| e.id.as_u128() == id).unwrap();
    let (up, half) = (entry(2), entry(3));
    update_sidecar(up, |s| s.copies.push(copy_of(up, true))).unwrap();
    update_sidecar(half, |s| s.copies.push(copy_of(half, false))).unwrap();
    for gone in [up, half] {
        fs::remove_file(&gone.video_path).unwrap();
    }
    let library = scan(&paths);
    assert_eq!(ids(&library), [1]);
    let remote = &library.remote_only;
    assert_eq!(remote.iter().map(|e| e.id.as_u128()).collect::<Vec<_>>(), [2]);
    assert_eq!((remote[0].size, remote[0].modified), (up.size, up.modified), "the copy's");
    assert_eq!(remote[0].video_path, up.video_path, "where the video was");
    assert_eq!(library.notes.len(), 1, "{:?}", library.notes);
    assert_eq!(library.notes[0].problem, ScanProblem::VideoMissing);
    assert_eq!(
        library.notes[0].path, half.sidecar_path,
        "a copy that does not stand proves nothing"
    );
    assert_eq!(scan(&paths).remote_only, library.remote_only, "from the index alike");
    assert_eq!(library.entries[0].place(), ClipPlace::ThisPc);
}

/// A clip only on a copy reads by its video path as the scan lists it in `remote_only`, the
/// copy's size and time, while `read_entry` still wants the video; without a copy that stands
/// for the video it is nowhere whole, and the error names the video.
#[test]
fn a_clip_only_on_a_copy_reads_by_its_video_path_as_the_scan_lists_it() {
    let scratch = Scratch::new("scan-read-listed");
    let paths = scratch.paths();
    let video = write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 1_000), b"video");
    let here = read_listed(&video).unwrap();
    assert_eq!(here, read_entry(&video).unwrap(), "a clip here reads as read_entry reads it");
    let up = update_sidecar(&here, |s| s.copies.push(copy_of(&here, true))).unwrap();
    fs::remove_file(&video).unwrap();
    let away = read_listed(&video).unwrap();
    assert_eq!(scan(&paths).remote_only, std::slice::from_ref(&away), "the entry a scan finds");
    assert_eq!((away.size, away.modified), (up.size, up.modified), "the copy's");
    assert_eq!(read_entry(&video).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    update_sidecar(&away, |s| s.copies.clear()).unwrap();
    let nowhere = read_listed(&video).unwrap_err();
    assert_eq!(nowhere.kind(), std::io::ErrorKind::NotFound);
    assert!(nowhere.to_string().contains("a.mp4"), "names the video: {nowhere}");
}

/// A clip whose video is here and whose copy stands for it is on this PC and on the copy's
/// target; a copy of its sidecar without a video is a duplicate, and the clip beside its video
/// wins although the copy's path sorts first.
#[test]
fn a_clip_here_with_a_standing_copy_is_in_both_places_and_listed_once() {
    let scratch = Scratch::new("scan-both");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(5, "cs2", ClipKind::Manual, 1_000), b"video");
    let entry = scan(&paths).entries.remove(0);
    let entry = update_sidecar(&entry, |s| s.copies.push(copy_of(&entry, true))).unwrap();
    assert_eq!(entry.place(), ClipPlace::ThisPcAnd { label: "R2".to_owned() });
    assert_eq!(entry.standing_copy_of_video(), entry.sidecar.copies.first());
    let game = paths.game_dir(&GameId::new("cs2")).unwrap();
    fs::write(game.join("a - Copy.json"), serde_json::to_vec(&entry.sidecar).unwrap()).unwrap();
    let library = scan(&paths);
    assert_eq!((ids(&library), library.remote_only.len()), (vec![5], 0));
    assert_eq!(library.notes[0].problem, ScanProblem::DuplicateId(ClipId::from_u128(5)));
    assert_eq!(library.notes[0].path, game.join("a - Copy.json"));
}

/// An index an older build wrote may hold a sidecar parsed without its copies (version 2): it is
/// rebuilt, so a clip only on a copy is never mistaken for a missing video.
#[test]
fn an_index_from_before_the_copies_is_rebuilt() {
    let scratch = Scratch::new("scan-index-v2");
    let paths = scratch.paths();
    let video = write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 1_000), b"video");
    let entry = scan(&paths).entries.remove(0);
    update_sidecar(&entry, |s| s.copies.push(copy_of(&entry, true))).unwrap();
    scan(&paths);
    fs::remove_file(video).unwrap();
    let index = paths.library_index_file();
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    old["version"] = serde_json::json!(2);
    old["entries"][0]["sidecar"].as_object_mut().unwrap().remove("copies");
    fs::write(&index, serde_json::to_vec(&old).unwrap()).unwrap();
    let library = scan(&paths);
    assert_eq!((library.parsed, library.remote_only.len(), library.notes.len()), (1, 1, 0));
}

/// Regression: an index of the build before the move may hold a sidecar parsed without the places
/// the clip was moved away from, and its add-on would upload the clip to one of them again.
#[test]
fn an_index_from_before_the_moves_is_rebuilt() {
    let scratch = Scratch::new("scan-index-v7");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 1_000), b"video");
    let entry = scan(&paths).entries.remove(0);
    let left = copy_of(&entry, true).addon;
    update_sidecar(&entry, |s| s.moved_from.push(left.clone())).unwrap();
    scan(&paths);
    let index = paths.library_index_file();
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    old["version"] = serde_json::json!(7);
    old["entries"][0]["sidecar"].as_object_mut().unwrap().remove("moved_from");
    fs::write(&index, serde_json::to_vec(&old).unwrap()).unwrap();
    assert_eq!(scan(&paths).entries.remove(0).sidecar.moved_from, [left]);
}

/// Regression: a recorder of an older version keeps the index without the parts of a joined video,
/// whose kills of different fights then read as one run.
#[test]
fn an_index_from_before_the_parts_is_rebuilt() {
    let scratch = Scratch::new("scan-index-v8");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Export, 1_000), b"video");
    let entry = scan(&paths).entries.remove(0);
    let part =
        bsp_model::clip::PartMark { at: TimeSpan::ZERO, played: WallTime::from_unix_millis(1_000) };
    update_sidecar(&entry, |s| s.parts.push(part)).unwrap();
    scan(&paths);
    let index = paths.library_index_file();
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    old["version"] = serde_json::json!(8);
    old["entries"][0]["sidecar"].as_object_mut().unwrap().remove("parts");
    fs::write(&index, serde_json::to_vec(&old).unwrap()).unwrap();
    assert_eq!(scan(&paths).entries.remove(0).sidecar.parts, [part]);
}
