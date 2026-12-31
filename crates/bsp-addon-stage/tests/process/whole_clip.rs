//! Everything that belongs to a clip: it goes up with the video, follows when it changes, comes back
//! whole and goes with the copy.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use bsp_cloud::beside::behind;
use bsp_ipc::storage::message::action::{BRING_BACK, DELETE_REMOTE};
use bsp_model::stats::RecorderState;
use bsp_storage::testing::await_files;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::input::{input_path, remove_input};
use bsp_store::library::{self, ClipEntry, CopyPatch, update_sidecar};

use super::restore::{library_of, set_up_again};
use super::rig::{Ask, OWN, Rig, Running, addon_id, clip_id, in_game};
use super::service::{Holds, State};
use super::uploads::ready;

const GB: u64 = 1_000_000_000;

/// The names of what the service holds, each with how many there are.
fn names(state: &State) -> BTreeMap<String, usize> {
    let mut names = BTreeMap::new();
    for object in state.objects.values() {
        *names.entry(object.name.clone()).or_default() += 1;
    }
    names
}

/// The uploads that began so far.
fn begun_in(state: &State) -> usize {
    state.calls.iter().filter(|call| *call == "POST /api/v1/storage/uploads").count()
}

fn begun_of(rig: &Rig) -> usize {
    begun_in(&rig.service.now())
}

/// A run that sends what is due: its line was quiet for longer than the gate asks, counted from the
/// read of the library that found something to send.
fn sending(rig: &Rig) -> Running<'_> {
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    running
}

/// The clip `number` of the library.
fn clip(rig: &Rig, number: u128) -> ClipEntry {
    let found = library_of(rig);
    let mut all = found.entries.into_iter().chain(found.remote_only);
    all.find(|entry| entry.id == clip_id(number)).expect("the library has it")
}

/// Makes the copy of `video` one of before the add-on kept what it sent of the files beside it.
fn forget_what_was_sent(rig: &Rig, video: &Path) {
    let mut copy = Rig::copy(video).expect("it is up");
    copy.sent.clear();
    let entry = library::read_entry(video).expect(OWN);
    let patch = CopyPatch::Record(copy.into_copy_of(addon_id(), "Backspin Cloud"));
    library::patch_copy(&Catalogue::of(&rig.paths), &entry.sidecar_path, entry.id, &patch)
        .expect(OWN);
}

