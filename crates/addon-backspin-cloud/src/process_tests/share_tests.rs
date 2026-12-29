//! Links to clips: what the menu offers, the file each quality plays, what goes when a link ends or
//! is not made, and that a game changes nothing for them.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::Path;

use bsp_addon::message::action::{
    Action, COPY_LINK, Does, REMOVE_FROM_PC, SHARE_LINK, STOP_SHARING,
};
use bsp_addon::message::{Doing, FromAddon, Links, ToAddon};
use bsp_ipc::{ExportFailure, VideoAsk};
use bsp_model::clip::{InputOverlay, VideoCodec};
use bsp_model::settings::{LayerSettings, Limit, OverlaySettings, Picture, RateCap};
use bsp_model::stats::RecorderState;
use bsp_model::units::Bitrate;
use bsp_store::library::input::input_path;
use bsp_store::{library, settings_file};
use serde_json::{Value, json};

use super::move_tests::upload;
use super::rig::{OWN, Rig, Running, STRIP, Work, in_game};
use super::upload_tests::ready;
use crate::addon::addon_id;

const GB: u64 = 1_000_000_000;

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
fn links(running: &Running<'_>) -> Vec<Action> {
    let mut menu = running.menu(1, true);
    menu.retain(|entry| [SHARE_LINK, COPY_LINK, STOP_SHARING].contains(&entry.id.as_str()));
    menu
}

fn ids(menu: &[Action]) -> Vec<&str> {
    menu.iter().map(|entry| entry.id.as_str()).collect()
}

/// Shares clip 1 in `quality`; the address on the clipboard.
fn share(running: &Running<'_>, quality: &str) -> String {
    let job = running.pick((SHARE_LINK, Some(quality)), 1);
    let (sentence, link) = running.copied(job).expect("the link is made");
    assert_eq!(sentence.as_deref(), Some("Link copied. Anyone with it can watch the clip."));
    link.expect("the link is copied")
}

