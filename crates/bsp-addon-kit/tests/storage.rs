//! The storage an add-on declares, on the real engine: what goes in is the contract's plain data,
//! what comes out is the state, the copy at the place and the word in the clip's sidecar.
//!
//! The engine runs on a clock the test steps (`bsp_addon_kit::pacing`), with the test's own
//! folders, pipes and marker (`support`). The folder in the network is a temp folder, the store of
//! the signed addresses a listener on loopback, and the recorder a pipe the test serves. Nothing
//! here meets the user's recorder, library, keys or network.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use backspin_contract::storage::{
    Check, Doing, Folder, Rules, Signed, Storage as Said, StorageOp, StorageState,
};
use bsp_addon::message::action::BRING_BACK;
use bsp_model::stats::RecorderState;

use self::support::service::Service;
use self::support::{NoSigns, Rig, in_game, videos_in};

/// The whole way of a folder: it is tested by itself, a clip that is due waits for the game, and
/// what the add-on says next (a pause, another folder, no folder) holds at once.
#[test]
fn net_a_folder_gets_the_clips_that_are_due_once_no_game_runs() {
    let rig = Rig::new("network-share", Arc::new(NoSigns));
    let nas = rig.dir.join("nas");
    let place = |path: &Path| {
        let folder = Folder { path: path.display().to_string(), ..Folder::default() };
        let rules = Rules { after_days: 1, auto_clips: true, ..Rules::default() };
        Some(Said { rules, ..Said::new("NAS", folder) })
    };
    assert!(rig.ask(StorageOp::Check).is_err(), "no place yet");
    rig.storage().declare(place(&nas));
    rig.recorder.heard(&rig.clock);
    let passed = rig.until(|state| matches!(state.check, Check::Passed { .. }));
    assert!(matches!(passed.check, Check::Passed { can_delete: true, .. }));

    rig.recorder.walk(&rig.clock, &in_game(), 120);
    assert_eq!(videos_in(&nas), Vec::<PathBuf>::new(), "nothing moves while a game runs");

    rig.ask(StorageOp::Pause(true)).unwrap();
    rig.until(|state| state.is_paused);
    rig.recorder.walk(&rig.clock, &RecorderState::WaitingForGame, 61);
    assert_eq!(videos_in(&nas), Vec::<PathBuf>::new(), "the user paused it");
    rig.ask(StorageOp::Pause(false)).unwrap();
    rig.until(|state| state.doing == Doing::UpToDate && state.stored == Some(1));
    let there = videos_in(&nas);
    assert_eq!(fs::read(&there[0]).unwrap(), rig.bytes);
    let copy = rig.copy().expect("the sidecar says where the copy is");
    assert!(copy.stands_for_video, "it was proven by reading it back");
    assert_eq!((copy.addon.as_str(), copy.target.as_str()), ("share", "share"));
    assert!(rig.video.exists(), "the video stays here too");

    rig.storage().declare(place(&rig.dir.join("gone")));
    let failed = rig.until(|state| matches!(state.check, Check::Failed(_)));
    assert_eq!(failed.doing, Doing::NotReady);
    rig.storage().declare(None);
    rig.until(|state| *state == StorageState::default());
}

/// The add-on signs the addresses and never sees a byte: a clip the user sends goes to the store
/// at once, also in a game, and comes back from there. A service without room says so in the
/// add-on's words, and no address leaves the engine.
#[test]
fn net_a_clip_goes_to_the_address_the_add_on_signs_and_comes_back() {
    let service = Arc::new(Service::start());
    let rig = Rig::new("backspin-cloud", Arc::clone(&service) as _);
    let place = |account: &str| {
        let signed = Signed { account: account.to_owned() };
        Some(Said { line: Some(Default::default()), ..Said::new("Cloud", signed) })
    };
    rig.storage().declare(place("ada"));
    rig.recorder.heard(&rig.clock);
    rig.until(|state| matches!(state.check, Check::Passed { .. }));

    service.is_full(true);
    rig.ask(StorageOp::Send(vec![rig.clip()])).unwrap();
    let full = rig.until(|state| state.doing == Doing::Stopped);
    assert!(full.because.contains("Your plan is full"), "{}", full.because);

    service.is_full(false);
    rig.ask(StorageOp::TryAgain).unwrap();
    rig.ask(StorageOp::Send(vec![rig.clip()])).unwrap();
    rig.until(|state| state.stored == Some(1) && state.going.is_empty());
    let copy = rig.copy().expect("the sidecar says where the copy is");
    assert_eq!((copy.addon.as_str(), copy.target.as_str()), ("backspin-cloud", "ada"));
    assert_eq!(service.held(copy.detail["object"].as_str().unwrap()), Some(rig.bytes.clone()));

    fs::remove_file(&rig.video).unwrap();
    rig.app_does(BRING_BACK).unwrap();
    assert_eq!(fs::read(&rig.video).unwrap(), rig.bytes);

    // Another account has nothing of it.
    rig.storage().declare(place("bob"));
    rig.until(|state| state.stored == Some(0));
}
