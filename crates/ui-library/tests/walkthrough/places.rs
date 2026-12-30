//! Where a clip is: only on this PC, also on a copy, or only there. The card's mark and what a
//! screen reader hears, the "Where" filter, what an add-on reports running on a clip, a clip only
//! on a copy whose add-on is not there (its click leads to Settings, Add-ons), the add-ons' entries
//! in the clip menu, and the delete dialog's "also delete the copy there".

use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::picture::{self, PICTURE_WIDTH, Stamp};
use bsp_store::library::{self, ClipEntry};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::{Action, AddonAsk, DELETE_REMOTE, Live, Offer, SettingsSection, Storage, Upload};

use crate::grid::plain;
use crate::support::{self, App, Clip, FakeCopies, Scratch, WINDOW, choose, settle};

/// What the copies are called on the clips' sidecars, and on their marks.
const LABEL: &str = "Backblaze B2 \u{b7} backspin";
const PLACE: &str = "Backblaze B2";

fn id(n: u128) -> ClipId {
    ClipId::from_u128(n)
}

/// Gives `entry` a copy on [`LABEL`] that stands for its video.
fn copy(paths: &AppPaths, entry: &ClipEntry) {
    let copy = ClipCopy {
        addon: AddonId::cloud_s3(),
        label: LABEL.to_owned(),
        target: "main".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: true,
        plays: true,
        detail: serde_json::Value::Null,
    };
    library::update_sidecar(&Catalogue::of(paths), entry, |sidecar| sidecar.copies.push(copy))
        .unwrap();
}

/// Round 1 only on this PC, Round 2 also on the copy, Round 3 only on the copy.
fn library(paths: &AppPaths) {
    Clip::new(1).write(paths);
    copy(paths, &Clip::new(2).write(paths));
    let only = Clip::new(3).write(paths);
    copy(paths, &only);
    // Its picture stays beside its sidecar when the video leaves, as the recorder wrote it.
    let grey = vec![120; usize::try_from(PICTURE_WIDTH * 459 * 4).unwrap()];
    let jpeg = picture::encode(PICTURE_WIDTH, 459, &grey, Stamp::of(&only)).unwrap();
    picture::write_picture(&Catalogue::of(paths), only.id, &only.video_path, &jpeg).unwrap();
    std::fs::remove_file(&only.video_path).unwrap();
}

fn offer(action: &str, label: &str) -> Offer {
    Offer {
        addon: AddonId::cloud_s3().as_str().to_owned(),
        action: action.to_owned(),
        label: label.to_owned(),
        for_selection: action == "upload_now",
        ..Offer::default()
    }
}

/// The add-on host: Round 1 uploads at 40 %, Round 1 offers "Upload now", Round 2 "Remove from
/// this PC" and the delete of its copy.
fn copies() -> FakeCopies {
    let mut copies = FakeCopies::default();
    let uploading = Live {
        addon: AddonId::cloud_s3().as_str().to_owned(),
        upload: Some(Upload::Going),
        words: Some(format!("Uploading to {PLACE}")),
        progress: Some((40, 100)),
        ..Live::default()
    };
    copies.live.insert(id(1), uploading);
    copies.offers.insert(id(1), vec![offer("upload_now", "Upload now")]);
    let delete = offer(DELETE_REMOTE, "Delete from Backblaze B2");
    copies.offers.insert(id(2), vec![offer("remove_from_pc", "Remove from this PC"), delete]);
    copies
}

fn started(scratch: &Scratch, copies: Option<FakeCopies>) -> Harness<'static, App> {
    library(&scratch.paths());
    let mut app = plain(scratch);
    app.copies = copies;
    let mut harness = support::harness(app, WINDOW);
    settle(&mut harness);
    harness
}

/// What a screen reader hears of the card of "Round {n}".
fn spoken(harness: &Harness<'_, App>, n: u128) -> String {
    let label = format!("Round {n},");
    let node = harness.get_by_label_contains(&label);
    node.accesskit_node().label().unwrap_or_default()
}

