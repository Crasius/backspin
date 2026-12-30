//! The storage an add-on declares, on the real engine: what goes in is the contract's plain data,
//! what comes out is the state, the copy at the place and the word in the clip's sidecar.
//!
//! The engine runs on a clock the test steps (`bsp_storage::pacing`), with the test's own
//! folders, pipes and marker (`support`). The folder in the network is a temp folder, the store of
//! the signed addresses a listener on loopback, and the recorder a pipe the test serves. Nothing
//! here meets the user's recorder, library, keys or network.

#![expect(
    clippy::unwrap_used,
    clippy::unwrap_in_result,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod folder;
mod rules;
mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use backspin_contract::decode;
use backspin_contract::storage::{
    Age, AgeUnit, Check, Doing, Folder, Line, Published, Quality, Rules, Signed, Storage as Said,
    StorageOp, StorageState,
};
use bsp_cloud::wait::StopSignal;
use bsp_ipc::storage::message::Outcome;
use bsp_ipc::storage::message::action::{BRING_BACK, CHECK_COPY, DELETE_REMOTE, REMOVE_FROM_PC};
use bsp_ipc::{ExportFailure, VideoAsk};
use bsp_media::test_support::{write_clip, write_full_chroma_clip};
use bsp_model::clip::overlay::InputOverlay;
use bsp_model::clip::overlay::films::test_support::picture_named;
use bsp_model::clip::overlay::films::{Entry, FilmId};
use bsp_model::clip::{AudioTrackKind, Sidecar, VideoCodec};
use bsp_model::ids::ClipId;
use bsp_model::settings::{Limit, OverlaySettings, Picture, Settings};
use bsp_model::stats::RecorderState;
use bsp_model::time::TimeSpan;
use bsp_storage::storage::plays;
use bsp_store::library::ClipEntry;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::{AppPaths, settings_file};

use self::support::service::Cloud;
use self::support::{NoSigns, Rig, STRIP, Work, in_game, videos_in};

/// The whole way of a folder: it is tested by itself, a clip that is due waits for the game, and
/// what the add-on says next (a pause, another folder, no folder) holds at once.
#[test]
fn net_a_folder_gets_the_clips_that_are_due_once_no_game_runs() {
    let rig = Rig::new("network-share", Arc::new(NoSigns));
    let nas = rig.dir.join("nas");
    let place = |path: &Path| {
        let folder = Folder { path: path.display().to_string(), ..Folder::default() };
        let rules = Rules {
            after: Age { count: 1, unit: AgeUnit::Days },
            auto_clips: true,
            ..Rules::default()
        };
        Some(Said { rules, ..Said::new("NAS", folder) })
    };
    assert!(rig.ask(StorageOp::Check).is_err(), "no place yet");
    rig.storage().declare(place(&nas));
    rig.recorder.heard(&rig.clock);
    let passed = rig.until(|state| matches!(state.check, Check::Passed { .. }));
    assert!(matches!(passed.check, Check::Passed { can_delete: true, .. }) && passed.has_passed);

    rig.recorder.walk(&rig.clock, &in_game(), 120);
    assert_eq!(videos_in(&nas), Vec::<PathBuf>::new(), "nothing moves while a game runs");

    rig.ask(StorageOp::Pause(true)).unwrap();
    rig.until(|state| state.is_paused);
    rig.recorder.walk(&rig.clock, &RecorderState::WaitingForGame, 61);
    assert_eq!(videos_in(&nas), Vec::<PathBuf>::new(), "the user paused it");
    rig.ask(StorageOp::Pause(false)).unwrap();
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.doing == Doing::UpToDate && state.stored == Some(1));
    let there = videos_in(&nas);
    assert_eq!(fs::read(&there[0]).unwrap(), rig.bytes);
    let copy = rig.copy().expect("the sidecar says where the copy is");
    assert!(copy.stands_for_video, "it was proven by reading it back");
    assert_eq!((copy.addon.as_str(), copy.target.as_str()), ("share", "share"));
    assert!(rig.video.exists(), "the video stays here too");

    rig.storage().declare(place(&rig.dir.join("gone")));
    let failed = rig.until(|state| matches!(state.check, Check::Failed(_)));
    assert!(!failed.has_passed, "it is another place");
    assert_eq!(failed.doing, Doing::NotReady);
    rig.storage().declare(None);
    rig.until(|state| *state == StorageState::default());
}

