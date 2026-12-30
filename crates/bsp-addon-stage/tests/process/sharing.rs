//! Links to clips: what the menu offers, the file each quality plays, what goes when a link ends or
//! is not made, and that a game changes nothing for them.

use std::fs;
use std::path::Path;

use backspin_contract::view::MenuEntry;
use bsp_ipc::storage::message::action::{DELETE_REMOTE, REMOVE_FROM_PC};
use bsp_ipc::{ExportFailure, VideoAsk};
use bsp_model::clip::{InputOverlay, VideoCodec};
use bsp_model::settings::{Limit, OverlaySettings, Picture, RateCap};
use bsp_model::stats::RecorderState;
use bsp_model::units::Bitrate;
use bsp_storage::testing::{STRIP, Work, in_game};
use bsp_store::library::input::input_path;
use bsp_store::{library, settings_file};
use serde_json::{Value, json};

use super::moves::upload;
use super::rig::{OWN, Rig, Running, addon_id};
use super::service::Holds;
use super::uploads::ready;

const GB: u64 = 1_000_000_000;

pub const SHARE: &str = "Share link";
const AGAIN: &str = "Share again";
const COPY: &str = "Copy link";
const STOP: &str = "Stop sharing";
/// The word in the menu while a link is being made.
const HALT: &str = "Stop making the link";
pub const ORIGINAL: &str = "Original quality";
const SMALL: &str = "Small";

/// A rig whose plan includes links and whose clips go up by hand alone.
fn sharing() -> Rig {
    let rig = Rig::by_hand(GB);
    rig.service.set(|state| state.can_share = Some(true));
    rig
}

fn started(rig: &Rig) -> Running<'_> {
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running
}

/// The entries about links in the menu of clip 1.
fn links(running: &Running<'_>) -> Vec<MenuEntry> {
    running.menu(1).1
}

fn ids(menu: &[MenuEntry]) -> Vec<&str> {
    menu.iter().map(|entry| entry.label.as_str()).collect()
}

/// Shares `clip` by the entry `path` leads to; the address on the clipboard.
pub fn share(running: &Running<'_>, path: &[&str], clip: u128) -> String {
    running.picks(path, clip);
    assert_eq!(running.told(), "Link copied. Anyone with it can watch the clip.");
    running.copied()
}

/// Ends the link of `clip`.
pub fn stop_sharing(running: &Running<'_>, clip: u128) {
    running.picks(&[STOP], clip);
    assert_eq!(running.told(), "The link works no more. Your clip stays.");
}

/// The one link the service holds: its address and what the app said of it.
fn held(rig: &Rig) -> (String, Value) {
    let state = rig.service.now();
    assert_eq!(state.shares.len(), 1, "{:?}", state.shares);
    let (id, share) = state.shares.first_key_value().expect("counted");
    (crate::service::State::link(id), share.clone())
}

/// The bytes of the object `share` names as `name`.
fn object(rig: &Rig, share: &Value, name: &str) -> Vec<u8> {
    let id = share[name].as_str().expect("it is named");
    rig.service.now().objects[id].bytes.clone()
}

/// Nothing a job wrote on this PC is left.
fn assert_no_file_left(rig: &Rig) {
    let folder = rig.paths.addon_dir(&addon_id()).join("share");
    let left: Vec<_> = fs::read_dir(folder).into_iter().flatten().flatten().collect();
    assert!(left.is_empty(), "{left:?}");
}

fn rename(running: &Running<'_>, video: &Path, title: &str) {
    let mut sidecar = library::read_entry(video).expect(OWN).sidecar;
    sidecar.title = Some(title.to_owned());
    let json = serde_json::to_vec(&sidecar).expect(OWN);
    fs::write(video.with_extension("json"), json).expect(OWN);
    running.files_changed();
}

