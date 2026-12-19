//! The About page in the app: its place last among the sidebar's sections, and offscreen shots with
//! `BSP_SHOTS` set (`ui_theme::test_support::shots`) in the dark and the light palette, at 1440 by
//! 900 and at the smallest window (`MINIMUM_WINDOW`), of the page, the licences dialog's list,
//! search, empty search, a package's licence and the app's own licence, and the activity log that
//! its Activity row opens. The build is a shipped one's (`Built 20 November 2026`); the licence and
//! the notices are the files the app embeds.

use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, Rect, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::{Stage, World};
use crate::app::MINIMUM_WINDOW;
use crate::app::nav::{Page, Section};
use crate::app::parts::{LICENCE, NOTICES};

const LARGE: Vec2 = vec2(1440.0, 900.0);
const SMALL: Vec2 = vec2(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1]);

/// The app on About with a shipped build, at `size`.
fn start(name: &str, size: Vec2) -> Stage {
    let world = World::new(name);
    world.recorder.serve();
    let mut parts = world.parts();
    let build = ui_settings::Build::new("0.3.0", Some("a3f91c2e0"), Some("2026-11-20"));
    parts.about = ui_settings::About::new(build, LICENCE, NOTICES);
    let mut stage = world.start_with(parts);
    stage.harness.set_size(size);
    stage.settle();
    stage.open(Page::Settings(Section::About));
    stage.settle();
    stage
}

fn shoot(stage: &mut Stage, name: &str) {
    stage.harness.run();
    if let Some(path) = shots::save(&mut stage.harness, name).unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
}

fn rect(stage: &Stage, role: Role, label: &str) -> Rect {
    stage.harness.get_by_role_and_label(role, label).rect()
}

/// Scrolls the node into view, as a reader would in the small window, and clicks it.
fn click(stage: &mut Stage, role: Role, label: &str) {
    stage.harness.get_by_role_and_label(role, label).scroll_to_me();
    stage.settle();
    stage.harness.get_by_role_and_label(role, label).click();
    stage.settle();
}

/// The button whose name starts with `start`: a package's row in the list.
fn click_starting(stage: &mut Stage, start: &str) {
    let node = stage
        .harness
        .query_all_by_role(Role::Button)
        .find(|node| node.accesskit_node().label().is_some_and(|label| label.starts_with(start)));
    node.unwrap_or_else(|| panic!("a row named {start}…")).click();
    stage.settle();
}

/// The dialog's search: the lowest text field, under the sidebar's.
fn type_in_dialog(stage: &mut Stage, words: &str) {
    let field = stage
        .harness
        .query_all_by_role(Role::TextInput)
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("the dialog's search");
    field.type_text(words);
    stage.settle();
}

fn is_open(stage: &Stage, title: &str) -> bool {
    stage.harness.query_by_role_and_label(Role::Heading, title).is_some()
}

/// About is the last section, under General and above the add-ons' items; General keeps no
/// About card.
#[test]
fn about_is_the_last_section_of_the_sidebar() {
    let mut stage = start("about-sidebar", LARGE);
    assert_eq!(stage.page(), Page::Settings(Section::About));
    let general = rect(&stage, Role::Button, "General");
    let about = rect(&stage, Role::Button, "About");
    let addons = rect(&stage, Role::Button, "Add-ons");
    assert!(about.top() > general.bottom() && about.bottom() < addons.top(), "{about:?}");
    for section in Section::ALL.into_iter().filter(|section| *section != Section::About) {
        let item = rect(&stage, Role::Button, section.label());
        assert!(item.top() < about.top(), "{section:?} above About");
    }
    stage.open(Page::Settings(Section::General));
    stage.settle();
    assert!(stage.harness.query_by_role_and_label(Role::Button, "Open the log files").is_none());
}

/// The page and every dialog state, dark and light, large and small (module doc).
#[test]
fn the_about_page_and_its_dialogs_render_in_both_palettes_and_sizes() {
    for (size, at) in [(LARGE, "large"), (SMALL, "small")] {
        for theme in [Theme::Dark, Theme::Light] {
            let look = if theme == Theme::Dark { "dark" } else { "light" };
            let name = |what: &str| format!("about-{what}-{at}-{look}");
            let mut stage = start(&format!("about-shots-{at}-{look}"), size);
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            stage.settle();
            let version = rect(&stage, Role::Label, "Backspin 0.3.0");
            let copy = rect(&stage, Role::Button, "Copy version");
            let window = stage.harness.ctx.content_rect();
            assert!(window.contains_rect(version) && window.contains_rect(copy), "{at}: in view");
            assert!(!version.intersects(copy), "{at}: Copy version beside or under the words");
            shoot(&mut stage, &name("page"));
            click(&mut stage, Role::Button, "Open the third-party licences");
            assert!(is_open(&stage, "Third-party licences"));
            shoot(&mut stage, &name("licences"));
            type_in_dialog(&mut stage, "symph");
            shoot(&mut stage, &name("licences-search"));
            click_starting(&mut stage, "symphonia-core,");
            assert!(
                stage
                    .harness
                    .query_by_role_and_label(Role::Button, "Back to the licences")
                    .is_some()
            );
            shoot(&mut stage, &name("licence"));
            stage.harness.key_press(Key::Escape);
            stage.settle();
            type_in_dialog(&mut stage, "zzz");
            shoot(&mut stage, &name("licences-empty"));
            stage.harness.key_press(Key::Escape);
            stage.settle();
            assert!(!is_open(&stage, "Third-party licences"), "Escape closes the list");
            click(&mut stage, Role::Button, "View the licence of Backspin");
            assert!(is_open(&stage, "Backspin"));
            shoot(&mut stage, &name("own-licence"));
            stage.harness.key_press(Key::Escape);
            stage.settle();
            click(&mut stage, Role::Button, "Open the activity log");
            assert!(is_open(&stage, "Activity"));
            shoot(&mut stage, &name("activity"));
            click(&mut stage, Role::Button, "Close the activity log");
            assert!(!is_open(&stage, "Activity"));
        }
    }
}