/// Regression: the last word of an engine that ended came after the next one was asked for, and
/// nobody could tell which of the two it was from.
#[test]
fn a_word_of_the_storage_says_which_start_of_the_engine_it_is_from() {
    let rig = Rig::new("network-share", Arc::new(NoSigns));
    let folder = |name: &str| {
        let path = rig.dir.join(name).display().to_string();
        Some(Said::new("NAS", Folder { path, ..Folder::default() }))
    };
    let first = rig.storage().declare(folder("nas"));
    assert!(first.is_some());
    rig.until(|_| true);
    assert_eq!(rig.speaks.get(), first);
    assert_eq!(rig.storage().declare(folder("other")), first, "it goes on with another folder");

    assert_eq!(rig.storage().declare(None), None);
    let second = rig.storage().declare(folder("nas"));
    assert_ne!(second, first);
    rig.until(|state| *state == StorageState::default());
    assert_eq!(rig.speaks.get(), first, "its last word");
    rig.until(|_| true);
    assert_eq!(rig.speaks.get(), second);

    // A place beyond the user's line has gates of its own.
    let far = folder("nas").map(|own| Said { line: Some(Line::default()), ..own });
    let third = rig.storage().declare(far);
    assert!(third != second && third != first);
    while rig.speaks.get() != third {
        rig.until(|_| true);
    }
}

/// The add-on signs the addresses and never sees a byte: a clip the user sends goes to the store
/// at once, also in a game, and comes back from there. A service without room says so in the
/// add-on's words, and no address leaves the engine.
#[test]
fn net_a_clip_goes_to_the_address_the_add_on_signs_and_comes_back() {
    let service = Arc::new(Cloud::start());
    let rig = Rig::new("backspin-cloud", Arc::clone(&service) as _);
    let place = |account: &str| {
        let signed = Signed { account: account.to_owned() };
        Some(Said { line: Some(Line::default()), ..Said::new("Cloud", signed) })
    };
    rig.storage().declare(place("ada"));
    rig.recorder.heard(&rig.clock);
    rig.until(is_open);

    service.is_full(true);
    rig.ask(StorageOp::Send(vec![rig.clip()])).unwrap();
    let full = rig.until(|state| state.doing == Doing::Stopped);
    assert!(full.because.contains("Your plan is full"), "{}", full.because);

    service.is_full(false);
    rig.ask(StorageOp::TryAgain).unwrap();
    rig.ask(StorageOp::Send(vec![rig.clip()])).unwrap();
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.stored == Some(1) && state.going.is_empty());
    let copy = rig.copy().expect("the sidecar says where the copy is");
    assert_eq!((copy.addon.as_str(), copy.target.as_str()), ("backspin-cloud", "ada"));
    assert_eq!(service.held(copy.detail["object"].as_str().unwrap()), Some(rig.bytes.clone()));

    // A new PC has none of the clips: the user has them brought back, and they lie there.
    let clips = rig.video.parent().unwrap().parent().unwrap();
    fs::remove_dir_all(clips.join("Test Game")).unwrap();
    let added = rig.ask(StorageOp::BringBack).unwrap();
    assert_eq!(decode::<u32>(&added.0).unwrap(), 1);
    let video = clips.join("test").join("clip.mp4");
    assert!(video.with_extension("json").exists() && !video.exists(), "its video stays there");
    rig.app_does(BRING_BACK).unwrap();
    assert_eq!(fs::read(&video).unwrap(), rig.bytes);

    // Another account has nothing of it.
    rig.storage().declare(place("bob"));
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.stored == Some(0));
}