fn addon_asks(app: &mut App) -> Vec<AddonAsk> {
    let actions = app.take_actions().into_iter();
    actions
        .filter_map(|action| if let Action::Addon(ask) = action { Some(ask) } else { None })
        .collect()
}

#[test]
fn each_card_says_where_its_clip_is_and_what_runs_on_it() {
    let scratch = Scratch::new("places-marks");
    let mut harness = started(&scratch, Some(copies()));
    let mut ids = support::ids(harness.state());
    ids.sort_unstable();
    assert_eq!(ids, [1, 2, 3], "the clip only on the copy keeps its card");
    let one = spoken(&harness, 1);
    assert!(one.ends_with(", uploading to backblaze b2: 40 %"), "{one}");
    let two = spoken(&harness, 2);
    assert!(two.ends_with(&format!(", also on {}", PLACE.to_lowercase())), "{two}");
    let three = spoken(&harness, 3);
    assert!(three.ends_with(&format!(", only on {}", PLACE.to_lowercase())), "{three}");
    assert!(harness.state().library.is_here(id(2)) && !harness.state().library.is_here(id(3)));
    // The places are quiet clouds, the upload a pill; the shots hold them in both themes.
    for (theme, name) in [(Theme::Dark, "library-places"), (Theme::Light, "library-places-light")] {
        ui_theme::theme::activate(&harness.ctx, theme);
        harness.run();
        if let Some(path) = ui_theme::test_support::shots::save(&harness, name).unwrap() {
            assert!(path.is_file(), "{}", path.display());
        }
    }
}

#[test]
fn where_narrows_the_wall_to_the_clips_only_on_the_copy() {
    let scratch = Scratch::new("places-filter");
    let mut harness = started(&scratch, Some(copies()));
    harness.get_by_role_and_label(Role::Button, "Filter").click();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Where").click();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItemCheckBox, "Only in the cloud, 1 clip").click();
    settle(&mut harness);
    let shown: Vec<u128> =
        support::cards(&harness).iter().map(|(clip, _)| clip.as_u128()).collect();
    assert_eq!(shown, [3]);
    assert!(harness.query_by_label("Remove filter Where Only in the cloud").is_some());
}

#[test]
fn a_clip_whose_add_on_is_not_there_says_so_and_leads_to_the_add_ons() {
    let scratch = Scratch::new("places-blocked");
    let mut copies = copies();
    let why = "Private Cloud is switched off.";
    copies.unreachable.insert(id(3), why.to_owned());
    let mut harness = started(&scratch, Some(copies));
    let three = spoken(&harness, 3);
    assert!(three.ends_with(&format!(", needs its add-on: {why}")), "{three}");
    harness.get_by_label_contains("Round 3,").click();
    harness.run();
    let actions = harness.state_mut().take_edits();
    assert!(
        actions.contains(&Action::OpenSettings(SettingsSection::Addons)),
        "the click leads to the add-ons, not the viewer: {actions:?}"
    );
    assert!(!actions.iter().any(|action| matches!(action, Action::Open(_))), "{actions:?}");
    if let Some(path) =
        ui_theme::test_support::shots::save(&harness, "library-needs-addon").unwrap()
    {
        assert!(path.is_file(), "{}", path.display());
    }
}

#[test]
fn without_an_add_on_host_a_clip_only_on_a_copy_rests_with_its_reason() {
    let scratch = Scratch::new("places-no-host");
    let harness = started(&scratch, None);
    let three = spoken(&harness, 3);
    assert!(
        three.contains("needs its add-on: Only on Backblaze B2")
            && three.ends_with("No add-on runs here."),
        "{three}"
    );
    let two = spoken(&harness, 2);
    assert!(two.ends_with(&format!(", also on {}", PLACE.to_lowercase())), "{two}");
}