/// The one link the service holds: its address and what the app said of it.
fn held(rig: &Rig) -> (String, Value) {
    let state = rig.service.now();
    assert_eq!(state.shares.len(), 1, "{:?}", state.shares);
    let (id, share) = state.shares.first_key_value().expect("counted");
    (state.link(id), share.clone())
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

fn rename(video: &Path, title: &str) {
    let mut sidecar = library::read_entry(video).expect(OWN).sidecar;
    sidecar.title = Some(title.to_owned());
    let json = serde_json::to_vec(&sidecar).expect(OWN);
    fs::write(video.with_extension("json"), json).expect(OWN);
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
    assert_eq!(ids(&menu), [SHARE_LINK]);
    let Does::Picks { choices, .. } = &menu[0].does else { panic!("{menu:?}") };
    let answers: Vec<_> = choices.iter().map(|c| (c.id.as_str(), c.suggested)).collect();
    let wanted = [("original", true), ("high", false), ("balanced", false), ("small", false)];
    assert_eq!(answers, wanted, "the default is the original");

    let link = share(&running, "original");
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
    assert!(rig.worker.jobs.lock().expect(OWN).is_empty(), "no file is made");
    assert_eq!(rig.service.now().objects.len(), 4, "the clip's three and the strip");

    let menu = links(&running);
    assert_eq!(ids(&menu), [COPY_LINK, STOP_SHARING]);
    assert!(matches!(&menu[0].does, Does::CopiesText { text, .. } if *text == link), "{menu:?}");
    rename(&video, "An ace");
    assert_eq!(links(&running)[0].does, Does::Runs, "the page has the old name");
    let (_, again) = running.copied(running.invoke(COPY_LINK, 1)).expect("it is told");
    let (address, told) = held(&rig);
    assert_eq!((again.as_deref(), &told["title"]), (Some(link.as_str()), &json!("An ace")));
    assert_eq!(address, link);
    assert!(matches!(links(&running)[0].does, Does::CopiesText { .. }), "told once");

    assert!(running.done(running.invoke(STOP_SHARING, 1)).is_ok());
    {
        let state = rig.service.now();
        assert!(state.shares.is_empty());
        assert_eq!(state.objects.len(), 3, "the strip went, the clip stays");
        assert!(state.objects.contains_key(&copy.object) && video.exists());
    }
    assert_eq!(ids(&links(&running)), [SHARE_LINK]);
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
    share(&running, "original");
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
    running.done(running.invoke(STOP_SHARING, 1)).expect("the link ends");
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
    let _link = share(&running, "original");
    let jobs = rig.worker.jobs.lock().expect(OWN).clone();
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
    assert_eq!(ids(&links(&running)), [COPY_LINK, STOP_SHARING]);
    assert!(running.done(running.invoke(STOP_SHARING, 1)).is_ok());
    let state = rig.service.now();
    assert!(state.shares.is_empty() && state.objects.is_empty() && video.exists());
    drop(state);
    running.stop();
}

/// Blocks until `job` is done and the app heard of links that `are` so, in either order; the job's
/// sentence.
fn ends_with_links(running: &Running<'_>, job: u64, are: impl Fn(&Links) -> bool) -> String {
    let (said, heard) = (RefCell::new(None), Cell::new(false));
    running.message("the job's end and its links", |message| {
        match message {
            FromAddon::Done { job: done, sentence, .. } if *done == job => {
                said.replace(sentence.clone());
            }
            FromAddon::Links(links) => heard.set(are(links)),
            _ => {}
        }
        said.borrow().clone().filter(|_| heard.get())
    })
}

/// Browsers do not play 4:4:4: Original of such a clip is encoded again at its own bitrate, the page
/// is told that it plays everywhere, and the app hears each step and then of the link.
#[test]
fn net_a_clip_in_full_chroma_is_encoded_again_for_its_link() {
    let rig = sharing();
    let video = rig.full_chroma(1);
    let running = started(&rig);
    running.send(&ToAddon::Watch { on: true });
    let job = running.pick((SHARE_LINK, Some("original")), 1);
    let steps: Vec<_> = [Doing::Encoding, Doing::Uploading, Doing::Linking]
        .into_iter()
        .map(|wanted| {
            running.message("a step", |message| match message {
                FromAddon::Progress { step: Some(step), .. } if step.does == wanted => {
                    Some((step.at, step.of))
                }
                _ => None,
            })
        })
        .collect();
    assert_eq!(steps, [(1, 3), (2, 3), (3, 3)]);
    let clip = super::rig::clip_id(1).to_string();
    let sentence = ends_with_links(&running, job, |links| {
        links.can_share && links.clips.iter().any(|link| link.clip == clip && !link.blocked)
    });
    assert_eq!(sentence, "Link copied. Anyone with it can watch the clip.");
    let jobs = rig.worker.jobs.lock().expect(OWN).clone();
    let bitrate = library::read_entry(&video).expect(OWN).sidecar.video.bitrate;
    let wanted = VideoAsk::Preset {
        codec: VideoCodec::H264,
        limit: Limit::Bitrate(bitrate),
        picture: Picture::Source,
        frame_rate: RateCap::Source,
    };
    assert_eq!((jobs.len(), &jobs[0].video), (1, &wanted));
    assert_eq!(held(&rig).1["quality"], json!("everywhere"));
    ends_with_links(&running, running.invoke(STOP_SHARING, 1), |links| links.clips.is_empty());
    running.stop();
}

/// The app shows every clip with `overlay` that has none of its own.
fn show(rig: &Rig, overlay: &InputOverlay) {
    let mut base = settings_file::load(&rig.paths).settings;
    base.overlay = OverlaySettings { defaults: overlay.clone(), ..OverlaySettings::default() };
    base.layers = LayerSettings::from(&base.overlay);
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
    let made = || std::mem::take(&mut *rig.worker.jobs.lock().expect(OWN));
    show(&rig, &on);
    let running = started(&rig);
    let first = share(&running, "original");
    assert!(made().is_empty(), "no input was recorded: the clip goes up as it is");
    assert_eq!(ids(&links(&running)), [COPY_LINK, STOP_SHARING]);

    fs::write(input_path(&video), b"input").expect(OWN);
    let menu = links(&running);
    assert_eq!(ids(&menu), [COPY_LINK, STOP_SHARING, SHARE_LINK]);
    assert!(matches!(&menu[0].does, Does::CopiesText { text, .. } if *text == first), "{menu:?}");
    let second = share(&running, "original");
    let jobs = made();
    assert_eq!((jobs.len(), &jobs[0].overlay, &jobs[0].source), (1, &Some(on.clone()), &video));
    assert!(matches!(&jobs[0].video, VideoAsk::Preset { picture: Picture::Source, .. }));
    let (address, told) = held(&rig);
    assert_eq!((&address, &told["quality"]), (&second, &json!("everywhere")));
    assert_eq!(ids(&links(&running)), [COPY_LINK, STOP_SHARING], "it has the overlay now");

    // The clip's own overlay goes before the settings'.
    let mut sidecar = library::read_entry(&video).expect(OWN).sidecar;
    sidecar.overlay = Some(InputOverlay::default());
    let json = serde_json::to_vec(&sidecar).expect(OWN);
    fs::write(video.with_extension("json"), json).expect(OWN);
    assert_eq!(ids(&links(&running)), [COPY_LINK, STOP_SHARING, SHARE_LINK]);
    let _plain = share(&running, "original");
    assert!(made().is_empty(), "switched off for this clip");

    assert!(running.done(running.invoke(STOP_SHARING, 1)).is_ok());
    sidecar = library::read_entry(&video).expect(OWN).sidecar;
    sidecar.overlay = Some(on.clone());
    let json = serde_json::to_vec(&sidecar).expect(OWN);
    fs::write(video.with_extension("json"), json).expect(OWN);
    show(&rig, &InputOverlay::default());
    assert!(running.done(running.invoke(REMOVE_FROM_PC, 1)).is_ok());
    assert!(!video.exists());
    let _link = share(&running, "small");
    let jobs = made();
    assert_eq!((jobs.len(), &jobs[0].overlay), (1, &Some(on)));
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
    let _link = share(&running, "small");
    let jobs = rig.worker.jobs.lock().expect(OWN).clone();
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
    *rig.worker.work.lock().expect(OWN) = Work::Fails(ExportFailure::NoEncoder);
    let why = running.done(running.pick((SHARE_LINK, Some("small")), 1)).expect_err("refused");
    assert!(why.contains("graphics card") && why.contains("original quality"), "{why}");

    *rig.worker.work.lock().expect(OWN) = Work::Waits;
    let job = running.pick((SHARE_LINK, Some("original")), 1);
    running.send(&ToAddon::Cancel { job });
    assert_eq!(running.done(job), Err("No link was made.".to_owned()));

    *rig.worker.work.lock().expect(OWN) = Work::Makes;
    rig.service.set(|state| {
        state.once.push(("POST", "/shares", 403, super::service::problem("sharing-not-allowed")));
    });
    let why = running.done(running.pick((SHARE_LINK, Some("original")), 1)).expect_err("refused");
    assert!(why.contains("Your plan"), "{why}");
    let state = rig.service.now();
    assert!(state.objects.is_empty() && state.uploads.is_empty() && state.shares.is_empty());
    drop(state);
    assert_no_file_left(&rig);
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
        let job = running.pick((SHARE_LINK, Some("original")), 1);
        rig.service.until("the part is on its way", |state| state.stalled > 0);
        running.send(&ToAddon::Cancel { job });
        assert_eq!(running.done(job), Err("No link was made.".to_owned()), "{sounds}");
        rig.service.until("the connections close", |state| state.open == 0);
        let state = rig.service.now();
        assert!(state.objects.is_empty() && state.shares.is_empty());
        assert!(sounds == 1 || state.uploads.is_empty(), "a made file is not resumed");
        drop(state);
        assert!(Rig::copy(&video).is_none() && video.exists());
        assert_no_file_left(&rig);
        running.stop();
    }
}