/// Regression: two PCs sent different clips of one name to the service at once. A library filled from there
/// took the sidecar of the first for the second one's, and when the user deleted that clip the other PC's video
/// went, which was its only one. What goes up names its video now, so each clip comes back with its own; what
/// an earlier build sent so is told of no clip, and its videos stay.
#[test]
fn net_a_clip_from_the_service_takes_its_own_video_along_and_no_other_ones() {
    let service = Arc::new(Cloud::start());
    let rig = Rig::new("backspin-cloud", Arc::clone(&service) as _);
    let signed = Signed { account: "ada".to_owned() };
    rig.storage().declare(Some(Said { line: Some(Line::default()), ..Said::new("Cloud", signed) }));
    rig.recorder.heard(&rig.clock);
    rig.until(is_open);
    let json = fs::read_to_string(rig.video.with_extension("json")).unwrap();
    let theirs = json.replace(&rig.clip().to_string(), "00000000000000000000000000000099");
    assert_ne!(json, theirs);
    let name = |extension: &str| format!("Test Game/clip.{extension}");
    // As two PCs with an earlier build do.
    service.lays(&name("mp4"), b"the first");
    service.lays(&name("mp4"), b"the second");
    service.lays(&name("json"), json.as_bytes());
    service.lays(&name("json"), theirs.as_bytes());
    let other = service.lays(&name("mp4"), b"another PC's");
    rig.ask(StorageOp::Send(vec![rig.clip()])).unwrap();
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.stored == Some(1) && state.going.is_empty());
    let own = rig.copy().unwrap().detail["object"].as_str().unwrap().to_owned();
    service.lays(&bsp_cloud::beside::label("Test Game/clip", &other, "json"), theirs.as_bytes());
    let mut labels = service.names();

    let clips = rig.video.parent().unwrap().parent().unwrap();
    fs::remove_dir_all(clips.join("Test Game")).unwrap();
    let added = rig.ask(StorageOp::BringBack).unwrap();
    assert_eq!(decode::<u32>(&added.0).unwrap(), 2);
    rig.app_does(DELETE_REMOTE).unwrap();
    labels.retain(|id, label| *id != own && !label.contains(&own));
    assert_eq!((service.names(), labels.len()), (labels, 6), "its video and its sidecar went");
}

/// The user signed out while the app asks whether the copy is there: that is no answer, so the copy
/// stays what it was and nothing is deleted or sent again for it.
#[test]
fn net_a_check_without_an_account_says_nothing_about_the_copy() {
    let service = Arc::new(Cloud::start());
    let rig = Rig::new("backspin-cloud", Arc::clone(&service) as _);
    let signed = Signed { account: "ada".to_owned() };
    rig.storage().declare(Some(Said { line: Some(Line::default()), ..Said::new("Cloud", signed) }));
    rig.recorder.heard(&rig.clock);
    rig.until(is_open);
    rig.ask(StorageOp::Send(vec![rig.clip()])).unwrap();
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.stored == Some(1) && state.going.is_empty());
    let copy = rig.copy();
    assert_eq!(rig.app_does(CHECK_COPY), Ok(Outcome::Nothing), "it is there");

    service.is_signed_out(true);
    assert!(rig.app_does(CHECK_COPY).is_err(), "nobody knows");
    assert_eq!(rig.copy(), copy);
    service.is_signed_out(false);
    assert_eq!(rig.app_does(CHECK_COPY), Ok(Outcome::Nothing));
}