#[test]
fn the_clip_menu_holds_the_add_ons_entries_and_hands_the_pick_to_the_app() {
    let scratch = Scratch::new("places-menu");
    let mut harness = started(&scratch, Some(copies()));
    choose(&mut harness, 1, "Upload now");
    let asks = addon_asks(harness.state_mut());
    let expected = AddonAsk {
        clip: id(1),
        addon: AddonId::cloud_s3().as_str().to_owned(),
        action: "upload_now".to_owned(),
        then_delete: false,
    };
    assert_eq!(asks, [expected]);
    harness.get_by_label_contains("Round 2,").click_secondary();
    harness.run();
    assert!(harness.query_by_role_and_label(Role::MenuItem, "Remove from this PC").is_some());
    assert!(
        harness.query_by_role_and_label(Role::MenuItem, "Delete from Backblaze B2").is_none(),
        "the copy's delete is the delete dialog's choice, never an entry"
    );
}

/// With a multi-selection both the upload and Bring back are in the menu as soon as one selected
/// clip offers either, whichever clip the menu opened on. Round 1 offers the upload, Round 2 (up
/// already) neither, Round 3 (only on its copy) Bring back, and nobody answered for Round 4. Each
/// pick asks for the clips that offer it and for the unanswered one, whose add-on decides; an entry
/// for one clip stays with its clip.
#[test]
fn a_selected_clips_menu_holds_the_upload_and_bring_back_of_the_selection() {
    let scratch = Scratch::new("places-selection-both");
    Clip::new(4).write(&scratch.paths());
    let mut copies = copies();
    let back = Offer { for_selection: true, ..offer("bring_back", "Move back to this PC") };
    copies.offers.insert(id(3), vec![back]);
    let mut harness = started(&scratch, Some(copies));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.state_mut().take_actions();
    for round in [1, 3, 2] {
        harness.get_by_label_contains(&format!("Round {round},")).click_secondary();
        harness.run();
        for entry in ["Upload now", "Move back to this PC"] {
            let shown = harness.query_by_role_and_label(Role::MenuItem, entry).is_some();
            assert!(shown, "{entry} in the menu of Round {round}");
        }
        harness.key_press(egui::Key::Escape);
        harness.run();
    }
    let asked = harness.state_mut().take_actions().into_iter().find_map(|action| match action {
        Action::AskOffers(clips) => Some(clips.len()),
        _ => None,
    });
    assert_eq!(asked, Some(4), "the menu asks the add-ons about the selected clips");
    let picked = |harness: &mut Harness<'_, App>, on: u128, entry: &str| {
        choose(harness, on, entry);
        let asks = addon_asks(harness.state_mut());
        let mut clips: Vec<(u128, String)> =
            asks.into_iter().map(|ask| (ask.clip.as_u128(), ask.action)).collect();
        clips.sort_unstable();
        clips
    };
    let on = |action: &str, clips: [u128; 2]| clips.map(|clip| (clip, action.to_owned()));
    assert_eq!(picked(&mut harness, 3, "Upload now"), on("upload_now", [1, 4]));
    assert_eq!(picked(&mut harness, 1, "Move back to this PC"), on("bring_back", [3, 4]));
    assert_eq!(picked(&mut harness, 2, "Remove from this PC"), [(2, "remove_from_pc".to_owned())]);
    // Outside the selection a menu holds its own clip's entries only.
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label_contains("Round 2,").click_secondary();
    harness.run();
    assert!(harness.query_by_role_and_label(Role::MenuItem, "Upload now").is_none());
}

/// The storages "NAS" and "S3", as their add-ons name them.
fn two_storages() -> Vec<Storage> {
    let storage = |id: &str, name: &str| Storage {
        id: id.to_owned(),
        addon: format!("{id}-addon"),
        name: name.to_owned(),
    };
    vec![storage("nas", "NAS"), storage("s3", "S3")]
}

/// What the storage `id` offers as its upload.
fn upload_to(id: &str, name: &str) -> Offer {
    let addon = id.to_owned();
    Offer { addon, ..offer("upload_now", &format!("Upload to {name}")) }
}

