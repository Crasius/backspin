//! The Export list on the stage: X then a digit in Trim asks for the kept part with the kept
//! tracks, in the Viewer for the whole clip with the sound as it plays, "Edit presets…" asks for
//! the settings, and a typed "x" in the Name field exports nothing (UI-01).

use bsp_media::test_support::frames;
use bsp_model::clip::Trim;
use bsp_model::settings::{ExportPreset, PresetId};
use bsp_testkit::Watchdog;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use ui_editor::{EditorAction, Labels};

use crate::DEADLINE;
use crate::rig::Rig;

/// The exports the stage asked for so far.
fn exports(rig: &Rig) -> Vec<EditorAction> {
    let actions = rig.shell().actions.iter();
    actions.filter(|action| matches!(action, EditorAction::Export { .. })).cloned().collect()
}

/// X, and the frames that open the list below its button with its first entry focused.
fn open_list(rig: &mut Rig) {
    rig.press(Key::X);
    rig.harness.run_steps(2);
    assert!(
        rig.harness.get_by_role_and_label(Role::MenuItem, "Discord").is_focused(),
        "X opens the list with its first preset focused"
    );
}

#[test]
fn x_then_1_in_trim_asks_for_the_kept_part_with_the_kept_tracks() {
    let _watchdog = Watchdog::new("export from trim", DEADLINE);
    let mut rig = Rig::trim("export-trim", Labels::Record);
    rig.editor().set_presets(&ExportPreset::shipped());
    for _ in 0..10 {
        rig.press(Key::Period);
    }
    rig.settle_on(10);
    rig.press(Key::I);
    rig.press_with(Modifiers::SHIFT, Key::ArrowRight);
    rig.settle_on(40);
    rig.press(Key::O);
    rig.harness.get_by_role_and_label(Role::Switch, "Keep Microphone").click();
    rig.harness.run_steps(2);
    open_list(&mut rig);
    rig.press(Key::Num1);
    rig.harness.run();
    let clip = rig.entry.id;
    let asked = EditorAction::Export {
        clip,
        range: Some(Trim { start: frames(10), end: frames(40) }),
        preset: PresetId::new("discord"),
        gains: vec![100, 0],
    };
    assert_eq!(exports(&rig), [asked]);
    assert!(rig.harness.query_by_role(Role::MenuItem).is_none(), "the pick closes the list");
    assert_eq!(rig.shell().editor().trim(), Some((frames(10), frames(40))), "the points stay");
}

#[test]
fn the_viewers_list_takes_the_whole_clip_with_the_sound_as_it_plays() {
    let _watchdog = Watchdog::new("export from the viewer", DEADLINE);
    let mut rig = Rig::open("export-viewer", Labels::Record);
    rig.editor().set_presets(&ExportPreset::shipped());
    rig.harness.get_by_role_and_label(Role::Button, "Export").click();
    rig.harness.run_steps(2);
    rig.harness.get_by_role_and_label(Role::MenuItem, "YouTube").click();
    rig.harness.run();
    let tracks = rig.shell().editor().player().tracks().len();
    let asked = EditorAction::Export {
        clip: rig.entry.id,
        range: None,
        preset: PresetId::new("youtube"),
        gains: vec![100; tracks],
    };
    assert_eq!(exports(&rig), [asked]);
    rig.press(Key::X);
    rig.harness.run_steps(2);
    rig.harness.get_by_role_and_label(Role::MenuItem, "Edit presets\u{2026}").click();
    rig.harness.run();
    assert!(rig.took(|action| *action == EditorAction::EditPresets));
}

#[test]
fn a_typed_x_in_the_name_field_exports_nothing() {
    let _watchdog = Watchdog::new("export typing guard", DEADLINE);
    let mut rig = Rig::open("export-typing", Labels::Record);
    rig.editor().set_presets(&ExportPreset::shipped());
    rig.press(Key::F2);
    rig.harness.run();
    rig.press(Key::X);
    rig.harness.get_by_role(Role::TextInput).type_text("x");
    rig.press(Key::Num1);
    rig.harness.run();
    assert!(rig.harness.query_by_role(Role::MenuItem).is_none(), "no list opened");
    assert!(exports(&rig).is_empty(), "nothing exported");
}

/// The list open in the Viewer, in Trim and in full screen, saved as `Export-<where>` with
/// `BSP_SHOTS` set; each place opens it at its button.
#[test]
fn the_list_stands_below_its_button_in_each_place() {
    let _watchdog = Watchdog::new("export list shots", DEADLINE);
    let mut rig = Rig::open("export-shots", Labels::Record);
    rig.editor().set_presets(&ExportPreset::shipped());
    rig.harness.run_steps(2);
    shoot(&mut rig, "viewer");
    rig.press(Key::E);
    rig.harness.run_steps(2);
    shoot(&mut rig, "trim");
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    rig.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    rig.harness.run_steps(2);
    rig.harness.hover_at(rig.places().picture.center());
    rig.harness.step();
    shoot(&mut rig, "full");
}

/// Opens the list with X, checks it stands beside its button (below it, or above it at the
/// window's foot as in Trim's control row), saves the shot `Export-<place>` and
/// closes it with Escape.
fn shoot(rig: &mut Rig, place: &str) {
    let button = rig.harness.get_by_role_and_label(Role::Button, "Export").rect();
    open_list(rig);
    let first = rig.harness.get_by_role_and_label(Role::MenuItem, "Discord").rect();
    let menu =
        rig.harness.get_all_by_role(Role::MenuItem).fold(first, |all, item| all.union(item.rect()));
    let is_beside = menu.top() >= button.bottom() - 1.0 || menu.bottom() <= button.top() + 1.0;
    assert!(is_beside, "{place}: {menu:?} beside its button {button:?}");
    save(rig, &format!("Export-{place}"));
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_role(Role::MenuItem).is_none(), "{place}: Escape closes it");
}

/// Saves the shot `name`, if shots are on.
fn save(rig: &mut Rig, name: &str) {
    if let Some(path) = ui_theme::test_support::shots::save(&mut rig.harness, name).unwrap() {
        println!("shot {}", path.display());
    }
}