/// Original of a clip with one sound track needs no new file: the clip goes up as it is and its own
/// object plays, beside its picture. The menu then copies the link at once, tells the service of a
/// rename first, and Stop sharing takes the link and the strip, not the clip.
#[test]
fn net_a_clip_with_one_sound_track_is_shared_as_it_lies() {
    let rig = sharing();
    let video = rig.mp4(1, 1);
    let running = started(&rig);
    let menu = links(&running);
    assert_eq!(ids(&menu), [SHARE]);
    let answers: Vec<_> =
        menu[0].entries.iter().map(|own| (own.label.as_str(), own.is_checked)).collect();
    let wanted = [(ORIGINAL, true), ("High", false), ("Balanced", false), (SMALL, false)];
    assert_eq!(answers, wanted, "the default is the original");

    let link = share(&running, &[SHARE, ORIGINAL], 1);
    let (address, told) = held(&rig);
    let copy = Rig::copy(&video).expect("the clip went up");
    assert_eq!(link, address);
    assert_eq!(told["objectId"], json!(copy.object));
    assert_eq!(told["posterId"], json!(copy.sibling("jpg")));
    assert_eq!(
        (&told["previewCount"], object(&rig, &told, "previewId")),
        (&json!(20), STRIP.to_vec())
    );
    assert_eq!((&told["quality"], &told["game"]), (&json!("raw"), &json!("Test Game")));
    assert_eq!(
        (&told["width"], &told["height"], &told["fps"]),
        (&json!(320), &json!(180), &json!(30.0))
    );
    assert!(told["codecs"].as_str().is_some_and(|codecs| codecs.starts_with("av01.")), "{told}");
    assert!(rig.worker.jobs().is_empty(), "no file is made");
    assert_eq!(rig.service.now().objects.len(), 4, "the clip's three and the strip");

    assert_eq!(ids(&links(&running)), [COPY, STOP]);
    let tells = || rig.service.calls("POST /api/v1/shares");
    let copies = || {
        running.picks(&[COPY], 1);
        assert_eq!(running.told(), "Link copied.");
        running.copied()
    };
    let before = tells();
    assert_eq!((copies(), tells()), (link.clone(), before), "it is known");
    rename(&running, &video, "An ace");
    assert_eq!((copies(), tells()), (link.clone(), before + 1), "the page has the old name");
    let (address, told) = held(&rig);
    assert_eq!((address, &told["title"]), (link.clone(), &json!("An ace")));
    assert_eq!((copies(), tells()), (link, before + 1), "told once");

    stop_sharing(&running, 1);
    rig.service.until("the strip is gone", |state| state.objects.len() == 3);
    {
        let state = rig.service.now();
        assert!(state.shares.is_empty());
        assert_eq!(state.objects.len(), 3, "the strip went, the clip stays");
        assert!(state.objects.contains_key(&copy.object) && video.exists());
    }
    assert_eq!(ids(&links(&running)), [SHARE]);
    assert_no_file_left(&rig);
    running.stop();
}

/// A link plays a video and shows a picture: the recorded input beside the clip is in nothing the
/// service is told of it. A new picture of the clip goes up while the link shows the one before,
/// which then goes with the link.
#[test]
fn net_a_link_never_names_the_input_and_keeps_its_picture() {
    let rig = sharing();
    let video = rig.mp4(1, 1);
    fs::write(input_path(&video), b"input").expect(OWN);
    let running = started(&rig);
    share(&running, &[SHARE, ORIGINAL], 1);
    let (_, told) = held(&rig);
    let copy = Rig::copy(&video).expect("the clip went up");
    let input = copy.beside["bspinput"].clone();
    assert!(!told.to_string().contains(&input), "{told}");
    let poster = copy.beside["jpg"].clone();

    running.stop();

    fs::write(video.with_extension("jpg"), b"another picture").expect(OWN);
    let running = started(&rig);
    running.pass(130);
    // Not only in the cloud: an upload that is stopped before it hears so keeps the old picture.
    let picture = || Rig::copy(&video).expect("it is still up").beside["jpg"].clone();
    running.until(|_page| picture() != poster);
    running.stop();
    assert_eq!(rig.service.now().objects[&picture()].bytes, b"another picture");
    assert_eq!(object(&rig, &held(&rig).1, "posterId"), b"a picture");

    let running = started(&rig);
    stop_sharing(&running, 1);
    rig.service.until("the old picture is gone", |state| !state.objects.contains_key(&poster));
    let state = rig.service.now();
    assert!(!state.objects.contains_key(&poster) && state.objects.contains_key(&input));
    drop(state);
    running.stop();
}