/// A list that lacks a clip takes it from nobody by itself, not at a start and not when the missing
/// clips are brought: a clip that lies only there would leave the library with its copy. Once
/// somebody says that files are gone the copies are compared, also in a look for something else.
#[test]
fn net_copies_are_compared_with_the_list_only_when_some_may_be_gone() {
    let service = Arc::new(Cloud::start());
    let mut rig = Rig::new("backspin-cloud", Arc::clone(&service) as _);
    let place = || {
        let signed = Signed { account: "ada".to_owned() };
        Some(Said { line: Some(Line::default()), ..Said::new("Cloud", signed) })
    };
    rig.storage().declare(place());
    rig.recorder.heard(&rig.clock);
    rig.until(is_open);
    rig.ask(StorageOp::Send(vec![rig.clip()])).unwrap();
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.stored == Some(1) && state.going.is_empty());
    let copy = rig.copy().expect("the sidecar says where the copy is");
    service.loses(copy.detail["object"].as_str().unwrap());

    service.until_lists(1);
    let lists = service.lists();
    rig.restart();
    rig.storage().declare(place());
    rig.recorder.heard(&rig.clock);
    service.until_lists(lists + 1);
    rig.ask(StorageOp::BringBack).unwrap();
    assert_eq!(rig.copy().as_ref(), Some(&copy));

    service.holds_lists(true);
    let lists = service.lists();
    let (never, asks) = (Arc::default(), [StorageOp::BringBack, StorageOp::BringBack]);
    let [first, second] = asks.map(|op| {
        let answer = rig.asks(op, &never);
        service.until_lists(lists + 1);
        answer
    });
    let compared = rig.asks(StorageOp::Recheck, &never);
    // It answers in the order it is asked, so the others wait for the end of the first look now.
    rig.ask(StorageOp::Show).unwrap();
    service.holds_lists(false);
    for answer in [first, second, compared] {
        answer.recv().unwrap().unwrap();
    }
    assert_eq!((rig.copy(), service.lists()), (None, lists + 2), "one look did both");
}

/// Regression: a list of the service that was behind lacked a file it had, and the clip, which lay only
/// there, left the library. Such a clip goes when the service says of the file itself that it is gone.
#[test]
fn net_a_clip_that_is_only_there_goes_when_its_file_is_gone_and_not_by_a_list() {
    let (rig, service) = sharing(|video| {
        write_clip(video, &[AudioTrackKind::Game], None);
    });
    rig.ask(StorageOp::Send(vec![rig.clip()])).unwrap();
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.stored == Some(1) && state.going.is_empty());
    assert_eq!(rig.app_does(REMOVE_FROM_PC), Ok(Outcome::Changed));
    let copy = rig.copy().expect("the sidecar says where the copy is");
    let object = copy.detail["object"].as_str().unwrap();
    service.does_not_list(object);
    rig.ask(StorageOp::Recheck).unwrap();
    assert_eq!(rig.copy().as_ref(), Some(&copy));

    service.loses(object);
    rig.ask(StorageOp::Recheck).unwrap();
    assert_eq!(rig.copy(), None);
}

/// The place is open: a folder once its test passed, one that signs its addresses at once.
fn is_open(state: &StorageState) -> bool {
    state.doing != Doing::NotReady && !matches!(state.check, Check::Due | Check::Running)
}

/// A PC whose clip plays, made by `write`, with a place that signs addresses and is open.
fn sharing(write: impl FnOnce(&Path)) -> (Rig, Arc<Cloud>) {
    let service = Arc::new(Cloud::start());
    let rig = Rig::with("backspin-cloud", Arc::clone(&service) as _, |video| {
        write(video);
        fs::write(video.with_extension("jpg"), b"a picture").unwrap();
    });
    rig.storage().declare(Some(playing(&[])));
    rig.recorder.heard(&rig.clock);
    rig.until(is_open);
    (rig, service)
}

/// The place while links play these files.
fn playing(files: &[String]) -> Said {
    let signed = Signed { account: "ada".to_owned() };
    let line = Some(Line::default());
    Said { line, keeps: files.to_vec(), ..Said::new("Cloud", signed) }
}

