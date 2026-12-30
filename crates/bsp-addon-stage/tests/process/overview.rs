//! What the page's Uploads card shows while the add-on runs (`bsp_addon_kit::uploads::overview`).

use bsp_cloud::gate::WaitReason;
use bsp_model::stats::RecorderState;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, update_sidecar};

use super::page::State;
use super::rig::{Ask, OWN, Rig, in_game};
use super::service::problem;
use super::uploads::ready;

const GB: u64 = 1_000_000_000;

/// The page that opens has its figures at once, in a game too, and nothing goes up by that. A pause
/// holds the clips and the files beside videos and goes on showing both. Once the gates open the
/// queue empties, and only then everything is up.
#[test]
fn net_the_page_counts_in_a_game_and_what_is_left_goes_after_it() {
    let rig = Rig::signed_in(GB);
    let first = rig.clip(1, 100_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    running.changed(1);
    let page = running.until(|page| page.overview.state == State::UpToDate).overview;
    assert_eq!((page.queued, page.stored, page.run), (Some(0), Some(1), None));
    running.stop();

    let entry = library::read_entry(&first).expect(OWN);
    update_sidecar(&Catalogue::of(&rig.paths), &entry, |sidecar| {
        sidecar.title = Some("Ace".to_owned());
    })
    .expect(OWN);
    let (_second, _third) = (rig.clip(2, 100_000), rig.clip(3, 100_000));
    let sent = rig.service.calls("/store/");
    let running = rig.run(Some(in_game()));
    running.recorder_says(&in_game());
    let page = running.page().overview;
    assert_eq!((page.queued, page.stored), (None, None), "nobody asked: not known is no zero");

    running.ask(&Ask::Opened);
    running.pass(1);
    let game = State::Held(WaitReason::Game.text().to_owned());
    let page = running.until(|page| page.overview.stored == Some(1)).overview;
    assert_eq!((&page.state, page.queued), (&game, Some(2)));
    let details = |page: &super::page::Model| {
        page.overview.details.as_ref().map(|details| (details.done, details.total))
    };
    assert_eq!(details(&running.page()), Some((0, 1)));
    running.ask(&Ask::Pause(true));
    running.recorder_says(&RecorderState::WaitingForGame);
    running.pass(130);
    let page = running.page();
    assert_eq!((&page.overview.state, page.overview.queued), (&State::Paused, Some(2)));
    assert_eq!((details(&page), rig.service.calls("/store/")), (Some((0, 1)), sent));

    running.ask(&Ask::Pause(false));
    running.pass(35);
    running.all_changed([2, 3]);
    let page = running.until(|page| page.overview.state == State::UpToDate).overview;
    assert_eq!((page.queued, page.stored, page.details), (Some(0), Some(3), None));
    running.stop();
}

/// A clip that failed rests, so not everything is up; "Try again" sends it at once, in a game too.
#[test]
fn net_what_failed_goes_again_at_once_when_the_user_asks() {
    let rig = Rig::signed_in(GB);
    let _video = rig.clip(1, 100_000);
    rig.service.set(|state| state.once.push(("PUT", "/store/part/", 422, problem("no"))));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    let page = running.until(|page| page.overview.failed.is_some()).overview;
    let failed = page.failed.expect("looked for");
    assert_eq!((failed.clips, failed.details), (1, 0));
    assert!(failed.because.contains("422"), "{}", failed.because);
    assert_eq!((page.state, page.queued, page.tries), (State::Partly, Some(0), 0));

    running.recorder_says(&in_game());
    running.ask(&Ask::TryAgain);
    running.changed(1);
    let page = running.until(|page| page.overview.stored == Some(1)).overview;
    assert_eq!((page.state, page.failed, page.tries), (State::UpToDate, None, 1));
    running.stop();
}