/// A browser plays the first sound track alone, so Original of a clip with two gets a file of its own
/// with the same picture; the clip itself stays off the cloud. All of it goes with the link.
#[test]
fn net_a_clip_with_two_sound_tracks_gets_a_mixed_file() {
    let rig = sharing();
    let video = rig.mp4(1, 2);
    let running = started(&rig);
    let _link = share(&running, &[SHARE, ORIGINAL], 1);
    let jobs = rig.worker.jobs();
    assert_eq!((jobs.len(), &jobs[0].video, &jobs[0].source), (1, &VideoAsk::Keep, &video));
    let (_, told) = held(&rig);
    assert_eq!(object(&rig, &told, "posterId"), b"a picture");
    assert_eq!(object(&rig, &told, "previewId"), STRIP);
    assert_eq!(rig.service.now().objects.len(), 3, "the file, the picture, the strip");
    assert!(Rig::copy(&video).is_none());
    assert_no_file_left(&rig);

    // Another run of the program knows the link.
    running.stop();
    let running = started(&rig);
    assert_eq!(ids(&links(&running)), [COPY, STOP]);
    stop_sharing(&running, 1);
    rig.service.until("the link's files are gone", |state| state.objects.is_empty());
    let state = rig.service.now();
    assert!(state.shares.is_empty() && state.objects.is_empty() && video.exists());
    drop(state);
    running.stop();
}

/// Browsers do not play 4:4:4: Original of such a clip is encoded again at its own bitrate, the page
/// is told that it plays everywhere, and the app hears each step and then of the link.
#[test]
fn net_a_clip_in_full_chroma_is_encoded_again_for_its_link() {
    let rig = sharing();
    let video = rig.full_chroma(1);
    let running = started(&rig);
    running.watch_card(1);
    running.picks(&[SHARE, ORIGINAL], 1);
    let steps = [
        "Sharing, step 1 of 3: re-encoding the video",
        "Sharing, step 2 of 3: uploading",
        "Sharing, step 3 of 3: creating the link",
        "Shared: anyone with the link can watch it",
    ];
    for step in steps {
        running.badge(|own| own.as_deref().is_some_and(|own| own.starts_with(step)));
    }
    assert_eq!(running.told(), "Link copied. Anyone with it can watch the clip.");
    let jobs = rig.worker.jobs();
    let bitrate = library::read_entry(&video).expect(OWN).sidecar.video.bitrate;
    let wanted = VideoAsk::Preset {
        codec: VideoCodec::H264,
        limit: Limit::Bitrate(bitrate),
        picture: Picture::Source,
        frame_rate: RateCap::Source,
    };
    assert_eq!((jobs.len(), &jobs[0].video), (1, &wanted));
    assert_eq!(held(&rig).1["quality"], json!("everywhere"));
    stop_sharing(&running, 1);
    running.badge(Option::is_none);
    running.stop();
}

/// The app shows every clip with `overlay` that has none of its own.
fn show(rig: &Rig, overlay: &InputOverlay) {
    let mut base = settings_file::load(&rig.paths).settings;
    base.overlay = OverlaySettings { defaults: overlay.clone(), ..OverlaySettings::default() };
    settings_file::save(&rig.paths, &base).expect(OWN);
}