fn publish(rig: &Rig, quality: Quality) -> Result<Published, String> {
    let made = rig.ask(StorageOp::Publish { clip: rig.clip(), quality });
    made.map(|made| decode(&made.0).unwrap()).map_err(|fault| fault.text)
}

/// A clip every browser plays is played as it lies there, with its picture and a strip of the
/// link's own. As long as the link names the clip's file it stays, also when the video comes back; then
/// what was made for the link goes, and nothing else.
#[test]
fn net_a_link_plays_the_clip_that_lies_there_and_holds_it() {
    let (rig, service) = sharing(|video| {
        write_clip(video, &[AudioTrackKind::Game], None);
    });
    let link = publish(&rig, Quality::Original).unwrap();
    let copy = rig.copy().expect("the clip went up");
    assert_eq!(copy.detail["object"].as_str(), Some(link.video.as_str()));
    assert_eq!((link.width, link.height, link.fps, link.is_encoded), (320, 180, 30.0, false));
    assert!(link.codecs.starts_with("av01."), "{}", link.codecs);
    let held = |object: &Option<String>| service.held(object.as_ref().unwrap()).unwrap();
    assert_eq!((held(&link.picture), held(&link.preview)), (b"a picture".to_vec(), STRIP.to_vec()));
    assert_eq!(link.previews, 20);
    assert!(rig.worker.jobs().is_empty(), "no file is made");

    rig.storage().declare(Some(playing(&link.files())));
    // The app asks on a way of its own. The answer to this question comes after the storage heard
    // which files are played.
    let found = rig.ask(StorageOp::ClipsOf(vec!["other".into(), link.video.clone()])).unwrap();
    let found: Vec<(String, backspin_contract::clip::ClipId)> = decode(&found.0).unwrap();
    assert_eq!(found, [(link.video.clone(), rig.clip())]);
    let files = service.files();
    fs::remove_file(&rig.video).unwrap();
    assert_eq!(rig.app_does(BRING_BACK), Ok(Outcome::ChangedInPart), "people still watch it");
    assert_eq!(service.files(), files);

    rig.storage().declare(Some(playing(&[])));
    service.until_files(files - 1);
    assert!(service.held(&link.video).is_some(), "the clip's own file is no link's");
    assert!(service.held(link.picture.as_ref().unwrap()).is_some(), "nor is its picture");
}