/// The entry follows the plan while the program runs: a menu that opens has an old account read
/// again. Without the ability a link can still be ended; a service from before the links, or an
/// app that copies no text of a job, shows no entry.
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
        let _asks = running.menu(1, true);
        running.until(|page| page.can_share == can_share);
    };
    changes(true);
    assert_eq!(ids(&links(&running)), [SHARE_LINK]);
    assert!(running.menu(1, false).iter().all(|entry| entry.id != SHARE_LINK), "an older app");
    let _link = share(&running, "original");
    changes(false);
    assert_eq!(ids(&links(&running)), [STOP_SHARING]);
    changes(true);
    assert_eq!(ids(&links(&running)), [COPY_LINK, STOP_SHARING], "the link was not lost");
    running.stop();
}

/// An edited clip is another video than its link plays: it is shared anew, and the old link ends.
#[test]
fn net_an_edited_clip_is_shared_anew() {
    let rig = sharing();
    let video = rig.mp4(1, 2);
    let running = started(&rig);
    let old = share(&running, "original");
    bsp_media::test_support::write_nal_clip(&video, VideoCodec::Hevc);
    assert_eq!(ids(&links(&running)), [SHARE_LINK, STOP_SHARING]);
    let new = share(&running, "small");
    assert!(new != old && held(&rig).0 == new, "one link, the new one");
    assert_eq!(rig.service.now().objects.len(), 3, "the old link's files went");
    running.stop();
}

/// A game changes nothing for links: a menu follows a changed plan, and a link is made and ended.
#[test]
fn net_in_a_game_links_work_as_ever() {
    let rig = sharing();
    let _video = rig.mp4(1, 2);
    let running = started(&rig);
    running.recorder_says(in_game());
    for can_share in [false, true] {
        rig.service.set(|state| state.can_share = Some(can_share));
        running.pass(60);
        let _asks = running.menu(1, true);
        running.until(|page| page.can_share == can_share);
    }
    let _link = share(&running, "original");
    assert!(running.done(running.invoke(STOP_SHARING, 1)).is_ok());
    assert!(rig.service.now().shares.is_empty());
    running.stop();
}