/// Regression: the recorded input stayed on this PC, and a title or a tag set after the upload never
/// reached the cloud, so a library that came back had neither. Now the track goes along, one of a
/// clip that went up without it follows, what changed goes alone and once, and the library that is
/// gone comes back with all of it; what a clip here lost comes back too, and a deleted copy leaves
/// nothing.
#[test]
fn net_a_clip_comes_back_with_everything_that_belonged_to_it() {
    let rig = Rig::signed_in(GB);
    let videos = [rig.clip(1, 300_000), rig.clip(2, 200_000)];
    // More than the service gives out as one of many.
    let track: Vec<u8> = (0..1_500_000_u32).map(|at| at.to_le_bytes()[1]).collect();
    fs::write(input_path(&videos[0]), &track).expect(OWN);
    let running = sending(&rig);
    running.all_changed([1, 2]);
    running.stop();
    let first = Rig::copy(&videos[0]).expect("it is up");
    let mut before = names(&rig.service.now());
    // What lies beside the video names it.
    let label = |kind: &str| format!("Test Game/clip 1.{}.{kind}", first.object);
    let labels =
        [label("bspinput"), label("jpg"), label("json"), "Test Game/clip 1.mp4".to_owned()];
    assert!(labels.iter().all(|name| before.remove(name) == Some(1)), "{before:?}");
    assert_eq!(before.len(), 3, "clip 2 has no track yet: {before:?}");

    update_sidecar(
        &Catalogue::of(&rig.paths),
        &library::read_entry(&videos[0]).expect(OWN),
        |sidecar| {
            sidecar.title = Some("Ace".to_owned());
            sidecar.tags = vec!["clutch".to_owned()];
        },
    )
    .expect(OWN);
    fs::write(input_path(&videos[1]), b"a track").expect(OWN);
    forget_what_was_sent(&rig, &videos[1]);
    let begun = begun_of(&rig);
    let running = sending(&rig);
    // The sidecar of clip 1; the picture, the track and the sidecar of clip 2. What they replace
    // goes once the copy names the new ones. A call counts before it is answered, so the first sidecar
    // of clip 1 has to be gone too.
    rig.service.until("what changed is up", |state| {
        let is_up = begun_in(state) - begun >= 4 && state.uploads.is_empty();
        is_up && state.objects.len() == 8 && !state.objects.contains_key(&first.beside["json"])
    });
    running.stop();
    assert_eq!(names(&rig.service.now()).get(&label("json")), Some(&1));
    assert_eq!(begun_of(&rig) - begun, 4, "{:?}", names(&rig.service.now()));
    let changed = Rig::copy(&videos[0]).expect("it is up");
    assert_eq!((&changed.object, changed.uploaded), (&first.object, first.uploaded));
    assert_eq!(changed.beside["bspinput"], first.beside["bspinput"]);
    assert!(!rig.service.now().objects.contains_key(&first.beside["json"]), "the old one went");

    // Nothing changed: no byte goes, over a read of the library that begins anew.
    let begun = begun_of(&rig);
    let running = sending(&rig);
    running.pass(320);
    running.stop();
    assert_eq!(begun_of(&rig), begun);

    set_up_again(&rig);
    let running = rig.run(Some(in_game()));
    // The app hears of a batch once, by one of its clips.
    running.until(|page| page.adding.is_none() && library_of(&rig).remote_only.len() == 2);
    let back = clip(&rig, 1);
    assert_eq!(fs::read(input_path(&back.video_path)).expect("the track is back"), track);
    assert_eq!(back.sidecar.title.as_deref(), Some("Ace"));
    assert_eq!(back.sidecar.tags, ["clutch"]);
    let second = clip(&rig, 2);
    assert_eq!(fs::read(input_path(&second.video_path)).expect("this one too"), b"a track");
    assert!(!back.video_path.exists() && !second.video_path.exists());
    running.stop();
    let running = sending(&rig);
    running.stop();
    assert_eq!(begun_of(&rig), begun, "what came back is what is there");

    fs::remove_file(input_path(&back.video_path)).expect(OWN);
    fs::remove_file(second.video_path.with_extension("jpg")).expect(OWN);
    let running = rig.run(Some(in_game()));
    let picture = second.video_path.with_extension("jpg");
    // Another PC sent the sidecar of clip 2 anew.
    rig.service.set(|state| {
        let video = Rig::copy(&second.video_path).expect("it is up");
        let mut sidecar = state.objects.remove(&video.beside["json"]).expect("it is there");
        sidecar.name = format!("Test Game/clip 2.{}.json", video.object);
        state.objects.insert("00000000-0000-7000-8000-ffffffffffff".to_owned(), sidecar);
    });
    await_files(picture.parent().expect(OWN), || {
        input_path(&back.video_path).is_file() && picture.is_file()
    });
    assert_eq!(running.page().missing, 0, "a clip that is here is not missing");
    assert_eq!(fs::read(input_path(&back.video_path)).expect(OWN), track);

    fs::remove_file(input_path(&back.video_path)).expect(OWN);
    running.done(running.invoke(BRING_BACK, 1)).expect("the clip comes back to this PC");
    assert_eq!(fs::read(input_path(&back.video_path)).expect("with its track"), track);
    assert_eq!(rig.service.now().objects.len(), 4, "what is left is clip 2");
    running.done(running.invoke(DELETE_REMOTE, 2)).expect("the copy goes");
    assert_eq!(rig.service.now().objects.len(), 0);
    running.stop();
}

