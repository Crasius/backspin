//! The rules that keep the user's game, clips and secrets safe, on the real engine: a game ends
//! only what goes up by itself, a copy that fails or is damaged costs no clip, an upload goes on
//! where it was, and no address of a clip goes where it does not belong.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use backspin_contract::storage::{
    Age, AgeUnit, Check, Doing, Folder, Rules, Signed, Storage as Said, StorageOp,
};
use bsp_ipc::storage::message::Outcome;
use bsp_ipc::storage::message::action::{
    BRING_BACK, CHECK_COPY, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_NOW,
};
use bsp_model::stats::RecorderState;
use bsp_model::time::TimeSpan;
use tracing::level_filters::LevelFilter;

use crate::is_open;
use crate::support::service::Cloud;
use crate::support::{NoSigns, OWN, Rig, in_game, lock, videos_in};

/// The parts the transfers cut (`bsp_cloud::transfer`).
const PART: usize = 16 << 20;

/// A place that signs its addresses, with these rules.
fn signed(rules: Rules) -> Said {
    Said { rules, ..Said::new("Cloud", Signed { account: "ada".to_owned() }) }
}

/// A game that starts hangs up on the clip that went by itself, and none goes while it runs. The
/// clip the user sends goes in the game, and stays stopped once the user stops it.
#[test]
fn net_a_game_ends_what_goes_by_itself_and_nothing_the_user_asked_for() {
    let service = Arc::new(Cloud::start());
    let rig = Rig::new("backspin-cloud", Arc::clone(&service) as _);
    service.stalls_after(0);
    rig.storage().declare(Some(signed(Rules {
        after: Age { count: 1, unit: AgeUnit::Days },
        auto_clips: true,
        ..Rules::default()
    })));
    rig.recorder.heard(&rig.clock);
    rig.until(is_open);
    rig.recorder.walk(&rig.clock, &RecorderState::WaitingForGame, 61);
    service.until_stalled(1);

    // The store says nothing and no call has a bound: only hanging up ends it.
    rig.recorder.walk(&rig.clock, &in_game(), 1);
    service.until_stalled(0);
    let sent = service.puts();
    rig.recorder.walk(&rig.clock, &in_game(), 300);
    assert_eq!(service.puts(), sent, "nothing goes by itself while the game runs");

    rig.app_does(UPLOAD_NOW).unwrap();
    service.until_stalled(1);
    rig.recorder.walk(&rig.clock, &in_game(), 5);
    service.until_stalled(1);
    rig.app_does(STOP_UPLOAD).unwrap();
    service.until_stalled(0);
    let sent = service.puts();
    rig.recorder.walk(&rig.clock, &in_game(), 5);
    assert_eq!((service.puts(), rig.copy()), (sent, None), "it stays stopped");

    service.answers_again();
    rig.app_does(UPLOAD_NOW).unwrap();
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.stored == Some(1));
    assert!(rig.copy().is_some_and(|copy| copy.stands_for_video));
}

