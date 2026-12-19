//! Moving between the library and Settings: the library head's gear, the sidebar's sections and
//! "Back to clips", Ctrl+1 and Ctrl+, open a page; Alt+Left and Alt+Right and the mouse's back and
//! forward buttons walk the same history (UI-09). Every page comes back where the user left it, the
//! caption buttons stay the same on every page, and no gesture takes the keyboard focus anywhere.
//! The empty frame renders at 1440 by 900 for the shots.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Rect, pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;
use ui_theme::theme::tokens;

use super::{Stage, WINDOW, World, clips};
use crate::app::nav::{Page, Section};

fn is_active(stage: &Stage, section: Section) -> bool {
    let item = stage.harness.get_by_role_and_label(Role::Button, section.label());
    item.accesskit_node().is_selected() == Some(true)
}

/// The rect of a settings group's title.
fn group(stage: &Stage, title: &str) -> Rect {
    stage.harness.get_by_role_and_label(Role::Label, title).rect()
}

#[test]
fn the_gear_the_sidebar_and_every_gesture_walk_the_same_history_and_each_page_keeps_its_scroll() {
    let world = World::new("navigation");
    world.write_clips(&clips::rounds(1..=40));
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    assert_eq!(stage.page(), Page::Library, "the library is home");
    let strip = stage.caption_buttons();
    assert_eq!(strip.len(), 3, "the caption buttons");
    let head = tokens::HEADER_HEIGHT - 1.0;
    let is_at_top = |rect: &Rect| rect.top().abs() < 0.01 && (rect.height() - head).abs() < 0.01;
    assert!(strip.iter().all(is_at_top), "{strip:?}");
    for _ in 0..3 {
        stage.harness.get_by_label_contains("Round 5,").scroll_down();
        stage.harness.run();
    }
    stage.settle();
    let library = stage.cards();
    stage.open(Page::Settings(Section::Games));
    assert_eq!(stage.page(), Page::Settings(Section::Games), "the gear and the sidebar");
    assert!(is_active(&stage, Section::Games) && !is_active(&stage, Section::Recording));
    assert_eq!(stage.caption_buttons(), strip, "the caption buttons are the same on every page");
    stage.check_frame();
    stage.open(Page::Settings(Section::Recording));
    for _ in 0..3 {
        stage.harness.get_by_role_and_label(Role::Label, "Capture").scroll_down();
        stage.harness.run();
    }
    stage.settle();
    let capture = group(&stage, "Capture");
    stage.open(Page::Library);
    assert_eq!(stage.cards(), library, "the library comes back where it was left");
    stage.harness.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    stage.settle();
    assert_eq!(stage.page(), Page::Settings(Section::Recording), "Alt+Left");
    assert_eq!(group(&stage, "Capture"), capture, "Recording comes back where it was left");
    let (games, recording) = (Page::Settings(Section::Games), Page::Settings(Section::Recording));
    let moves = [
        ("Alt+Left", Gesture::Keys(Modifiers::ALT, Key::ArrowLeft), games),
        ("Alt+Right", Gesture::Keys(Modifiers::ALT, Key::ArrowRight), recording),
        ("mouse back", Gesture::Mouse(PointerButton::Extra1), games),
        ("mouse forward", Gesture::Mouse(PointerButton::Extra2), recording),
        ("Ctrl+1", Gesture::Keys(Modifiers::COMMAND, Key::Num1), Page::Library),
        ("Ctrl+,", Gesture::Keys(Modifiers::COMMAND, Key::Comma), recording),
    ];
    for (name, gesture, expected) in moves {
        let focused = stage.focus();
        gesture.make(&mut stage);
        stage.settle();
        assert_eq!(stage.page(), expected, "{name}");
        assert_eq!(stage.focus(), focused, "{name} moves no keyboard focus");
    }
    stage.harness.key_press_modifiers(Modifiers::ALT, Key::ArrowRight);
    stage.settle();
    assert_eq!(stage.page(), recording, "nothing lies ahead of the newest entry");
    stage.audit("Recording after the walk through the history");
    stage.open(Page::Library);
    assert_eq!(stage.cards(), library, "still where it was left");
    stage.audit("the library after the walk through the history");
}

#[test]
fn the_sidebar_search_keeps_the_sections_that_match() {
    let world = World::new("navigation-search");
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage.open(Page::Settings(Section::Recording));
    stage.harness.get_by_label("Search settings").click();
    stage.harness.run();
    stage.harness.get_by_label("Search settings").type_text("mic");
    stage.settle();
    let shown: Vec<Section> = Section::ALL
        .into_iter()
        .filter(|section| {
            stage.harness.query_by_role_and_label(Role::Button, section.label()).is_some()
        })
        .collect();
    assert_eq!(shown, [Section::Audio], "the microphone lives in Audio");
    stage.harness.get_by_role_and_label(Role::Button, "Audio").click();
    stage.settle();
    assert_eq!(stage.page(), Page::Settings(Section::Audio));
    stage.check_frame();
}

