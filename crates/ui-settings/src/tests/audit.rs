//! The pages' layout and access checks: the clip audit with defaults and with long values on every
//! page and a game's page, each group scrolled into view in turn (UT-02), a visible label for
//! every field, keyboard reach with a visible focus (UT-03), idle frames, the groups `open` brings
//! into view, and each page keeping its own scroll.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use bsp_model::settings::{HotkeyAction, Settings};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::clip_audit::{self, MINIMUM_WINDOW, WINDOWS, Window};
use ui_theme::test_support::{clip_check, repaint_sources};
use ui_widgets::focus;

use super::Settle as _;
use super::{
    Scratch, State, build, draw, feed_long_data, harness, long_settings, open, rect_of, settle,
    show_page,
};
use crate::logic::hotkeys;
use crate::ui::table;
use crate::{Page, Section};

const WINDOW: Vec2 = vec2(1280.0, 800.0);

fn long_harness(scratch: &Scratch, size: Vec2) -> Harness<'static, State> {
    let mut harness = harness(scratch, long_settings(scratch), size);
    feed_long_data(harness.state_mut().page_mut());
    harness.run_settled();
    harness
}

/// What a check walks: each page, and Counter-Strike 2's page on Games.
fn views() -> Vec<(Page, bool)> {
    let mut views: Vec<(Page, bool)> = Page::ALL.into_iter().map(|page| (page, false)).collect();
    views.push((Page::Games, true));
    views
}

/// Shows `view`: a page, or CS2's page on Games, with the games' pictures loaded (the built-in
/// art takes a decode on a worker, whose end repaints).
fn show_view(harness: &mut Harness<'_, State>, (which, game): (Page, bool)) {
    show_page(harness, which);
    if game {
        harness.state_mut().page_mut().view.game = Some(bsp_model::game::GameId::new("cs2"));
        harness.run_settled();
    }
}

/// The audit's findings at every one of `windows`: each view, then each of its group titles
/// scrolled into view in turn.
fn audit(harness: &mut Harness<'_, State>, data: &str, windows: &[Window]) -> Vec<String> {
    let mut findings = Vec::new();
    for window in windows {
        clip_audit::resize(harness, *window);
        let (size, density) = (window.size, window.pixels_per_point);
        let at = |what: &str| format!("{what} ({data}) at {:.0}x{:.0} @{density}x", size.x, size.y);
        for view in views() {
            show_view(harness, view);
            let what = format!("{view:?}");
            let found = inspect(harness);
            findings.extend(found.into_iter().map(|finding| format!("{}: {finding}", at(&what))));
            let titles: Vec<&str> = table::GROUPS
                .iter()
                .filter(|group| group.page == view.0 && group.per_game == view.1)
                .map(|group| group.title.get())
                .collect();
            for title in titles {
                if let Some(node) = harness.query_all_by_role_and_label(Role::Label, title).next() {
                    node.scroll_to_me();
                }
                harness.run_settled();
                let what = format!("{view:?} at {title}");
                let found = inspect(harness);
                findings
                    .extend(found.into_iter().map(|finding| format!("{}: {finding}", at(&what))));
            }
        }
    }
    findings
}

/// The clips and the cut texts without a tooltip in the frame shown.
fn inspect(harness: &mut Harness<'_, State>) -> Vec<String> {
    clip_check::inspect_with_elisions(harness)
}

/// The audit's findings on every page with defaults and with long values, at every window.
pub(super) fn sections() -> Vec<String> {
    // Each pair exercises one width at both densities. Run independent windows
    // side by side, keeping the complete sequence of pages and scrolls in each.
    std::thread::scope(|scope| {
        let pairs: Vec<_> = WINDOWS
            .chunks(2)
            .map(|pair| {
                scope.spawn(move || {
                    let scratch = Scratch::new("audit-long");
                    let mut long = long_harness(&scratch, WINDOW);
                    audit(&mut long, "long values", pair)
                })
            })
            .collect();
        let scratch = Scratch::new("audit-defaults");
        let mut plain = harness(&scratch, Settings::default(), WINDOW);
        let mut found = audit(&mut plain, "defaults", &[WINDOWS[0], WINDOWS[2], WINDOWS[4]]);
        for pair in pairs {
            found.extend(pair.join().unwrap());
        }
        found
    })
}