/// Of a clip on this PC and one only on a copy, each storage gets the one it can take: Round 1 lies
/// here and nowhere else, Round 3 only on the copy, which the NAS brings back.
#[test]
fn the_uploads_of_all_storages_stand_together_and_each_gets_the_clips_it_can_take() {
    let scratch = Scratch::new("places-uploads");
    let mut copies = FakeCopies { storages: two_storages(), ..FakeCopies::default() };
    let back = Offer {
        addon: "nas".to_owned(),
        for_selection: true,
        ..offer("bring_back", "Bring back to this PC")
    };
    copies.offers.insert(id(1), vec![upload_to("nas", "the NAS"), upload_to("s3", "S3")]);
    copies.offers.insert(id(2), Vec::new());
    copies.offers.insert(id(3), vec![back]);
    let mut harness = started(&scratch, Some(copies));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    let open = |harness: &mut Harness<'_, App>| {
        harness.get_by_label_contains("Round 3,").click_secondary();
        harness.run();
        harness.get_by_role_and_label(Role::MenuItem, "Uploads").hover();
        harness.run();
    };
    let picked = |harness: &mut Harness<'_, App>, entry: &str| {
        harness.state_mut().take_actions();
        harness.get_by_role_and_label(Role::MenuItem, entry).click();
        harness.run();
        let asks = addon_asks(harness.state_mut()).into_iter();
        asks.map(|ask| (ask.addon, ask.clip.as_u128())).collect::<Vec<_>>()
    };
    for (name, storage) in [("NAS", "nas"), ("S3", "s3")] {
        open(&mut harness);
        assert_eq!(picked(&mut harness, name), [(storage.to_owned(), 1)]);
    }
    open(&mut harness);
    let on_three = [("nas".to_owned(), 3)];
    assert_eq!(picked(&mut harness, "Bring back to this PC"), on_three, "beside the group");

    // Alone, it says all of it itself.
    harness.state_mut().copies.as_mut().unwrap().storages.pop();
    choose(&mut harness, 1, "Upload to the NAS");
}

/// A storage that is on and has not answered yet has its line, and its upload comes into that.
#[test]
fn a_storage_that_is_slow_keeps_its_line_and_moves_nothing() {
    let scratch = Scratch::new("places-slow");
    let mut copies = FakeCopies { storages: two_storages(), ..FakeCopies::default() };
    copies.slow = vec!["nas".to_owned()];
    copies.offers.insert(id(1), vec![upload_to("s3", "S3")]);
    let mut harness = started(&scratch, Some(copies));
    harness.get_by_label_contains("Round 1,").click_secondary();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "Uploads").hover();
    harness.run();
    let rests = |harness: &Harness<'_, App>| {
        let own = harness.get_by_role_and_label(Role::MenuItem, "NAS");
        (own.accesskit_node().is_disabled(), own.rect())
    };
    let (is_resting, rect) = rests(&harness);
    assert!(is_resting);
    let copies = harness.state_mut().copies.as_mut().unwrap();
    copies.slow.clear();
    copies.offers.get_mut(&id(1)).unwrap().push(upload_to("nas", "the NAS"));
    harness.run();
    assert_eq!(rests(&harness), (false, rect));
    harness.state_mut().take_actions();
    harness.get_by_role_and_label(Role::MenuItem, "NAS").click();
    harness.run();
    let asks = addon_asks(harness.state_mut());
    assert_eq!(asks.iter().map(|ask| ask.addon.as_str()).collect::<Vec<_>>(), ["nas"]);
}

