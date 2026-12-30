//! What the user read in a menu or on a button is what a click on it does, or nothing is done and
//! they hear so: whatever came, went or changed meanwhile.

use backspin_contract::op::Track;
use backspin_contract::place::{Contribution, Place, SelectionButton};
use bsp_model::clip::{AudioTrackInfo, AudioTrackKind};
use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::logic::filter::Filter;
use ui_library::{Action, AddonAsk, Offer, Storage};

use super::menu::{choose_two, open_menu, ran};
use super::{BOARD, stage_of};
use crate::host::{Host, adds};
use crate::support::{App, FakeCopies, Scratch, settle};

const UPLOAD: &str = "upload_now";

pub(super) fn id(clip: u128) -> ClipId {
    ClipId::from_u128(clip)
}

pub(super) fn upload(storage: &str) -> Offer {
    Offer {
        addon: storage.to_owned(),
        action: UPLOAD.to_owned(),
        label: "Upload to the NAS".to_owned(),
        for_selection: true,
        ..Offer::default()
    }
}

/// The library with the storage "NAS", which answers what `offers` has.
fn with_storage(
    offers: impl IntoIterator<Item = (u128, Vec<Offer>)>,
) -> (Harness<'static, App>, Scratch) {
    with_storages(&["NAS"], offers)
}

/// The library with the storages `names`, which answer what `offers` has.
pub(super) fn with_storages(
    names: &[&str],
    offers: impl IntoIterator<Item = (u128, Vec<Offer>)>,
) -> (Harness<'static, App>, Scratch) {
    let added = (Host::default(), Vec::new());
    let (mut harness, _host, scratch) = stage_of(added, Filter::default(), Theme::Dark, BOARD);
    let storage = |name: &&str| {
        let id = name.to_lowercase();
        Storage { addon: format!("{id}-addon"), id, name: (*name).to_owned() }
    };
    let storages = names.iter().map(storage).collect();
    let offers = offers.into_iter().map(|(clip, offers)| (id(clip), offers)).collect();
    let copies = FakeCopies { offers, storages, ..FakeCopies::default() };
    harness.state_mut().copies = Some(copies);
    settle(&mut harness);
    (harness, scratch)
}

/// What the app was asked to have the storages do.
pub(super) fn asked(harness: &mut Harness<'_, App>) -> Vec<AddonAsk> {
    let actions = harness.state_mut().take_actions().into_iter();
    actions
        .filter_map(|action| if let Action::Addon(ask) = action { Some(ask) } else { None })
        .collect()
}

pub(super) fn click(harness: &mut Harness<'_, App>, item: &str) {
    harness.get_by_role_and_label(Role::MenuItem, item).click();
    harness.run();
}

/// Whose the lines are that tell the user that something is gone.
fn gone(harness: &Harness<'_, App>) -> Vec<String> {
    let failed = harness.state().added.as_ref().unwrap().1.take_failed();
    failed.into_iter().map(|(addon, _)| addon).collect()
}

/// Regression: Stop named no job, so it stopped the one that ran on the clip by then.
#[test]
fn stop_ends_the_job_it_was_offered_for_and_no_later_one() {
    let stop = |storage: &str, job: u64| Offer {
        action: "stop".to_owned(),
        label: "Stop uploading".to_owned(),
        for_selection: false,
        job: Some(job),
        ..upload(storage)
    };
    let (mut harness, _scratch) = with_storage([(2, vec![stop("nas", 1)])]);
    open_menu(&mut harness, "Round 2,");
    let copies = harness.state_mut().copies.as_mut().unwrap();
    copies.offers.insert(id(2), vec![stop("s3", 2)]);
    harness.run();
    click(&mut harness, "Stop uploading");
    assert_eq!(asked(&mut harness), []);
    assert_eq!(gone(&harness), ["nas-addon"]);
    open_menu(&mut harness, "Round 2,");
    click(&mut harness, "Stop uploading");
    let asks = asked(&mut harness);
    assert_eq!(asks.iter().map(|ask| ask.job).collect::<Vec<_>>(), [Some(2)]);
}