fn bookmark_field(stage: &Stage) -> egui_kittest::Node<'_> {
    stage.harness.get_by_role_and_label(Role::Button, "Bookmark")
}

#[test]
fn a_listening_hotkey_field_takes_the_mouse_buttons_and_keys_the_app_would_use() {
    let world = World::new("navigation-capture");
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage.open(Page::Settings(Section::Keys));
    let keys = Page::Settings(Section::Keys);
    let cases = [
        ("Mouse\u{a0}4", Gesture::Mouse(PointerButton::Extra1)),
        ("Mouse\u{a0}5", Gesture::Mouse(PointerButton::Extra2)),
        ("Alt + Left", Gesture::Keys(Modifiers::ALT, Key::ArrowLeft)),
        ("Ctrl + 1", Gesture::Keys(Modifiers::CTRL, Key::Num1)),
    ];
    for (label, gesture) in cases {
        bookmark_field(&stage).scroll_to_me();
        stage.harness.run();
        bookmark_field(&stage).click();
        stage.settle();
        gesture.make(&mut stage);
        stage.settle();
        assert_eq!(stage.page(), keys, "{label} stays on the page while it listens");
        assert_eq!(bookmark_field(&stage).value().as_deref(), Some(label), "{label} is bound");
    }
    Gesture::Mouse(PointerButton::Extra1).make(&mut stage);
    stage.settle();
    let recording = Page::Settings(Section::Recording);
    assert_eq!(stage.page(), recording, "Mouse 4 goes back once nothing listens");
}

/// The library's and Settings' heads are the window's title bar: their controls take the pointer,
/// their free space drags the window, and their right ends stand the head's gap before the caption
/// buttons.
#[test]
fn the_page_head_is_the_title_bar_on_the_library_and_in_settings() {
    let world = World::new("navigation-title-bar");
    world.write_clips(&clips::rounds(1..=3));
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let buttons = stage.caption_buttons();
    let gear = stage.harness.get_by_role_and_label(Role::Button, "Settings").rect();
    let gap = buttons[0].left() - gear.right();
    assert!((gap - tokens::HEAD_GAP).abs() <= 0.5, "the gear ends the head's gap before: {gap}");
    let before = pos2(buttons[0].left() - 5.0, 28.0);
    stage.check_title_bar(&[pos2(10.0, 28.0), before]);
    stage.open(Page::Settings(Section::Games));
    // The gallery's head holds its title alone; a game page's head holds controls up to its right
    // end, and they end the head's gap before the caption buttons.
    assert!(stage.harness.query_by_label("Auto clips in every game").is_none(), "no switch");
    stage.harness.get_by_label_contains("THE FINALS,").click();
    stage.settle();
    let reset = stage.harness.get_by_role_and_label(Role::Button, "Reset to defaults").rect();
    assert!(reset.right() <= buttons[0].left() - tokens::HEAD_GAP + 0.5, "{reset:?}");
    let free = [pos2(tokens::SIDEBAR_WIDTH + 20.0, 10.0), before];
    stage.check_title_bar(&free);
}

/// The empty library and Settings at 1440 by 900, their heads the window's title bar, written only
/// with `BSP_SHOTS` set (`ui_theme::test_support::shots`).
#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_empty_frame_renders_at_the_boards_size() {
    let world = World::new("navigation-shot");
    world.recorder.serve();
    let mut stage = world.start();
    stage.harness.set_size(egui::vec2(1440.0, 900.0));
    stage.settle();
    if let Some(path) = shots::save(&mut stage.harness, "frame-library-empty").unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
    stage.open(Page::Settings(Section::Recording));
    if let Some(path) = shots::save(&mut stage.harness, "frame-settings").unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
}

enum Gesture {
    Keys(Modifiers, Key),
    /// Mouse button 4 or 5, pressed over the window's foot.
    Mouse(PointerButton),
}

impl Gesture {
    fn make(&self, stage: &mut Stage) {
        match *self {
            Self::Keys(modifiers, key) => stage.harness.key_press_modifiers(modifiers, key),
            Self::Mouse(button) => {
                let pos = pos2(WINDOW.x / 2.0, WINDOW.y - tokens::SPACE_XS);
                stage.harness.hover_at(pos);
                for pressed in [true, false] {
                    let modifiers = Modifiers::NONE;
                    stage.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
                }
            }
        }
    }
}