/// The storages are asked as the button goes down, once for the menu.
#[test]
fn the_storages_are_asked_before_the_menu_opens_and_once() {
    let scratch = Scratch::new("places-asked");
    let mut harness = started(&scratch, Some(copies()));
    harness.state_mut().take_actions();
    let asked = |harness: &mut Harness<'_, App>| {
        let actions = harness.state_mut().take_actions().into_iter();
        actions.filter(|action| matches!(action, Action::AskOffers(_))).count()
    };
    let pos = support::card_rect(&harness, 2).center();
    let press = |harness: &Harness<'_, App>, pressed: bool| {
        let (button, modifiers) = (egui::PointerButton::Secondary, egui::Modifiers::NONE);
        harness.event(egui::Event::PointerButton { pos, button, pressed, modifiers });
    };
    harness.event(egui::Event::PointerMoved(pos));
    harness.step();
    assert_eq!(asked(&mut harness), 0, "not while the pointer only passes");
    press(&harness, true);
    harness.step();
    assert_eq!(asked(&mut harness), 1);
    press(&harness, false);
    harness.run();
    assert!(harness.query_by_role_and_label(Role::MenuItem, "Remove from this PC").is_some());
    assert_eq!(asked(&mut harness), 0, "the menu that opened asks no more");
}

/// No limit on the selection the add-ons are asked about: the menu of a selection of 40 clips asks
/// the add-ons about all 40, the clicked clip first, not about a sample of them, so an upload only
/// the last of them offers is in the menu of the first, and picked there it asks for that clip
/// alone.
#[test]
fn a_large_selections_menu_asks_about_every_clip_and_holds_what_the_last_offers() {
    let scratch = Scratch::new("places-selection-large");
    support::write_clips(&scratch.paths(), 4..=40);
    let mut copies = FakeCopies::default();
    for n in 1..40 {
        copies.offers.insert(id(n), Vec::new());
    }
    copies.offers.insert(id(40), vec![offer("upload_now", "Upload now")]);
    let mut harness = started(&scratch, Some(copies));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.state_mut().take_actions();
    // Not the wall's first clip: the clicked one leads the ask wherever it stands.
    harness.get_by_label_contains("Round 2,").click_secondary();
    harness.run();
    let asked = harness.state_mut().take_actions().into_iter().find_map(|action| match action {
        Action::AskOffers(clips) => Some(clips),
        _ => None,
    });
    let asked = asked.expect("the menu asks the add-ons");
    assert_eq!((asked.len(), asked.first()), (40, Some(&id(2))), "every clip, the clicked first");
    assert_eq!(asked.iter().filter(|&&clip| clip == id(2)).count(), 1, "the clicked clip once");
    harness.get_by_role_and_label(Role::MenuItem, "Upload now").click();
    harness.run();
    let asks = addon_asks(harness.state_mut());
    assert_eq!(asks.iter().map(|ask| ask.clip).collect::<Vec<_>>(), [id(40)], "{asks:?}");
}

#[test]
fn delete_can_take_the_copy_along_and_waits_for_the_add_on_first() {
    let scratch = Scratch::new("places-delete");
    let mut harness = started(&scratch, Some(copies()));
    choose(&mut harness, 2, "Delete");
    let also = format!("Also delete the copy on {PLACE}");
    harness.get_by_role_and_label(Role::CheckBox, &also).click();
    harness.run();
    let gone = format!("The copy on {PLACE} is deleted permanently too.");
    assert!(harness.query_by_label(&gone).is_some(), "the warning shows while the box is on");
    harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    harness.run();
    let asks = addon_asks(harness.state_mut());
    assert_eq!(asks.len(), 1, "{asks:?}");
    let ask = &asks[0];
    assert_eq!((ask.clip, ask.action.as_str(), ask.then_delete), (id(2), DELETE_REMOTE, true));
    assert!(harness.state().library.is_here(id(2)), "the clip here waits for the copy's delete");
}

/// Every clip of the wall selected and the delete's question open.
fn asked_for_all(harness: &mut Harness<'_, App>) {
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.state_mut().take_actions();
    harness.get_by_role_and_label(Role::Button, "Delete the 3 clips selected").click();
    harness.run();
    harness.run();
}

