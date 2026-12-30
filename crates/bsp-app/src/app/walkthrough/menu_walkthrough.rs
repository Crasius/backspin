//! The library's clip menu in the app: Trim opens the clip straight in Trim, not in the Viewer
//! first, and Trim's back button returns to the library, which opened it. With the add-ons that
//! ship all on, the menu has the rows it had when Backspin did all of this itself, in the same
//! order and blocks, and one line for the uploads of all storages: the add-on for collections and tags is at work, the three storages and
//! the entry about the link are in memory. The two overlays put nothing there.

use std::sync::Arc;

use backspin_contract::group::{Group, Known, Step};
use backspin_contract::link::AddonState;
use backspin_contract::place::{Content, Contribution, Does, Place};
use backspin_contract::view::MenuEntry;
use bsp_ipc::storage::message::action::{DELETE_REMOTE, REMOVE_FROM_PC, UPLOAD_NOW};
use bsp_ipc::storage::message::{Action, ToStorage};
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::Mode;

use super::{Clip, NOW_MS, Stage, World, organised};
use crate::app::App;
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::{Deliver, Dial, LinkState, Wire};
use crate::app::addons::{Standing, Storage};
use crate::app::host::fake::FakeHost;
use crate::app::nav::Page;
use crate::app::parts::AddonParts;

#[test]
fn the_menus_trim_opens_trim_straight_away_and_its_back_returns_to_the_library() {
    let world = World::new("menu-trim");
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, "Trim").click();
    stage.harness.step();
    let editor = stage.harness.state().stage.editor();
    assert_eq!(editor.mode(), Mode::Trim, "Trim from the first frame, no Viewer before it");
    stage.until("Trim's strip", |app: &App| {
        let editor = app.stage.editor();
        editor.mode() == Mode::Trim && editor.held_strips() > 0
    });
    stage.settle();
    let app = stage.harness.state();
    assert_eq!(app.stage.editor().clip().map(|clip| clip.id), Some(ClipId::from_u128(2)));
    assert!(stage.harness.query_by_label("Save as new clip").is_some(), "Trim's control row");
    stage.harness.get_by_role_and_label(Role::Button, "Back to the clip (Esc)").click();
    stage.settle();
    assert!(!stage.harness.state().stage.is_open(), "back to the library, not to a Viewer");
    assert!(stage.has_frame(Page::Library));
    stage.check_frame();
}

/// The storages as clips know them, with what each offers for a clip that lies at the second. The
/// delete of the copy is the delete dialog's, no entry.
const STORAGES: [(&str, &[(&str, &str)]); 3] = [
    ("share", &[(UPLOAD_NOW, "Upload to Network share (NAS)")]),
    (
        "cloud-s3",
        &[(REMOVE_FROM_PC, "Remove from this PC"), (DELETE_REMOTE, "Delete in the cloud storage")],
    ),
    ("backspin-cloud", &[(UPLOAD_NOW, "Upload to Backspin Cloud")]),
];