/// Everything the user can do with a copy, while a game runs. A copy that is damaged brings
/// nothing back and nothing goes because of it; one that is gone is told, not guessed.
#[test]
fn net_no_action_on_a_copy_waits_for_a_game_or_costs_the_clip() {
    let rig = Rig::new("network-share", Arc::new(NoSigns));
    let nas = rig.dir.join("nas");
    let folder = Folder { path: nas.display().to_string(), ..Folder::default() };
    rig.storage().declare(Some(Said::new("NAS", folder)));
    rig.recorder.heard(&rig.clock);
    rig.until(is_open);
    rig.app_does(UPLOAD_NOW).unwrap();
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.stored == Some(1));
    let there = videos_in(&nas).remove(0);

    rig.app_does(REMOVE_FROM_PC).unwrap();
    assert!(!rig.video.exists() && rig.copy().is_some());
    let mut damaged = rig.bytes.clone();
    damaged[1000] ^= 1;
    fs::write(&there, damaged).expect(OWN);
    rig.app_does(BRING_BACK).unwrap_err();
    assert!(!rig.video.exists(), "a damaged video is none");
    assert!(there.exists() && rig.copy().is_some(), "and nothing went at the place");

    fs::write(&there, &rig.bytes).expect(OWN);
    rig.app_does(FETCH_VIDEO).unwrap();
    assert_eq!(fs::read(&rig.video).expect(OWN), rig.bytes);
    assert!(there.exists() && rig.copy().is_some(), "a fetch leaves the copy");
    assert_eq!(rig.app_does(CHECK_COPY), Ok(Outcome::Nothing));
    let aside = nas.join("aside");
    fs::rename(&there, &aside).expect(OWN);
    assert_eq!(rig.app_does(CHECK_COPY), Ok(Outcome::NotThere));
    fs::rename(&aside, &there).expect(OWN);

    rig.app_does(DELETE_REMOTE).unwrap();
    assert_eq!((videos_in(&nas).len(), rig.copy()), (0, None));
    assert_eq!(fs::read(&rig.video).expect(OWN), rig.bytes);
}

/// Regression (a deleted clip stayed public): the clip's links end before anything of its copy goes.
/// While one may still work the copy stays whole, for nobody could stop the link afterwards.
#[test]
fn net_a_copy_is_deleted_only_after_the_links_of_its_clip_ended() {
    let service = Arc::new(Cloud::start());
    let rig = Rig::new("backspin-cloud", Arc::clone(&service) as _);
    rig.storage().declare(Some(signed(Rules::default())));
    rig.recorder.heard(&rig.clock);
    rig.until(is_open);
    rig.app_does(UPLOAD_NOW).unwrap();
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.stored == Some(1) && state.going.is_empty());
    let (files, copy) = (service.files(), rig.copy().expect("the clip went up"));

    service.is_busy(true);
    assert_eq!(rig.app_does(DELETE_REMOTE), Err("The service is busy".to_owned()));
    assert_eq!((service.files(), rig.copy()), (files, Some(copy.clone())), "nothing went");
    assert_eq!(service.unshared(), []);

    service.is_busy(false);
    rig.app_does(DELETE_REMOTE).unwrap();
    assert_eq!((service.files(), rig.copy()), (0, None));
    let object = copy.detail["object"].as_str().expect(OWN).to_owned();
    assert_eq!(service.unshared(), [(rig.clip(), object)]);
}

/// Regression (clips went with Windows' own sign-in): the user signs in to the share with a name and
/// a password, and the login is not on this PC. Nothing reaches the share, although Windows could,
/// and the user reads what is missing.
#[test]
fn net_a_share_whose_login_is_missing_is_not_reached_without_it() {
    for user in ["", r"NAS\ada"] {
        let rig = Rig::new("network-share", Arc::new(NoSigns));
        let nas = rig.dir.join("nas");
        let (path, user) = (nas.display().to_string(), user.to_owned());
        let folder = Folder { path, user, password: "password".to_owned() };
        rig.storage().declare(Some(Said::new("NAS", folder)));
        rig.recorder.heard(&rig.clock);
        let state = rig.until(|state| state.doing == Doing::NotReady);
        assert_eq!(state.because, "The share's password is missing.");
        assert_eq!(state.check, Check::None, "it is not even tested");
        rig.ask(StorageOp::Check).unwrap_err();
        rig.ask(StorageOp::Send(vec![rig.clip()])).unwrap_err();
        assert_eq!(fs::read_dir(&nas).expect(OWN).count(), 0);
    }
}