#[test]
fn every_section_fits_with_defaults_and_long_values() {
    let findings = sections();
    assert!(findings.is_empty(), "{findings:#?}");
}

fn is_field(role: Role) -> bool {
    matches!(role, Role::Switch | Role::Slider | Role::TextInput | Role::ComboBox)
}

#[test]
fn every_field_has_a_visible_label() {
    labels();
}

/// Every field on every page is named by a label the user sees.
pub(super) fn labels() {
    let scratch = Scratch::new("labels");
    let mut harness = long_harness(&scratch, WINDOW);
    let mut unlabelled = Vec::new();
    let mut fields = 0;
    let captures = HotkeyAction::ALL.map(hotkeys::name);
    for view in views() {
        show_view(&mut harness, view);
        for node in harness.query_all_by(|node| {
            is_field(node.role())
                || node.role() == Role::Button
                    && node.label().is_some_and(|label| captures.contains(&label.as_str()))
        }) {
            fields += 1;
            let labels: Vec<String> = node
                .accesskit_node()
                .labelled_by()
                .filter(|label| label.role() == Role::Label)
                .filter_map(|label| label.value())
                .filter(|text| !text.trim().is_empty())
                .collect();
            if labels.is_empty() {
                let node = node.accesskit_node();
                unlabelled.push(format!("{view:?}: {:?} {:?}", node.role(), node.label()));
            }
        }
    }
    assert!(fields > 60, "the pages' fields are in the tree: {fields}");
    assert!(unlabelled.is_empty(), "fields without a visible label: {unlabelled:#?}");
}

fn is_control(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::Link
            | Role::Switch
            | Role::Slider
            | Role::RadioButton
            | Role::ComboBox
            | Role::TextInput
    )
}

#[test]
fn the_keyboard_reaches_every_control_with_a_visible_focus() {
    keyboard();
}

/// Tab reaches every control on every page, with a ring.
pub(super) fn keyboard() {
    let scratch = Scratch::new("keyboard");
    let mut harness = long_harness(&scratch, WINDOW);
    for view in views() {
        show_view(&mut harness, view);
        let (missed, ringless) = tab_through(&mut harness);
        assert!(missed.is_empty(), "{view:?}: Tab never reaches: {missed:#?}");
        assert!(ringless.is_empty(), "{view:?}: focused without a ring: {ringless:?}");
    }
}

/// A control Tab should reach: an unchosen part of a segmented choice is reached by the arrows
/// from the chosen one instead (ui-widgets' `segmented`, one tab stop per pill). A part's choice
/// is its checked state, as egui gives a radio button's.
fn is_tab_stop(node: &egui_kittest::kittest::AccessKitNode<'_>) -> bool {
    is_control(node.role())
        && !node.is_disabled()
        && !(node.role() == Role::RadioButton && node.toggled() != Some(Toggled::True))
}

/// Tabs through the page shown: the controls Tab never reached, and the focused ones without a
/// ring, by role, name and place.
pub(super) fn tab_through(harness: &mut Harness<'_, State>) -> (Vec<String>, Vec<String>) {
    let mut reached = BTreeSet::new();
    let mut is_lost = false;
    let mut ringless = Vec::new();
    // Once round: until Tab is back at a control it reached before. A control below the window's
    // edge may stand in the tree only once the page has scrolled to it, so none is counted before.
    loop {
        harness.key_press(Key::Tab);
        // egui moves the focus at the end of the Tab's frame; the next frame scrolls to it, the
        // one after shows it with its ring. Past the last control, Tab wraps to the first one a
        // frame later, so the page runs until it settles, with the jobs its frames start.
        harness.run_settled();
        let Some(id) = harness.ctx.memory(egui::Memory::focused) else {
            // Between the last control and the first the focus is nowhere, for one Tab.
            if std::mem::replace(&mut is_lost, true) {
                break;
            }
            continue;
        };
        is_lost = false;
        if !reached.insert(id.accesskit_id()) {
            break;
        }
        let is_text = egui::TextEdit::load_state(&harness.ctx, id).is_some();
        if !is_text && focus::drawn_ring(&harness.ctx) != Some(id) {
            let node = harness.query_all_by(|node| node.locate().0 == id.accesskit_id()).next();
            ringless.push(node.map_or_else(
                || format!("{id:?}"),
                |node| {
                    let inner = node.accesskit_node();
                    format!("{:?} {:?} at {:?}", inner.role(), inner.label(), node.rect())
                },
            ));
        }
    }
    let missed = harness
        .query_all_by(is_tab_stop)
        .filter(|node| !reached.contains(&node.accesskit_node().locate().0))
        .map(|node| {
            format!("{:?} {:?}", node.accesskit_node().role(), node.accesskit_node().label())
        })
        .collect();
    (missed, ringless)
}

