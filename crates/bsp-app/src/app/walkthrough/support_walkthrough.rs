//! The Settings sidebar's support link: pinned to the sidebar's foot at the smallest window and at
//! 1280 by 900 without covering an item, opened by the pointer and by the keys, shown through a
//! search, and a refused open toasting Copy link (UW-01), and absent from the store build. No
//! browser opens: a test build's `ui_base::platform::open_link` keeps the address. With `BSP_SHOTS`
//! set it writes the sidebar dark and light at 1280 by 900, the link at rest and under the pointer,
//! and the store build's sidebar dark.

use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, Rect, Vec2, vec2};
use egui_kittest::kittest::Queryable;
use ui_base::platform::{opened_links, refuse_links};
use ui_theme::test_support::shots;
use ui_theme::theme::tokens;

use super::{Stage, World};
use crate::app::MINIMUM_WINDOW;
use crate::app::frame::sidebar::{ADDONS, SUPPORT, SUPPORT_URL};
use crate::app::nav::{Page, Section};

const LARGE: Vec2 = vec2(1280.0, 900.0);
const SMALL: Vec2 = vec2(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1]);

/// The app on the settings' Recording page at `size`.
fn start(name: &str, size: Vec2) -> Stage {
    let world = World::new(name);
    world.recorder.serve();
    let mut stage = world.start();
    stage.harness.set_size(size);
    stage.settle();
    stage.open(Page::Settings(Section::Recording));
    stage
}

fn link(stage: &Stage) -> Rect {
    stage.harness.get_by_role_and_label(Role::Link, SUPPORT).rect()
}

/// The link stands on the sidebar's padding at its foot, at the small and the large window, and
/// the last item stands above it, also once a short window scrolls it into view.
#[test]
fn the_support_link_stands_at_the_sidebars_foot_under_every_item() {
    for size in [SMALL, LARGE] {
        let mut stage = start("support-place", size);
        let link = link(&stage);
        let window = stage.harness.ctx.content_rect();
        let pad = tokens::SPACE_M;
        assert_eq!(link.bottom(), window.bottom() - pad, "{size:?}: on the foot's padding");
        assert_eq!((link.left(), link.right()), (pad, tokens::SIDEBAR_WIDTH - pad), "{size:?}");
        stage.harness.get_by_role_and_label(Role::Button, ADDONS).scroll_to_me();
        stage.settle();
        let last = stage.harness.get_by_role_and_label(Role::Button, ADDONS).rect();
        assert!(last.bottom() < link.top(), "{size:?}: {last:?} above the link {link:?}");
        let back = stage.harness.get_by_role_and_label(Role::Button, "Back to clips").rect();
        assert!(back.bottom() < link.top(), "{size:?}: the head above it");
        stage.check_frame();
    }
}

/// A click and Enter on the focused link ask for exactly the support page; a search that finds
/// no section leaves the link standing.
#[test]
fn the_support_link_opens_its_page_by_pointer_and_keys_and_stays_through_a_search() {
    let mut stage = start("support-open", LARGE);
    stage.harness.get_by_role_and_label(Role::Link, SUPPORT).click();
    stage.settle();
    assert_eq!(opened_links(), [SUPPORT_URL]);
    assert_eq!(SUPPORT_URL, "https://buymeacoffee.com/northbyte");
    assert_eq!(stage.page(), Page::Settings(Section::Recording), "the page stays");
    stage.harness.get_by_role_and_label(Role::Button, ADDONS).focus();
    stage.settle();
    stage.harness.key_press(Key::Tab);
    stage.settle();
    stage.harness.key_press(Key::Enter);
    stage.settle();
    assert_eq!(opened_links(), [SUPPORT_URL, SUPPORT_URL], "Tab from the last item, then Enter");
    stage.harness.get_by_label("Search settings").click();
    stage.settle();
    stage.harness.get_by_label("Search settings").type_text("zzzz");
    stage.settle();
    assert!(stage.harness.query_by_label("No section matches").is_some(), "nothing found");
    assert!(stage.harness.query_by_role_and_label(Role::Link, SUPPORT).is_some(), "still there");
}

/// The store build has no link, and the last item stands inside the padding at the foot.
#[test]
fn the_store_build_has_no_support_link() {
    for size in [SMALL, LARGE] {
        let world = World::new("support-store");
        world.recorder.serve();
        let mut parts = world.parts();
        parts.about = super::store_about();
        let mut stage = world.start_with(parts);
        stage.harness.set_size(size);
        stage.settle();
        stage.open(Page::Settings(Section::Recording));
        assert!(stage.harness.query_by_label(SUPPORT).is_none(), "{size:?}: no support link");
        stage.harness.get_by_role_and_label(Role::Button, ADDONS).scroll_to_me();
        stage.settle();
        let last = stage.harness.get_by_role_and_label(Role::Button, ADDONS).rect();
        let foot = stage.harness.ctx.content_rect().bottom() - tokens::SPACE_M;
        assert!(last.bottom() <= foot, "{size:?}: {last:?} inside the padding at {foot}");
        stage.check_frame();
        if size == LARGE {
            shoot(&mut stage, "support-sidebar-1280-store");
        }
    }
}

/// A shell that will not open the browser toasts the failure with Copy link as its way out.
#[test]
fn a_refused_open_toasts_copy_link() {
    let mut stage = start("support-refused", LARGE);
    refuse_links(true);
    stage.harness.get_by_role_and_label(Role::Link, SUPPORT).click();
    stage.settle();
    refuse_links(false);
    assert!(opened_links().is_empty(), "nothing opened");
    let toasts = &stage.harness.state().toasts;
    let toast = toasts.standing().last().expect("a toast");
    assert!(toast.text().starts_with("The browser did not open"), "{}", toast.text());
    let ways: Vec<&str> =
        toast.actions().iter().map(ui_theme::toasts::ToastAction::label).collect();
    assert_eq!(ways, ["Copy link"]);
    assert!(stage.harness.query_by_role_and_label(Role::Button, "Copy link").is_some(), "drawn");
}

/// The sidebar with the link dark and light at 1280 by 900, at rest and under the pointer
/// (module doc); without `BSP_SHOTS` only the drawing runs.
#[test]
fn the_support_link_renders_in_both_palettes() {
    for (theme, look) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let mut stage = start(&format!("support-shots-{look}"), LARGE);
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.settle();
        shoot(&mut stage, &format!("support-sidebar-1280-{look}"));
        let at = link(&stage).center();
        stage.move_to(at);
        stage.settle();
        shoot(&mut stage, &format!("support-sidebar-1280-{look}-hover"));
    }
}

fn shoot(stage: &mut Stage, name: &str) {
    stage.harness.run();
    if let Some(path) = shots::save(&mut stage.harness, name).unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
}
