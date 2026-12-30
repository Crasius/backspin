//! The Export list on the stage: X then a digit in Trim asks for the kept part with the kept
//! tracks, in the Viewer for the whole clip with the sound as it plays, "Edit presets…" asks for
//! the settings, and a typed "x" in the Name field exports nothing (UI-01). What add-ons have for an
//! export stands under the presets and is about the clip.

use backspin_contract::clip::ClipId;
use backspin_contract::group::{Group, Known, Step};
use backspin_contract::link::{About, ToHost};
use backspin_contract::op::Track;
use backspin_contract::place::{Content, Contribution, Does, Place};
use backspin_contract::view::MenuEntry;
use bsp_media::test_support::frames;
use bsp_model::clip::Trim;
use bsp_model::settings::{ExportPreset, PresetId};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{EditorAction, Labels, Mode};

use crate::added::{Host, contribution, open};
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
    rig.rest();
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
    let mut rig = Rig::open("export-viewer", Labels::Record);
    rig.editor().set_presets(&ExportPreset::shipped());
    rig.harness.get_by_role_and_label(Role::Button, "Export").click();
    rig.harness.run_steps(2);
    rig.harness.get_by_role_and_label(Role::MenuItem, "YouTube").click();
    rig.rest();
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
    rig.rest();
    assert!(rig.took(|action| *action == EditorAction::EditPresets));
}

/// An entry of `id` in the menu of a clip, in `group`.
fn entry(group: Known, id: &str, title: &str) -> Contribution {
    let step = Step { key: group.key().to_owned(), ..Step::default() };
    let own = contribution(id, &Place::ClipMenu, title);
    Contribution { group: Some(Group(vec![step])), does: Does::Runs, ..own }
}

/// The lines of the open list, each with whether it rests.
fn lines(rig: &Rig) -> Vec<(String, bool)> {
    let items = rig.harness.query_all_by_role(Role::MenuItem);
    let line = |item: egui_kittest::Node<'_>| {
        let node = item.accesskit_node();
        Some((node.label()?, node.is_disabled()))
    };
    items.filter_map(line).collect()
}

#[test]
fn what_add_ons_have_for_an_export_stands_under_the_presets_on_both_pages() {
    let nas = Contribution { key: Some("Ctrl+E".to_owned()), ..entry(Known::Export, "nas", "NAS") };
    let voices = entry(Known::Export, "voices", "Voices only");
    let voices = Contribution { needs_track: Some(Track::Others), ..voices };
    let send = entry(Known::Share, "send", "Send to Discord");
    let all = [nas, voices, send].map(|own| (own, Content::Nothing));
    let host = Host::with(all.to_vec());
    let (mut rig, _dir) = open("export-added", Mode::Viewer, &host);
    rig.editor().set_presets(&ExportPreset::shipped());
    for page in ["the player", "the trim"] {
        open_list(&mut rig);
        let shown = lines(&rig);
        let own = &shown[ExportPreset::shipped().len()..];
        let line = |words: &str, rests: bool| (words.to_owned(), rests);
        let wanted =
            [line("NAS", false), line("Voices only", true), line("Edit presets\u{2026}", false)];
        assert_eq!(own, wanted, "{page}: the clip has no track of other apps");
        assert!(
            rig.harness.query_by_label("Ctrl+E").is_none(),
            "{page}: that key does nothing here"
        );
        rig.press(Key::Escape);
        rig.harness.run_steps(2);
        rig.press(Key::E);
        rig.harness.run_steps(2);
    }
    open_list(&mut rig);
    rig.harness.get_by_role_and_label(Role::MenuItem, "NAS").click();
    rig.harness.run_steps(2);
    let clip = rig.shell().editor().clip().unwrap().id;
    let clip = About::Clips(vec![ClipId(clip.as_u128())]);
    let is_it = |message: &ToHost| matches!(message, ToHost::Run(whose) if whose.contribution == "nas" && whose.about == clip);
    assert!(host.sent(is_it), "it runs on the clip");
    assert_eq!(exports(&rig), [], "and exports nothing of the app's");
    assert!(lines(&rig).is_empty(), "the pick closes the list");
}

/// One that decides per clip is asked before the list opens, so its lines stand there at once.
#[test]
fn an_add_on_that_decides_per_clip_is_asked_as_the_pointer_comes_to_export() {
    let ways = Contribution { does: Does::Asks, ..entry(Known::Export, "ways", "Ways") };
    let way = |label: &str, action: u32| MenuEntry {
        label: label.to_owned(),
        action: Some(action),
        ..MenuEntry::default()
    };
    let menu = Content::Menu(vec![way("For the big screen", 1), way("For the phone", 2)]);
    let host = Host::with(vec![(ways, menu)]);
    let (mut rig, _dir) = open("export-asked", Mode::Viewer, &host);
    let is_asked = |message: &ToHost| matches!(message, ToHost::Show { contribution, .. } if contribution == "ways");
    assert!(!host.sent(is_asked), "nobody is about to open it");
    rig.harness.get_by_role_and_label(Role::Button, "Export").hover();
    rig.harness.run_steps(2);
    assert!(host.sent(is_asked));
    rig.harness.get_by_role_and_label(Role::Button, "Export").click();
    rig.harness.run_steps(2);
    let shown: Vec<_> = lines(&rig).into_iter().map(|(words, _)| words).collect();
    let own = ["For the big screen", "For the phone", "Edit presets\u{2026}"];
    assert!(shown.ends_with(&own.map(str::to_owned)), "{shown:?}");
    rig.harness.get_by_role_and_label(Role::MenuItem, "For the phone").click();
    rig.harness.run_steps(2);
    assert!(host.sent(|message| matches!(message, ToHost::Act { action: 2, .. })));
}

/// The list open in the Viewer, in Trim and in full screen, saved as `Export-<where>` with
/// `BSP_SHOTS` set; each place opens it at its button.
#[test]
fn the_list_stands_below_its_button_in_each_place() {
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
    if let Some(path) = ui_theme::test_support::shots::save(&rig.harness, name).unwrap() {
        println!("shot {}", path.display());
    }
}