#[test]
fn idle_frames_request_no_repaint() {
    let scratch = Scratch::new("idle");
    let mut harness = long_harness(&scratch, WINDOW);
    settle(&mut harness);
    harness.step();
    let sources = repaint_sources(&harness.ctx);
    assert!(sources.is_empty(), "an idle frame asked for more: {sources:?}");
}

#[test]
fn a_section_opens_its_page_with_its_group_in_view() {
    let scratch = Scratch::new("anchors");
    let mut harness = long_harness(&scratch, vec2(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1]));
    let window = harness.ctx.content_rect();
    for section in Section::ALL.into_iter().rev() {
        open(&mut harness, section);
        assert_eq!(harness.state().which, section.page(), "{section:?}");
        // Games opens at its tiles under the page's title, the others at their group's title.
        let (role, mark) = match table::GROUPS.iter().find(|group| group.section == Some(section)) {
            Some(group) => (Role::Label, group.title.get()),
            None => (Role::Heading, "Games"),
        };
        let rect = rect_of(&harness, role, mark);
        assert!(window.contains_rect(rect), "{section:?}: {mark} at {rect:?}");
    }
}

/// A row that measured its controls has egui discard the pass and lay the page out again; a target
/// spent in the discarded pass scrolled to a layout the kept pass moved.
#[test]
fn a_target_holds_through_a_pass_egui_discards() {
    let scratch = Scratch::new("anchor-discard");
    let discard = Rc::new(Cell::new(false));
    let targets = Rc::new(RefCell::new(Vec::new()));
    let (armed, seen) = (Rc::clone(&discard), Rc::clone(&targets));
    let frame = move |ui: &mut egui::Ui, state: &mut State| {
        if armed.take() {
            ui.ctx().request_discard("the test discards the pass");
        }
        draw(ui, state);
        seen.borrow_mut().push(state.page().view.target);
    };
    let mut harness = build(Harness::builder(), &scratch, Settings::default(), WINDOW, frame);
    harness.run_settled();
    let which = harness.state_mut().page_mut().open(Section::Activity);
    harness.state_mut().which = which;
    targets.borrow_mut().clear();
    discard.set(true);
    harness.step();
    let passes = targets.borrow().clone();
    assert_eq!(passes, [Some(Section::Activity), None], "the kept pass spends the target");
}

#[test]
fn each_page_keeps_its_own_scroll() {
    let scratch = Scratch::new("page-scroll");
    let mut harness = long_harness(&scratch, vec2(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1]));
    let top = rect_of(&harness, Role::Heading, "Recording").top();
    harness.get_by_role_and_label(Role::Label, "Capture").scroll_to_me();
    harness.run_settled();
    let capture = rect_of(&harness, Role::Label, "Capture");
    show_page(&mut harness, Page::Audio);
    let audio = rect_of(&harness, Role::Heading, "Audio");
    assert!((audio.top() - top).abs() < 1.0, "Audio starts at its top: {audio:?}");
    show_page(&mut harness, Page::Recording);
    let back = rect_of(&harness, Role::Label, "Capture");
    assert!((back.top() - capture.top()).abs() < 1.0, "Recording kept its scroll: {back:?}");
}
