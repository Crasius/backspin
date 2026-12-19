//! The Games page's note under its gallery: below the last tile at the smallest window and at 1280
//! by 900, never above or between the games, inside the window once scrolled to; its link "Leave a
//! tip" a link to assistive technology, opened by the pointer and by Tab then Enter with exactly
//! the sidebar's support page, the page staying on Games. No browser opens: a test build's
//! `ui_base::platform::open_link` keeps the address. The store build has no note. With `BSP_SHOTS`
//! set it writes the page scrolled to the note dark and light at both sizes.

use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, Rect, Vec2, vec2};
use egui_kittest::kittest::Queryable;
use ui_base::platform::opened_links;
use ui_theme::test_support::shots;
use ui_theme::theme::tokens;

use super::{Stage, World};
use crate::app::MINIMUM_WINDOW;
use crate::app::frame::sidebar::{SUPPORT, SUPPORT_URL};
use crate::app::nav::{Page, Section};

const LARGE: Vec2 = vec2(1280.0, 900.0);
const SMALL: Vec2 = vec2(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1]);
/// The note's words, word for word.
const NOTE: &str = "Missing a game, a language or your screen setup? If you like Backspin, \
    leave a tip with a note and I'll see if it fits into one of the next updates.";
const LINK: &str = "Leave a tip";
const ADD: &str = "Add a game";

/// The app on the settings' Games page at `size`, scrolled to the note.
fn start(name: &str, size: Vec2) -> Stage {
    let world = World::new(name);
    world.recorder.serve();
    let mut stage = world.start();
    stage.harness.set_size(size);
    stage.settle();
    stage.open(Page::Settings(Section::Games));
    stage.harness.get_by_role_and_label(Role::Link, LINK).scroll_to_me();
    stage.settle();
    stage
}

fn rect(stage: &Stage, role: Role, label: &str) -> Rect {
    stage.harness.get_by_role_and_label(role, label).rect()
}

/// The note and its link stand below every tile and button of the page, the last tile "Add a
/// game" right above them, and both are painted inside the window.
#[test]
fn the_note_stands_below_the_last_game_at_both_sizes() {
    for size in [SMALL, LARGE] {
        let mut stage = start("tip-place", size);
        let note = rect(&stage, Role::Label, NOTE);
        let link = rect(&stage, Role::Link, LINK);
        let add = rect(&stage, Role::Button, ADD);
        assert!(add.bottom() < note.top(), "{size:?}: {add:?} above the note {note:?}");
        assert!(link.top() >= note.top(), "{size:?}: the link after the sentence");
        let section = stage.harness.query_all_by_role(Role::Button).map(|button| button.rect());
        for at in section.filter(|at| at.left() >= tokens::SIDEBAR_WIDTH) {
            assert!(at.bottom() <= note.top(), "{size:?}: a button at {at:?} below the note");
        }
        let window = stage.harness.ctx.content_rect();
        assert!(window.contains_rect(note), "{size:?}: {note:?} inside {window:?}");
        assert!(window.contains_rect(link), "{size:?}: {link:?} inside {window:?}");
        // No word of it cut and nothing laid over it (UT-02's frame check).
        stage.check_frame();
    }
}

/// A click and Enter on the link reached by Tab from "Add a game" ask for exactly the support
/// page; the page stays on Games and the sidebar's own link is unchanged.
#[test]
fn leave_a_tip_opens_the_support_page_by_pointer_and_keys() {
    let mut stage = start("tip-open", LARGE);
    stage.harness.get_by_role_and_label(Role::Link, LINK).click();
    stage.settle();
    assert_eq!(opened_links(), [SUPPORT_URL]);
    assert_eq!(stage.page(), Page::Settings(Section::Games), "the page stays");
    stage.harness.get_by_role_and_label(Role::Button, ADD).focus();
    stage.settle();
    stage.harness.key_press(Key::Tab);
    stage.settle();
    stage.harness.key_press(Key::Enter);
    stage.settle();
    assert_eq!(opened_links(), [SUPPORT_URL, SUPPORT_URL], "Tab from Add a game, then Enter");
    assert_eq!(stage.page(), Page::Settings(Section::Games), "still Games");
    assert!(stage.harness.query_by_role_and_label(Role::Heading, ADD).is_none(), "no dialog");
    assert!(stage.harness.query_by_role_and_label(Role::Link, SUPPORT).is_some(), "the sidebar's");
    stage.audit("the Games page's note");
}

/// The store build shows neither the note nor its link; "Add a game" ends the page.
#[test]
fn the_store_build_has_no_note() {
    let world = World::new("tip-store");
    world.recorder.serve();
    let mut parts = world.parts();
    parts.about = super::store_about();
    let mut stage = world.start_with(parts);
    stage.harness.set_size(LARGE);
    stage.settle();
    stage.open(Page::Settings(Section::Games));
    assert!(stage.harness.query_by_role_and_label(Role::Button, ADD).is_some(), "the gallery");
    assert!(stage.harness.query_by_label(NOTE).is_none(), "no note");
    assert!(stage.harness.query_by_label(LINK).is_none(), "no tip link");
    stage.check_frame();
}

/// The page scrolled to the note dark and light at both sizes (module doc); without `BSP_SHOTS`
/// only the drawing runs.
#[test]
fn the_note_renders_in_both_palettes() {
    for (size, at) in [(SMALL, "720"), (LARGE, "1280")] {
        for (theme, look) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            let mut stage = start(&format!("tip-shots-{at}-{look}"), size);
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            stage.settle();
            shoot(&mut stage, &format!("games-tip-{at}-{look}"));
            let link = rect(&stage, Role::Link, LINK).center();
            stage.move_to(link);
            stage.settle();
            shoot(&mut stage, &format!("games-tip-{at}-{look}-hover"));
        }
    }
}

fn shoot(stage: &mut Stage, name: &str) {
    stage.harness.run();
    if let Some(path) = shots::save(&mut stage.harness, name).unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
}