/// A clip the app shows with its input overlay has it in the video of its link, from the settings
/// or its own, also when the clip is only in the cloud. A clip without recorded input and one whose
/// overlay is off play as they lie. An overlay switched on after the link was made leaves the link
/// and offers a new one.
#[test]
fn net_a_link_shows_the_input_overlay_the_clip_is_shown_with() {
    let rig = sharing();
    let video = rig.mp4(1, 1);
    let on = InputOverlay { on: true, ..InputOverlay::default() };
    let made = std::cell::Cell::new(0);
    let made = || {
        let jobs = rig.worker.jobs();
        jobs[made.replace(jobs.len())..].to_vec()
    };
    show(&rig, &on);
    let running = started(&rig);
    let first = share(&running, &[SHARE, ORIGINAL], 1);
    assert!(made().is_empty(), "no input was recorded: the clip goes up as it is");
    assert_eq!(ids(&links(&running)), [COPY, STOP]);

    fs::write(input_path(&video), b"input").expect(OWN);
    running.files_changed();
    assert_eq!(ids(&links(&running)), [COPY, STOP, AGAIN]);
    assert_eq!(held(&rig).0, first, "it still plays");
    let second = share(&running, &[AGAIN, ORIGINAL], 1);
    let jobs = made();
    assert_eq!((jobs.len(), jobs[0].layers.is_some(), &jobs[0].source), (1, true, &video));
    assert!(matches!(&jobs[0].video, VideoAsk::Preset { picture: Picture::Source, .. }));
    let (address, told) = held(&rig);
    assert_eq!((&address, &told["quality"]), (&second, &json!("everywhere")));
    assert_eq!(ids(&links(&running)), [COPY, STOP], "it has the overlay now");

    // The clip's own overlay goes before the settings'.
    let has_own = |overlay: InputOverlay| {
        let mut sidecar = library::read_entry(&video).expect(OWN).sidecar;
        sidecar.overlay = Some(overlay);
        let json = serde_json::to_vec(&sidecar).expect(OWN);
        fs::write(video.with_extension("json"), json).expect(OWN);
        running.files_changed();
    };
    has_own(InputOverlay::default());
    assert_eq!(ids(&links(&running)), [COPY, STOP, AGAIN]);
    let _plain = share(&running, &[AGAIN, ORIGINAL], 1);
    assert!(made().is_empty(), "switched off for this clip");

    stop_sharing(&running, 1);
    has_own(on);
    show(&rig, &InputOverlay::default());
    assert!(running.done(running.invoke(REMOVE_FROM_PC, 1)).is_ok());
    assert!(!video.exists());
    running.files_changed();
    let _link = share(&running, &[SHARE, SMALL], 1);
    let jobs = made();
    assert_eq!((jobs.len(), jobs[0].layers.is_some()), (1, true));
    assert_ne!(jobs[0].source, video);
    assert_no_file_left(&rig);
    running.stop();
}

/// A clip that is only in the cloud is brought to a file of the job's own first.
#[test]
fn net_a_clip_only_in_the_cloud_is_fetched_for_a_smaller_copy() {
    let rig = sharing();
    let video = rig.mp4(1, 1);
    let running = started(&rig);
    upload(&running);
    assert!(running.done(running.invoke(REMOVE_FROM_PC, 1)).is_ok());
    assert!(!video.exists());
    let _link = share(&running, &[SHARE, SMALL], 1);
    let jobs = rig.worker.jobs();
    let small = VideoAsk::Preset {
        codec: VideoCodec::H264,
        limit: Limit::Bitrate(Bitrate::from_mbps(8)),
        picture: Picture::P1080,
        frame_rate: RateCap::Fps60,
    };
    assert_eq!(jobs[0].video, small, "the Re-encode menu's Small, in H.264");
    assert_ne!(jobs[0].source, video);
    let (_, told) = held(&rig);
    let codecs = told["codecs"].as_str().expect("named").to_owned();
    assert!(codecs.starts_with("avc1.") && codecs.ends_with(", mp4a.40.2"), "{codecs}");
    assert_eq!((&told["quality"], rig.service.now().objects.len()), (&json!("everywhere"), 5));
    assert!(!video.exists(), "the clip stays in the cloud");
    assert_no_file_left(&rig);
    running.stop();
}