/// Regression: the question of several clips said nothing of their copies elsewhere, so nobody
/// could tell whether they go. It names the place and how many, leaves them alone until the user
/// ticks the box, and then the copies go first, each before its clip here.
#[test]
fn a_delete_of_several_clips_says_what_happens_to_their_copies_and_can_take_them_along() {
    let scratch = Scratch::new("places-delete-many");
    let mut copies = copies();
    copies.offers.insert(id(3), vec![offer(DELETE_REMOTE, "Delete from Backblaze B2")]);
    let mut harness = started(&scratch, Some(copies));
    asked_for_all(&mut harness);
    let asked = harness.state_mut().take_actions();
    assert!(
        asked.iter().any(|action| matches!(action, Action::AskOffers(clips) if clips.len() == 3)),
        "the question asks the add-ons itself, no menu opened before: {asked:?}"
    );
    let stay = format!("The 2 copies on {PLACE} stay. 1 clip is only there.");
    assert!(harness.query_by_label(&stay).is_some(), "off at first, and it says so");
    assert!(harness.query_by_label_contains("are deleted from this PC permanently").is_some());
    if let Some(path) =
        ui_theme::test_support::shots::save(&harness, "library-delete-many").unwrap()
    {
        assert!(path.is_file(), "{}", path.display());
    }
    let also = format!("Also delete the 2 copies on {PLACE}");
    harness.get_by_role_and_label(Role::CheckBox, &also).click();
    harness.run();
    let gone = format!("The 2 copies on {PLACE} are deleted permanently too.");
    assert!(harness.query_by_label(&gone).is_some(), "the warning shows while the box is on");
    if let Some(path) =
        ui_theme::test_support::shots::save(&harness, "library-delete-many-on").unwrap()
    {
        assert!(path.is_file(), "{}", path.display());
    }
    harness.get_by_role_and_label(Role::Button, "Delete 3 clips").click();
    harness.run();
    settle(&mut harness);
    let mut asks: Vec<_> = addon_asks(harness.state_mut())
        .into_iter()
        .map(|ask| (ask.clip.as_u128(), ask.action, ask.then_delete))
        .collect();
    asks.sort_unstable();
    assert_eq!(asks, [2, 3].map(|clip| (clip, DELETE_REMOTE.to_owned(), true)));
    assert_eq!(support::ids(harness.state()).len(), 2, "only the clip without a copy went yet");
}

/// The box left off deletes the clips here and asks nothing of an add-on; a copy its add-on cannot
/// delete is counted apart, with the reason.
#[test]
fn a_delete_of_several_clips_leaves_the_copies_alone_until_the_box_is_ticked() {
    let scratch = Scratch::new("places-delete-many-off");
    let mut copies = copies();
    let why = "The key may not delete.".to_owned();
    let refused = Offer { disabled: Some(why.clone()), ..offer(DELETE_REMOTE, "Delete") };
    copies.offers.insert(id(3), vec![refused]);
    let mut harness = started(&scratch, Some(copies));
    asked_for_all(&mut harness);
    let also = format!("Also delete the copy on {PLACE}");
    assert!(harness.query_by_role_and_label(Role::CheckBox, &also).is_some());
    let stays = format!("The copy on {PLACE} stays. {why}");
    assert!(harness.query_by_label(&stays).is_some(), "why the other one stays");
    harness.state_mut().take_actions();
    harness.get_by_role_and_label(Role::Button, "Delete 3 clips").click();
    harness.run();
    settle(&mut harness);
    assert_eq!(addon_asks(harness.state_mut()), [], "no copy was asked to go");
    assert_eq!(support::ids(harness.state()), [0_u128; 0], "the clips here went");
}

/// Regression: the card of a clip only in the cloud had no picture, although its `.jpg` lay beside
/// its sidecar. The look for the video came before the look for the picture.
#[test]
fn the_card_of_a_clip_only_on_the_copy_shows_the_picture_that_stayed_on_this_pc() {
    let scratch = Scratch::new("places-picture");
    let harness = started(&scratch, None);
    let library = &harness.state().library;
    assert!(!library.is_here(id(3)), "its video is not on this PC");
    let [width, height] = library.picture_size(id(3)).expect("the card has a picture");
    assert!(width >= 160 && height >= 90, "the stored picture, not a poster: {width}x{height}");
    assert!(library.picture_size(id(1)).is_some(), "as the card of a clip that is here");
}