/// Each storage behind a dial of its own.
struct Dials([(&'static str, Arc<FakeDial>); 3]);

impl Dial for Dials {
    fn dial(&self, storage: &Storage, deliver: Deliver) -> Result<Box<dyn Wire>, bsp_i18n::Kept> {
        let own = self.0.iter().find(|(id, _)| *id == storage.id.as_str());
        own.expect("a storage of the test").1.dial(storage, deliver)
    }
}

/// A storage in memory that offers these actions for every clip.
pub(super) fn dial(
    (id, offers): (&'static str, &'static [(&'static str, &'static str)]),
) -> Arc<FakeDial> {
    let action = |(id, label): &(&str, &str)| Action {
        id: (*id).to_owned(),
        label: (*label).to_owned(),
        disabled: None,
    };
    FakeDial::new(Arc::new(move |message: &ToStorage| match message {
        ToStorage::Hello { .. } => fake::hello(id),
        ToStorage::ClipActions { ask, clips, .. } => {
            fake::offers(*ask, clips, |_| Some(offers.iter().map(action).collect()))
        }
        _ => Vec::new(),
    }))
}

/// The host with the packages of the three, the last of them with its entry about a link.
fn shipped() -> FakeHost {
    let share = |label: &str, detail: &str| MenuEntry {
        label: label.to_owned(),
        detail: detail.to_owned(),
        action: Some(1),
        ..MenuEntry::default()
    };
    let link = MenuEntry {
        entries: vec![
            share("Original quality", "1440p120 \u{b7} 212 MB"),
            MenuEntry { is_checked: true, ..share("Balanced", "1080p60 \u{b7} 41 MB") },
        ],
        ..share("Share link", "")
    };
    let mut cloud = fake::addon("backspin-cloud", "Backspin Cloud", ("Backspin Cloud", "cloud"));
    cloud.package.setup.contributions.push(Contribution {
        group: Some(Group(vec![Step { key: Known::Share.key().to_owned(), ..Step::default() }])),
        one_clip: true,
        does: Does::Asks,
        ..Contribution::new("link", Place::ClipMenu, "Share link")
    });
    let own = fake::addon("s3-storage", "Private Cloud", ("Private Cloud", "cloud"));
    FakeHost::new(vec![own, fake::share("network-share"), cloud])
        .with_content("backspin-cloud/link", Content::Menu(vec![link]))
}

/// The app with every add-on that ships on, two clips on the wall.
fn with_all(name: &str) -> Stage {
    let world = World::new(name);
    world.write_clips(&[Clip::new(1), Clip::new(2)]);
    world.recorder.serve();
    let host = shipped();
    let dials = STORAGES.map(|own| (own.0, dial(own)));
    let mut parts = world.parts();
    let on = |own: &AddonState| Storage::of(&own.package, Standing::On);
    parts.addons = AddonParts {
        storages: host.addons().iter().filter_map(on).collect(),
        missing: Vec::new(),
        dial: Arc::new(Dials(dials.clone())),
    };
    let now = WallTime::from_unix_millis(NOW_MS);
    parts.host = organised::beside(host.parts(), world.scratch.paths(), now);
    let mut stage = world.start_with(parts);
    for (_, dial) in &dials {
        dial.set_wake(stage.wakes.wake());
    }
    stage.until("the storages to be ready", |app| {
        let is_ready = |id| app.addons.link(id).is_some_and(|own| own.state() == LinkState::Ready);
        STORAGES.iter().all(|(id, _)| is_ready(id))
    });
    stage.settle();
    stage
}

fn open_menu(stage: &mut Stage) {
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.settle();
}

/// The rows of the open menu from the top: "-" where a line parts two blocks, and "(...)" around
/// one that rests.
fn rows(stage: &Stage) -> Vec<String> {
    let items = stage.harness.query_all_by_role(Role::MenuItem);
    let mut items: Vec<_> = items
        .map(|item| {
            let node = item.accesskit_node();
            let label = node.label().unwrap_or_default();
            let said = if node.is_disabled() { format!("({label})") } else { label };
            (item.rect(), said)
        })
        .collect();
    items.sort_by(|a, b| a.0.top().total_cmp(&b.0.top()));
    let mut rows = Vec::new();
    let mut foot = None;
    for (rect, said) in items {
        if foot.is_some_and(|foot| rect.top() > foot + 1.0) {
            rows.push("-".to_owned());
        }
        foot = Some(rect.bottom());
        rows.push(said);
    }
    rows
}

#[test]
fn with_the_add_ons_that_ship_a_clips_menu_has_its_rows_and_one_for_all_uploads() {
    let mut stage = with_all("menu-shipped");
    open_menu(&mut stage);
    let wanted = [
        "Play",
        "Share link",
        "-",
        "Select",
        "Edit details",
        "Rename",
        "Add tag",
        "Add to collection\u{2026}",
        "-",
        "Favourite",
        "Trim",
        "Show in folder",
        "Copy file",
        "Export",
        "Re-encode",
        "-",
        "Uploads",
        "Remove from this PC",
        "-",
        "Delete",
    ];
    assert_eq!(rows(&stage), wanted);
    stage.harness.get_by_role_and_label(Role::MenuItem, "Share link").hover();
    stage.settle();
    let beside = stage.harness.query_all_by_role(Role::MenuItemCheckBox);
    let beside: Vec<_> = beside.filter_map(|item| item.accesskit_node().label()).collect();
    assert_eq!(beside, ["Original quality", "Balanced"], "beside the entry itself, no fold");
    // Two of the three storages can take the clip, each by its short name.
    stage.harness.get_by_role_and_label(Role::MenuItem, "Uploads").hover();
    stage.settle();
    let names = ["Backspin Cloud", "Network (NAS)"];
    for name in names {
        assert!(stage.harness.query_by_role_and_label(Role::MenuItem, name).is_some(), "{name}");
    }
    assert!(stage.harness.query_by_role_and_label(Role::MenuItem, "Private Cloud").is_none());
}

#[test]
fn with_the_add_ons_that_ship_the_menu_of_a_selection_has_the_same_rows() {
    let mut stage = with_all("menu-shipped-many");
    stage.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    stage.settle();
    open_menu(&mut stage);
    let wanted = [
        "(Play)",
        "Share link",
        "-",
        "Deselect",
        "(Edit details)",
        "(Rename)",
        "Add tag to 2 clips",
        "Add 2 clips to collection\u{2026}",
        "-",
        "Favourite 2 clips",
        "(Trim)",
        "Show in folder",
        "Copy 2 files",
        "Export 2 clips",
        "Re-encode 2 clips",
        "-",
        "Uploads",
        "Remove from this PC",
        "-",
        "Delete 2 clips",
    ];
    assert_eq!(rows(&stage), wanted);
}