/// A link that is not made leaves no file here and none in the cloud, and says why in plain words.
#[test]
fn net_a_link_that_is_not_made_leaves_nothing_behind() {
    let rig = sharing();
    let _video = rig.mp4(1, 2);
    let running = started(&rig);
    rig.worker.does(Work::Fails(ExportFailure::NoEncoder));
    running.picks(&[SHARE, SMALL], 1);
    let why = running.told();
    assert!(why.contains("graphics card") && why.contains("original quality"), "{why}");

    let is_asked = std::sync::Arc::default();
    rig.worker.does(Work::Waits(is_asked));
    running.watch_card(1);
    running.picks(&[SHARE, ORIGINAL], 1);
    let step = "Sharing, step 1 of 3: preparing the video";
    running.badge(|own| own.as_deref().is_some_and(|own| own.starts_with(step)));
    running.picks(&[HALT], 1);
    assert_eq!(running.told(), "No link was made.");
    running.badge(Option::is_none);

    rig.worker.does(Work::Makes);
    rig.service.set(|state| {
        state.once.push(("POST", "/shares", 403, super::service::problem("sharing-not-allowed")));
    });
    running.picks(&[SHARE, ORIGINAL], 1);
    let why = running.told();
    assert!(why.contains("Your plan"), "{why}");
    rig.service.until("nothing is left there", |state| state.objects.is_empty());
    let state = rig.service.now();
    assert!(state.objects.is_empty() && state.uploads.is_empty() && state.shares.is_empty());
    drop(state);
    assert_no_file_left(&rig);
    running.stop();
}

/// Regression (a stopped link worked on): the service made the link when the user stops it. Nobody
/// says that there is none before the service ended it, and its files go.
#[test]
fn net_a_link_stopped_while_the_service_makes_it_is_ended() {
    let rig = sharing();
    let _video = rig.mp4(1, 2);
    let running = started(&rig);
    rig.service.set(|state| state.holds = Holds::Links);
    running.picks(&[SHARE, ORIGINAL], 1);
    rig.service.until("the link is made", |state| state.held > 0);
    running.picks(&[HALT], 1);
    running.settle();
    assert_eq!(ids(&links(&running)), Vec::<&str>::new(), "it is being stopped");
    assert!(running.board.now().told.is_empty(), "nobody knows yet");
    rig.service.set(|state| state.holds = Holds::Nothing);
    assert_eq!(running.told(), "No link was made.");
    assert!(rig.service.now().shares.is_empty());
    rig.service.until("its files go", |state| state.objects.is_empty());
    running.stop();
}

/// Regression (a deleted clip stayed public): a link that plays a file of its own ends with the
/// clip's copy, and before it. While the service cannot end the link the copy stays whole.
#[test]
fn net_a_deleted_copy_takes_the_link_with_a_file_of_its_own() {
    let rig = sharing();
    let video = rig.mp4(1, 2);
    let running = started(&rig);
    upload(&running);
    let _link = share(&running, &[SHARE, ORIGINAL], 1);
    let copy = Rig::copy(&video).expect("it is up");
    assert_ne!(held(&rig).1["objectId"], json!(copy.object));
    let objects = rig.service.now().objects.len();

    rig.service.set(|state| state.once.push(("DELETE", "/shares/", 503, Value::Null)));
    let why = running.done(running.invoke(DELETE_REMOTE, 1)).expect_err("the link still works");
    assert!(why.starts_with("The link still works"), "{why}");
    let state = rig.service.now();
    assert_eq!((state.shares.len(), state.objects.len()), (1, objects));
    drop(state);
    assert_eq!(Rig::copy(&video), Some(copy));

    assert!(running.done(running.invoke(DELETE_REMOTE, 1)).is_ok());
    assert!(rig.service.now().shares.is_empty());
    rig.service.until("the link's files go too", |state| state.objects.is_empty());
    assert!(Rig::copy(&video).is_none() && video.exists());
    running.stop();
}

