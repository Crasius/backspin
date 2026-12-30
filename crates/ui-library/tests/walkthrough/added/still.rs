//! An open menu does not move: what answers late takes the line that waited for it, and what has no
//! line is there when the menu opens next.

use backspin_contract::clip::ClipId as Id;
use backspin_contract::group::Known;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Contribution, Does, Place};
use backspin_contract::view::MenuEntry;
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::settings::Theme;
use egui::Rect;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::Offer;
use ui_library::logic::filter::Filter;

use super::menu::{choose_two, items, known, open_menu};
use super::picks::{asked, click, id, upload, with_storages};
use super::{BOARD, stage_of};
use crate::host::{Host, adds};
use crate::support::{App, settle};

fn way(label: &str, action: u32) -> MenuEntry {
    MenuEntry { label: label.to_owned(), action: Some(action), ..MenuEntry::default() }
}

/// An entry of the add-on "cloud" that decides per clip, and the library with it and `others`.
fn slow(
    own: Contribution,
    others: Vec<(&'static str, Vec<Contribution>)>,
) -> (Harness<'static, App>, Host, crate::support::Scratch) {
    let own = Contribution { does: Does::Asks, ..own };
    let added = (Host::default(), [vec![("cloud", vec![own])], others].concat());
    stage_of(added, Filter::default(), Theme::Dark, BOARD)
}

fn point_at(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_role_and_label(Role::MenuItem, label).hover();
    harness.run();
}

fn rect_of(harness: &Harness<'_, App>, label: &str) -> Rect {
    harness.get_by_role_and_label(Role::MenuItem, label).rect()
}

fn is_resting(harness: &Harness<'_, App>, label: &str) -> bool {
    harness.get_by_role_and_label(Role::MenuItem, label).accesskit_node().is_disabled()
}

/// Regression: the menu of a day with one line showed what that opens at once, also when it came
/// while the menu stood open.
#[test]
fn a_menu_of_one_line_stays_that_line_when_several_entries_come() {
    let (mut harness, host, _scratch) =
        slow(adds("share", Place::GroupMenu, "Share", None), Vec::new());
    open_menu(&mut harness, "Yesterday");
    assert_eq!(items(&harness), ["Share"]);
    let stood = rect_of(&harness, "Share");
    let about = host.asked("share").unwrap();
    host.show("cloud", "share", about, Content::Menu(vec![way("Link", 1), way("File", 2)]));
    harness.run();
    assert_eq!(items(&harness), ["Share"]);
    assert_eq!(rect_of(&harness, "Share"), stood);
    point_at(&mut harness, "Share");
    assert_eq!(items(&harness), ["Share", "Link", "File"], "beside it");
}

/// Regression: an answer was read as if it stood nowhere, so an entry below the word of its group
/// said that once more.
#[test]
fn a_late_entry_says_of_its_group_only_what_does_not_stand_over_it() {
    let uploads = || Some(known(Known::Uploads));
    let of = |id: &str| Contribution { group: uploads(), ..adds(id, Place::ClipMenu, id, None) };
    let (mut harness, host, _scratch) = slow(of("Cloud"), vec![("nas", vec![of("NAS")])]);
    let entry = |label: &str, action| MenuEntry {
        group: uploads(),
        alone: format!("Upload to {label}"),
        ..way(label, action)
    };
    let shows = |clip: u128, entries| {
        host.show("cloud", "Cloud", About::Clips(vec![Id(clip)]), Content::Menu(entries));
    };
    open_menu(&mut harness, "Round 2,");
    point_at(&mut harness, "Uploads");
    shows(2, vec![entry("The cloud", 1)]);
    harness.run();
    assert!(rect_of(&harness, "The cloud").is_positive(), "{:?}", items(&harness));

    open_menu(&mut harness, "Round 1,");
    point_at(&mut harness, "Uploads");
    shows(1, vec![entry("Today", 1), entry("Tonight", 2)]);
    harness.run();
    point_at(&mut harness, "Cloud");
    let lines = items(&harness);
    let told: Vec<_> = lines.iter().filter(|own| own.contains("Uploads")).collect();
    assert_eq!(told, ["Uploads"], "{lines:?}");
    assert!(lines.ends_with(&["Today".to_owned(), "Tonight".to_owned()]), "{lines:?}");
}

/// Regression: a line that waited became a second "Uploads" beside the one that was there.
#[test]
fn late_entries_of_another_group_open_beside_the_line_that_waited() {
    let uploads = || Some(known(Known::Uploads));
    let of = |id: &str| Contribution { group: uploads(), ..adds(id, Place::ClipMenu, id, None) };
    let others = vec![("nas", vec![of("NAS")])];
    let (mut harness, host, _scratch) =
        slow(adds("send", Place::ClipMenu, "Send away", None), others);
    open_menu(&mut harness, "Round 2,");
    let stood = items(&harness);
    let entry = |label, action| MenuEntry { group: uploads(), ..way(label, action) };
    let entries = vec![entry("Today", 1), entry("Tonight", 2)];
    host.show("cloud", "send", About::Clips(vec![Id(2)]), Content::Menu(entries));
    harness.run();
    assert_eq!(items(&harness), stood);
    point_at(&mut harness, "Send away");
    let shown = items(&harness);
    assert_eq!(shown[..stood.len()], stood);
    assert_eq!(shown[stood.len()..], ["Uploads"], "with the word of their group");
}

/// Regression: whatever a slow storage offered came into its line in Uploads; and with another
/// clip's upload there already, a late "Bring back" had none.
#[test]
fn only_an_upload_comes_into_uploads_and_a_copy_has_a_line_of_its_own() {
    let back = Offer {
        action: "bring_back".to_owned(),
        label: "Move back to this PC".to_owned(),
        ..upload("nas")
    };
    let of_two = vec![upload("nas"), upload("s3")];
    let (mut harness, _scratch) = with_storages(&["NAS", "S3"], [(2, of_two)]);
    let library = &mut harness.state_mut().library;
    let mut entry = library.entry(id(1)).unwrap().clone();
    entry.sidecar.copies = vec![ClipCopy {
        addon: AddonId::new("nas").unwrap(),
        label: "NAS".to_owned(),
        target: "cellar".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: true,
        plays: false,
        detail: serde_json::Value::Null,
    }];
    library.put(entry);
    settle(&mut harness);
    choose_two(&mut harness);
    open_menu(&mut harness, "Round 2,");
    let shown = items(&harness);
    assert!(shown.contains(&"Copy on NAS".to_owned()), "{shown:?}");
    assert!(!shown.contains(&"Copy on S3".to_owned()), "none of these lies there: {shown:?}");
    point_at(&mut harness, "Uploads");
    let rows = ["Uploads", "NAS", "S3"];
    let stood = rows.map(|own| rect_of(&harness, own));
    let waits = rect_of(&harness, "Copy on NAS");
    assert!(["NAS", "S3", "Copy on NAS"].iter().all(|own| is_resting(&harness, own)));

    let copies = harness.state_mut().copies.as_mut().unwrap();
    copies.offers.insert(id(1), vec![back]);
    harness.run();
    assert_eq!(rows.map(|own| rect_of(&harness, own)), stood);
    assert!(["NAS", "S3"].iter().all(|own| !is_resting(&harness, own)));
    assert_eq!(rect_of(&harness, "Move back to this PC"), waits, "not under Uploads");
    harness.state_mut().take_actions();
    click(&mut harness, "Move back to this PC");
    let asks = asked(&mut harness);
    assert_eq!(asks.iter().map(|ask| ask.clip).collect::<Vec<_>>(), [id(1)]);
}

/// Regression: what came late was bounded for each answer alone, so two rows that waited had
/// thousands of entries each.
#[test]
fn a_late_answer_of_thousands_of_entries_gets_as_much_as_an_add_on_has() {
    let nas = Contribution { does: Does::Asks, ..adds("nas", Place::ClipMenu, "NAS", None) };
    let (mut harness, host, _scratch) =
        slow(adds("send", Place::ClipMenu, "Send away", None), vec![("nas", vec![nas])]);
    open_menu(&mut harness, "Round 2,");
    for (addon, id) in [("cloud", "send"), ("nas", "nas")] {
        let entries = (0..6_000).map(|at| way(&format!("{addon} {at}"), at)).collect();
        host.show(addon, id, About::Clips(vec![Id(2)]), Content::Menu(entries));
    }
    harness.run();
    for (addon, row) in [("cloud ", "Send away"), ("nas ", "NAS")] {
        point_at(&mut harness, row);
        let count = items(&harness).iter().filter(|own| own.starts_with(addon)).count();
        assert_eq!(count, 499, "{row}, which counts itself");
    }
}