/// Backspin ends with the first part of a clip up. The next start goes on with that upload, and
/// begins a new one when its time ran out meanwhile.
#[test]
fn net_an_upload_goes_on_after_a_restart_and_one_that_ran_out_starts_over() {
    for ran_out in [false, true] {
        let service = Arc::new(Cloud::start());
        let bytes: Vec<u8> = (0..=250_u8).cycle().take(2 * PART + 1000).collect();
        let write = |video: &Path| fs::write(video, &bytes).expect(OWN);
        let mut rig = Rig::with("backspin-cloud", Arc::clone(&service) as _, write);
        rig.storage().declare(Some(signed(Rules::default())));
        rig.recorder.heard(&rig.clock);
        rig.until(is_open);
        service.stalls_after(1);
        service.holds_parts(true);
        rig.app_does(UPLOAD_NOW).unwrap();
        service.until_stalled(2);
        // The journal is written by the second.
        rig.clock.advance(TimeSpan::from_secs(1));
        service.holds_parts(false);
        rig.until_journaled();
        let first = service.videos();
        assert_eq!((first.len(), service.puts()), (1, 3));

        rig.restart();
        service.until_stalled(0);
        service.answers_again();
        if ran_out {
            service.forgets(&first[0]);
        }
        rig.storage().declare(Some(signed(Rules::default())));
        rig.recorder.heard(&rig.clock);
        rig.until(is_open);
        rig.app_does(UPLOAD_NOW).unwrap();
        rig.recorder.walk(&rig.clock, &in_game(), 60);
        rig.ask(StorageOp::Show).unwrap();
        rig.until(|state| state.stored == Some(1));
        let object = rig.copy().expect("the clip went up").detail["object"].clone();
        assert_eq!(service.held(object.as_str().expect(OWN)), Some(bytes));
        assert_eq!(object == first[0].as_str(), !ran_out, "{object} after {first:?}");
    }
}

/// An address on a host the add-on may not reach gets no byte, and the user reads why.
#[test]
fn net_an_address_on_a_foreign_host_is_not_dialled() {
    let service = Arc::new(Cloud::start());
    let rig = Rig::new("backspin-cloud", Arc::clone(&service) as _);
    service.is_foreign();
    rig.storage().declare(Some(signed(Rules::default())));
    rig.recorder.heard(&rig.clock);
    rig.until(is_open);
    rig.app_does(UPLOAD_NOW).unwrap();
    let state = rig.until(|state| state.doing == Doing::Stopped);
    assert_ne!(state.because, "");
    assert_eq!((service.puts(), service.files(), rig.copy()), (0, 0, None));
}

/// Everything the test's log held, whatever the level.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        lock(&self.0).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Whether a file under `folder` holds `text`.
fn is_written(folder: &Path, text: &[u8]) -> bool {
    fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return is_written(&path, text);
        }
        fs::read(&path).unwrap_or_default().windows(text.len()).any(|window| window == text)
    })
}

/// A signed address opens the clip to whoever reads it: no log line and no file holds one.
#[test]
fn net_no_address_is_logged_or_written_down() {
    let lines = Lines::default();
    let writer = lines.clone();
    let log = tracing_subscriber::fmt()
        .with_max_level(LevelFilter::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // One test runs in this process under nextest; beside others it hears their storages too.
    let _heard = tracing::subscriber::set_global_default(log);
    let service = Arc::new(Cloud::start());
    let bytes = vec![7; 300_000];
    let write = |video: &Path| fs::write(video, &bytes).expect(OWN);
    let mut rig = Rig::with("backspin-cloud", Arc::clone(&service) as _, write);
    rig.storage().declare(Some(signed(Rules::default())));
    rig.recorder.heard(&rig.clock);
    rig.until(is_open);
    rig.ask(StorageOp::Send(vec![rig.clip()])).unwrap();
    rig.ask(StorageOp::Show).unwrap();
    rig.until(|state| state.stored == Some(1) && state.going.is_empty());
    rig.app_does(BRING_BACK).unwrap();
    rig.restart();
    let log = lock(&lines.0).clone();
    assert!(!log.is_empty(), "the log was read");
    let told = String::from_utf8_lossy(&log);
    let told = told.lines().find(|line| line.contains("signature="));
    assert_eq!(told, None, "the log holds an address");
    assert!(!is_written(&rig.dir, b"signature="));
}