/// Regression: a look for clips recorded what an upload here had just sent, before the upload did.
/// That took its copy for a deleted one and deleted the file the copy named by then. The upload
/// records it, the file before goes, and nothing goes twice.
#[test]
fn net_a_look_leaves_what_is_just_sent_from_here_to_its_upload() {
    let rig = Rig::signed_in(GB);
    let video = rig.clip(1, 300_000);
    let running = sending(&rig);
    running.changed(1);
    running.stop();
    let first = Rig::copy(&video).expect("it is up");
    update_sidecar(
        &Catalogue::of(&rig.paths),
        &library::read_entry(&video).expect(OWN),
        |sidecar| {
            sidecar.title = Some("Ace".to_owned());
        },
    )
    .expect(OWN);

    rig.service.set(|state| state.holds = Holds::Completions);
    let running = sending(&rig);
    rig.service.until("the sidecar is stored, unanswered", |state| state.held == 1);
    // A page that opens looks at the cloud: the held answer alone is left after it.
    let is_list = |call: &&String| *call == "GET /api/v1/storage/objects";
    let listed = rig.service.now().calls.iter().filter(is_list).count();
    running.ask(&Ask::Opened);
    rig.service.until("the look is over", |state| {
        state.calls.iter().filter(is_list).count() > listed && state.open == 1
    });
    rig.service.set(|state| state.holds = Holds::Nothing);
    // Four while the answer was held: the sidecar of before and the new one.
    rig.service.until("the upload cleared up", |state| state.objects.len() == 3);
    running.stop();

    let copy = Rig::copy(&video).expect("it is still up");
    let named: Vec<_> = copy.beside.values().chain([&copy.object]).cloned().collect();
    let mut there: Vec<_> = rig.service.now().objects.keys().cloned().collect();
    there.retain(|object| !named.contains(object));
    assert_eq!((named.len(), there), (3, Vec::new()), "nothing else holds space");
    assert!(named.iter().all(|object| rig.service.now().objects.contains_key(object)));
    assert_ne!(copy.beside["json"], first.beside["json"]);
    let entry = library::read_entry(&video).expect(OWN);
    assert_eq!(behind(&entry, &copy, true), [""; 0], "the copy says what was sent");
}

/// Regression: input data the user removed stayed in the cloud, and the next look there brought it
/// back to this PC. It goes from the cloud, and neither the look before that nor a PC that was set
/// up again gets it.
#[test]
fn net_removed_input_goes_from_the_cloud_and_never_comes_back() {
    let rig = Rig::signed_in(GB);
    let video = rig.clip(1, 300_000);
    fs::write(input_path(&video), b"track").expect(OWN);
    let running = sending(&rig);
    running.changed(1);
    running.stop();
    let track = Rig::copy(&video).expect("it is up").beside["bspinput"].clone();

    remove_input(&Catalogue::of(&rig.paths), &library::read_entry(&video).expect(OWN))
        .expect("it goes here");
    // With the track still in the cloud, for the game holds the job that deletes it, a look there
    // brings back the picture that was lost and not the track.
    let picture = video.with_extension("jpg");
    fs::remove_file(&picture).expect(OWN);
    let running = rig.run(Some(in_game()));
    await_files(picture.parent().expect(OWN), || picture.is_file());
    running.stop();
    assert!(!input_path(&video).exists() && rig.service.now().objects.contains_key(&track));

    let sidecar = Rig::copy(&video).expect("it is up").beside["json"].clone();
    let running = sending(&rig);
    rig.service.until("the track is gone and the mark is up", |state| {
        let is_gone = |object: &String| !state.objects.contains_key(object);
        state.objects.len() == 3 && is_gone(&track) && is_gone(&sidecar)
    });
    running.stop();
    assert!(!Rig::copy(&video).expect("it is up").beside.contains_key("bspinput"));

    set_up_again(&rig);
    let running = rig.run(Some(in_game()));
    running.until(|page| page.adding.is_none() && library_of(&rig).remote_only.len() == 1);
    running.stop();
    let back = clip(&rig, 1);
    assert!(back.sidecar.input_removed && !input_path(&back.video_path).exists());
}