/// A browser plays the first sound track alone, so a clip with two gets a file of its own with the
/// same picture, and the clip itself stays off the place. A link that comes to nothing leaves
/// nothing there, whoever ends it.
#[test]
fn net_a_file_made_for_a_link_goes_when_there_is_no_link() {
    let (rig, service) = sharing(|video| {
        write_clip(video, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
    });
    let link = publish(&rig, Quality::Original).unwrap();
    let jobs = rig.worker.jobs();
    assert_eq!((jobs.len(), &jobs[0].video, &jobs[0].source), (1, &VideoAsk::Keep, &rig.video));
    assert_eq!((service.files(), rig.copy()), (3, None), "the file, the picture, the strip");
    // The service refused the link: the add-on gives its files up.
    rig.ask(StorageOp::Discard(link.files())).unwrap();
    service.until_files(0);

    rig.worker.does(Work::Fails(ExportFailure::NoEncoder));
    let why = publish(&rig, Quality::Small).unwrap_err();
    assert!(why.contains("graphics card") && why.contains("original quality"), "{why}");
    let stop = Arc::<StopSignal>::default();
    rig.worker.does(Work::Waits(Arc::clone(&stop)));
    let op = StorageOp::Publish { clip: rig.clip(), quality: Quality::Original };
    assert_eq!(rig.ask_until(op, &stop).unwrap_err().text, "No link was made.");
    assert_eq!(service.files(), 0);
}

/// Regression (a link that ended left its file until the next start): what the place could not delete
/// is tried again by itself a while later, and nothing is asked of it before.
#[test]
fn net_a_links_file_that_stayed_is_deleted_later() {
    let (rig, service) = sharing(|video| {
        write_clip(video, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
    });
    let link = publish(&rig, Quality::Original).unwrap();
    rig.clock.wait_rest(rig.recorder.reports());
    let own = rig.clock.own();
    service.is_busy(true);
    rig.ask(StorageOp::Discard(link.files())).unwrap();
    service.until_deletes(1);
    // The next try is planned from the moment the storage hears that this one is over: the second
    // mail to itself, after what was asked.
    rig.clock.wait_own(own + 2);
    service.is_busy(false);
    rig.recorder.walk(&rig.clock, &in_game(), 5);
    assert_eq!(service.files(), 3, "it is left alone for a while");
    rig.clock.advance(TimeSpan::from_secs(900));
    rig.ask(StorageOp::Show).unwrap();
    service.until_files(0);
}

/// Browsers play no 4:4:4 and know no add-ons: such a clip's picture is encoded again at its own
/// size, with what add-ons draw over it where the app shows it so.
#[test]
fn net_a_picture_no_browser_shows_is_encoded_again() {
    let encoded = |rig: &Rig| {
        let link = publish(rig, Quality::Original).unwrap();
        assert!(link.is_encoded && link.codecs.starts_with("avc1."), "{}", link.codecs);
        let job = rig.worker.jobs().pop().unwrap();
        let VideoAsk::Preset { codec, limit, picture, .. } = &job.video else { panic!("{job:?}") };
        assert_eq!((codec, picture), (&VideoCodec::H264, &Picture::Source));
        assert!(matches!(limit, Limit::Bitrate(_)));
        job.layers.is_some()
    };
    let (rig, _service) = sharing(|video| {
        write_full_chroma_clip(video);
    });
    assert!(!encoded(&rig), "the layers are off");

    let (rig, _service) = sharing(|video| {
        write_clip(video, &[AudioTrackKind::Game], None);
    });
    let defaults = InputOverlay { on: true, ..InputOverlay::default() };
    let overlay = OverlaySettings { defaults, ..OverlaySettings::default() };
    let folder = |name: &str| rig.dir.join(name);
    let paths = AppPaths::new(folder("config"), folder("local"), folder("clips"));
    settings_file::save(&paths, &Settings { overlay, ..Settings::default() }).unwrap();
    assert!(encoded(&rig));

    // A picture of the user's lies over it, whatever the add-ons draw, until its add-on is off.
    let (rig, _service) = sharing(|video| {
        write_clip(video, &[AudioTrackKind::Game], None);
    });
    let folder = |name: &str| rig.dir.join(name);
    let paths = AppPaths::new(folder("config"), folder("local"), folder("clips"));
    let library = Catalogue::of(&paths);
    let entry = library.find(ClipId::from_u128(rig.clip().0), &rig.video).unwrap().entry;
    let film = |x| {
        let mut films = picture_named(FilmId::from_u32(7), "Logo");
        for own in &mut films.all {
            let Entry::Film(film) = own else { continue };
            film.place.x = x;
        }
        let look = InputOverlay { films, ..InputOverlay::default() };
        let set = |sidecar: &mut Sidecar| sidecar.overlay = Some(look.clone());
        bsp_store::library::update_sidecar(&library, &entry, set).unwrap()
    };
    let draws = |entry: &ClipEntry| plays(&paths, entry, ("cloud", "ada")).layers;
    assert_eq!(draws(&entry), "");
    let (first, moved) = (draws(&film(8_600)), draws(&film(1_000)));
    assert!(first != moved && !first.is_empty() && !moved.contains("Logo"), "{first} {moved}");
    assert!(encoded(&rig));
    let off = r#"{"addons":{"beside":{"is_on":false}}}"#;
    fs::write(paths.addon_choices_file(), off).unwrap();
    assert_eq!(draws(&film(1_000)), "");
}
