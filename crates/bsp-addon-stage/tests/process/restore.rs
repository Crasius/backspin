//! Clips that lie in the cloud and are missing here: a library that comes back on another PC, and
//! a clip the user deleted here that does not.

use std::fs;
use std::path::Path;

use bsp_ipc::storage::message::FromStorage;
use bsp_ipc::storage::message::action::BRING_BACK;
use bsp_model::stats::RecorderState;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, Chosen, LibraryScan, Trigger, delete_clips, set_tags};

use super::page::Model;
use super::rig::{Ask, OWN, Rig, Running, addon_id, clip_id, in_game};
use super::service::problem;
use super::uploads::{first_block, ready};

const GB: u64 = 1_000_000_000;

pub fn library_of(rig: &Rig) -> LibraryScan {
    library::scan(&Catalogue::of(&rig.paths))
}

/// Uploads the clips `clips` of `rig`, which are due.
fn upload(rig: &Rig, clips: u128) {
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    running.all_changed(1..=clips);
    running.stop();
}

/// Nothing of the clips and of what the add-on knew is left, as on a PC that was set up again.
pub fn set_up_again(rig: &Rig) {
    fs::remove_dir_all(rig.paths.clips_dir()).expect(OWN);
    forget(rig);
}

fn forget(rig: &Rig) {
    let known = rig.paths.addon_dir(&addon_id()).join("known-clips.json");
    // The uploads since a look wrote the file; none, when it was the last to write.
    drop(fs::remove_file(known.with_extension("log")));
    fs::remove_file(known).expect(OWN);
}

/// Blocks until the page shows `missing` clips after a look of its own.
pub fn shows_missing(running: &Running<'_>, missing: u32) -> Model {
    running.until(|page| page.adding.is_none() && page.missing == missing)
}

/// Regression: after Windows was set up again the library stayed empty, though every clip was in
/// the cloud. They come back while a game runs, with their picture and tags and without their
/// video; they play and can be brought back.
#[test]
fn net_the_library_comes_back_on_a_pc_that_was_set_up_again() {
    let rig = Rig::signed_in(GB);
    let videos = [rig.clip(1, 300_000), rig.clip(2, 200_000), rig.clip(3, 1000)];
    let entry = library::read_entry(&videos[1]).expect(OWN);
    set_tags(&Catalogue::of(&rig.paths), &entry, &["ace".to_owned()]).expect(OWN);
    let bytes = fs::read(&videos[0]).expect(OWN);
    upload(&rig, 3);
    set_up_again(&rig);

    let running = rig.run(Some(in_game()));
    running.message("a clip came back", |message| {
        matches!(message, FromStorage::ClipChanged { .. }).then_some(())
    });
    shows_missing(&running, 0);
    let found = library_of(&rig);
    assert!(found.entries.is_empty() && found.notes.is_empty(), "{:?}", found.notes);
    let mut ids: Vec<_> = found.remote_only.iter().map(|entry| entry.id).collect();
    ids.sort();
    assert_eq!(ids, [clip_id(1), clip_id(2), clip_id(3)]);
    let tagged = found.remote_only.iter().find(|entry| entry.id == clip_id(2)).expect(OWN);
    assert_eq!(tagged.sidecar.tags, ["ace"]);
    assert_eq!(tagged.video_path.file_name(), videos[1].file_name(), "the names stay");
    for entry in &found.remote_only {
        assert_eq!(fs::read(entry.video_path.with_extension("jpg")).expect(OWN), b"a picture");
    }

    assert_eq!(first_block(&running, 1, 1), bytes[..]);
    running.done(running.invoke(BRING_BACK, 1)).expect("the clip comes back to this PC");
    let here = library_of(&rig).entries;
    assert_eq!(here.len(), 1);
    assert_eq!(fs::read(&here[0].video_path).expect(OWN), bytes);
    running.stop();
}

fn delete(rig: &Rig, video: &Path) {
    let chosen = [Chosen::now(library::read_entry(video).expect(OWN))];
    let outcome = delete_clips(&Catalogue::of(&rig.paths), &chosen, Trigger::Owner);
    assert_eq!(outcome.deleted.len(), 1);
}

/// A clip the user deleted here while its copy stayed does not come back by itself, also when it
/// was uploaded and deleted between two looks. The page counts it, and the user can have it back.
#[test]
fn net_a_clip_deleted_here_comes_back_only_when_the_user_asks() {
    let rig = Rig::signed_in(GB);
    let videos = [rig.clip(1, 300_000), rig.clip(2, 200_000)];
    upload(&rig, 2);
    delete(&rig, &videos[0]);

    let running = rig.run(Some(in_game()));
    shows_missing(&running, 1);
    assert_eq!(library_of(&rig).remote_only.len(), 0);
    // Both clicks are one look, and the page says so before the clock moves on.
    running.ask(&Ask::AddClips);
    running.ask(&Ask::AddClips);
    let page = running.until(|page| page.added.is_some());
    assert_eq!((page.added, page.missing, page.is_searching), (Some(1), 0, false));
    let found = library_of(&rig);
    assert_eq!(found.remote_only.len(), 1);
    assert_eq!(found.remote_only[0].id, clip_id(1));
    assert_eq!(found.entries.len(), 1, "the other one was here all along");
    running.stop();
}

/// On a PC that used the account before the add-on kept what it knew, nobody can tell a deleted
/// clip from one of another PC: nothing comes by itself. A look the service breaks off says why
/// and is made again after the next read.
#[test]
fn net_the_first_look_of_a_pc_in_use_only_counts_and_a_broken_one_goes_on() {
    let rig = Rig::signed_in(GB);
    let videos = [rig.clip(1, 300_000), rig.clip(2, 200_000)];
    upload(&rig, 2);
    delete(&rig, &videos[0]);
    forget(&rig);
    rig.service.set(|state| {
        let refused = ("POST", "/storage/read-urls", 503, problem("store-busy"));
        state.once.push(refused);
    });

    let running = rig.run(Some(in_game()));
    let page = running.until(|page| page.not_added.is_some());
    assert_eq!(page.missing, 1);
    running.pass(901);
    let page = running.until(|page| page.not_added.is_none());
    assert_eq!(page.missing, 1);
    assert_eq!(library_of(&rig).remote_only.len(), 0);
    running.stop();
}