/// Regression: a pick went to clips the storage had not answered for, and to a clip whose offer had
/// gone since.
#[test]
fn a_storages_action_goes_to_the_clips_that_offer_it_and_to_none_that_is_still_open() {
    let (mut harness, _scratch) = with_storage([(1, vec![upload("nas")])]);
    choose_two(&mut harness);
    open_menu(&mut harness, "Round 2,");
    harness.get_by_role_and_label(Role::MenuItem, "Uploads").hover();
    harness.run();
    let rests = |harness: &Harness<'_, App>| {
        harness.get_by_role_and_label(Role::MenuItem, "NAS").accesskit_node().is_disabled()
    };
    assert!(rests(&harness), "nobody knows yet what it is for");
    harness.state_mut().copies.as_mut().unwrap().offers.insert(id(2), Vec::new());
    harness.run();
    assert!(!rests(&harness));
    harness.state_mut().take_actions();
    click(&mut harness, "NAS");
    let clips = |harness: &mut Harness<'_, App>| -> Vec<u128> {
        asked(harness).iter().map(|ask| ask.clip.as_u128()).collect()
    };
    assert_eq!(clips(&mut harness), [1]);

    // The one clip of a menu, whose upload goes while it is open.
    open_menu(&mut harness, "Round 2,");
    let copies = harness.state_mut().copies.as_mut().unwrap();
    copies.offers.insert(id(1), Vec::new());
    harness.run();
    click(&mut harness, "Upload to the NAS");
    assert_eq!(clips(&mut harness), [0; 0]);
    assert_eq!(gone(&harness), ["nas-addon"]);
}

/// Regression: a button that stood alone, without the word of its group, ran on clips its row in the
/// group rested for.
#[test]
fn a_button_in_the_bar_asks_what_its_row_in_a_group_asks() {
    let button = |name: &str| Contribution {
        needs_track: Some(Track::Microphone),
        in_selection_bar: Some(SelectionButton {
            label: format!("Clean with {name}"),
            ..SelectionButton::default()
        }),
        group: Some(super::menu::known(backspin_contract::group::Known::Uploads)),
        ..adds(name, Place::ClipMenu, name, None)
    };
    let addons = vec![("one", vec![button("One")]), ("two", vec![button("Two")])];
    let added = (Host::default(), addons.clone());
    let (mut harness, host, _scratch) = stage_of(added, Filter::default(), Theme::Dark, BOARD);
    choose_two(&mut harness);
    harness.get_by_role_and_label(Role::Button, "Uploads").click();
    harness.run();
    let is_resting = |harness: &Harness<'_, App>, role: Role, label: &str| {
        harness.get_by_role_and_label(role, label).accesskit_node().is_disabled()
    };
    assert!(is_resting(&harness, Role::MenuItem, "One"), "the clips have no microphone");
    harness.key_press(egui::Key::Escape);
    harness.run();
    host.set(&addons[..1]);
    harness.run();
    settle(&mut harness);
    assert!(is_resting(&harness, Role::Button, "Clean with One"));
    harness.get_by_role_and_label(Role::Button, "Clean with One").click();
    harness.run();
    assert_eq!(host.take_done(), []);
}

/// It began to rest while the menu stood open.
#[test]
fn a_pick_asks_once_more_what_its_line_rests_for() {
    let needs_track = Some(Track::Microphone);
    let clean = Contribution { needs_track, ..adds("clean", Place::ClipMenu, "Clean", None) };
    let added = (Host::default(), vec![("clean", vec![clean])]);
    let (mut harness, host, _scratch) = stage_of(added, Filter::default(), Theme::Dark, BOARD);
    let has_microphone = |harness: &mut Harness<'_, App>, has: bool| {
        let library = &mut harness.state_mut().library;
        let mut entry = library.entry(id(2)).unwrap().clone();
        let track =
            AudioTrackInfo { kind: AudioTrackKind::Microphone, sample_rate: 48_000, channels: 1 };
        entry.sidecar.audio = has.then_some(track).into_iter().collect();
        library.put(entry);
        settle(harness);
    };
    has_microphone(&mut harness, true);
    open_menu(&mut harness, "Round 2,");
    has_microphone(&mut harness, false);
    click(&mut harness, "Clean");
    assert_eq!(host.take_done(), [], "the clip has nothing to clean any more");
    assert_eq!(gone(&harness), ["clean"]);
    has_microphone(&mut harness, true);
    open_menu(&mut harness, "Round 2,");
    click(&mut harness, "Clean");
    assert_eq!(host.take_done(), [ran("clean", &[2])]);
}