/// Cancel while the bytes are on their way ends the calls and clears what the store had: for the
/// clip's own upload and for a file made for the link.
#[test]
fn net_a_link_cancelled_during_its_upload_holds_no_space() {
    for sounds in [1, 2] {
        let rig = sharing();
        let video = rig.mp4(1, sounds);
        let running = started(&rig);
        rig.service.set(|state| state.stalls_from = Some(1));
        running.picks(&[SHARE, ORIGINAL], 1);
        rig.service.until("the part is on its way", |state| state.stalled > 0);
        running.picks(&[HALT], 1);
        assert_eq!(running.told(), "No link was made.", "{sounds}");
        rig.service.until("the connections close", |state| state.open == 0);
        if sounds == 2 {
            rig.service.until("a made file is not resumed", |state| state.uploads.is_empty());
        }
        let state = rig.service.now();
        assert!(state.objects.is_empty() && state.shares.is_empty());
        drop(state);
        running.settle();
        assert!(Rig::copy(&video).is_none() && video.exists());
        // The end waits for the job that was stopped.
        running.stop();
        assert_no_file_left(&rig);
    }
}

/// The program ends while the service still owes the answer to an upload a link gave up.
#[test]
fn net_the_end_waits_for_no_answer_of_the_service() {
    let rig = sharing();
    let _video = rig.mp4(1, 2);
    let running = started(&rig);
    rig.service.set(|state| (state.stalls_from, state.holds) = (Some(1), Holds::GivenUp));
    running.picks(&[SHARE, ORIGINAL], 1);
    rig.service.until("the part is on its way", |state| state.stalled > 0);
    running.picks(&[HALT], 1);
    rig.service.until("the upload is given up", |state| state.held > 0);
    running.stop();
    rig.service.set(|state| state.holds = Holds::Nothing);
    assert_no_file_left(&rig);
}

/// The entry follows the plan while the program runs: a menu that opens has an old account read
/// again. Without the ability a link can still be ended; a service from before the links shows no
/// entry.
#[test]
fn net_the_entry_comes_and_goes_with_the_plan() {
    let rig = sharing();
    rig.service.set(|state| state.can_share = None);
    let _video = rig.mp4(1, 2);
    let running = started(&rig);
    assert_eq!(ids(&links(&running)), Vec::<&str>::new(), "an older service");
    let changes = |can_share| {
        rig.service.set(|state| state.can_share = Some(can_share));
        running.pass(60);
        let _asks = running.menu(1);
        running.until(|page| page.can_share == can_share);
    };
    changes(true);
    assert_eq!(ids(&links(&running)), [SHARE]);
    let _link = share(&running, &[SHARE, ORIGINAL], 1);
    changes(false);
    assert_eq!(ids(&links(&running)), [STOP]);
    changes(true);
    assert_eq!(ids(&links(&running)), [COPY, STOP], "the link was not lost");
    running.stop();
}

/// An edited clip is another video than its link plays: it is shared anew, and the old link ends.
#[test]
fn net_an_edited_clip_is_shared_anew() {
    let rig = sharing();
    let video = rig.mp4(1, 2);
    let running = started(&rig);
    let old = share(&running, &[SHARE, ORIGINAL], 1);
    bsp_media::test_support::write_nal_clip(&video, VideoCodec::Hevc);
    running.files_changed();
    assert_eq!(ids(&links(&running)), [SHARE, STOP]);
    let new = share(&running, &[SHARE, SMALL], 1);
    assert!(new != old && held(&rig).0 == new, "one link, the new one");
    rig.service.until("the old link's files go", |state| state.objects.len() == 3);
    running.stop();
}

/// A game changes nothing for links: a menu follows a changed plan, and a link is made and ended.
#[test]
fn net_in_a_game_links_work_as_ever() {
    let rig = sharing();
    let _video = rig.mp4(1, 2);
    let running = started(&rig);
    running.recorder_says(&in_game());
    for can_share in [false, true] {
        rig.service.set(|state| state.can_share = Some(can_share));
        running.pass(60);
        let _asks = running.menu(1);
        running.until(|page| page.can_share == can_share);
    }
    let _link = share(&running, &[SHARE, ORIGINAL], 1);
    stop_sharing(&running, 1);
    assert!(rig.service.now().shares.is_empty());
    running.stop();
}
