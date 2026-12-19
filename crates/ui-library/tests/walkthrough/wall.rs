//! The wall's parts beyond its grid: the date rail with its bubble and Back to today while the wall
//! is taller than its view, the blurred stand-in of a picture too small to show sharp, the hover
//! overlay's switch, and the details panel: the wall's reflow beside it, its name, tags with
//! suggestions, favourite switch, Previous and Next, Up and Down, and its close.

use std::path::Path;
use std::sync::Arc;

use bsp_media::RgbaImage;
use bsp_model::settings::HoverPreview;
use bsp_store::library::picture::Moment;
use egui::accesskit::Role;
use egui::{Key, MouseWheelUnit, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::ui::PAGE_PADDING;
use ui_library::ui::layout::GAP;

use crate::grid::plain;
use crate::support::{self, App, Scratch, WINDOW, cards, drawn, rows, settle, shown, wheel};

fn first_shown(harness: &Harness<'_, App>) -> u128 {
    cards(harness)[0].0.as_u128()
}

#[test]
fn a_tall_wall_gets_the_date_rail_and_back_to_today_returns_to_the_top() {
    let scratch = Scratch::new("rail");
    let paths = scratch.paths();
    // A clip every two hours over five days: far taller than the window, full first rows.
    support::write_wall(&paths, 60, 120);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    assert!(harness.state().library.has_rail(), "the rail stands");
    let rail = harness.get_by_role_and_label(Role::ScrollBar, "Jump to a date").rect();
    // 72 wide and its 1 px border over the wall's padding (the line at 1367).
    assert!((rail.width() - 73.0).abs() < 0.5 && (rail.right() - WINDOW.x).abs() < 0.5, "{rail:?}");
    let tile = rows(&cards(&harness))[0][0];
    let last = *rows(&cards(&harness))[0].last().unwrap();
    assert!((tile.left() - PAGE_PADDING).abs() < 0.5, "the wall starts 20 in");
    let beside = rail.left() + 1.0 - PAGE_PADDING;
    assert!((beside - last.right()).abs() < 0.5, "and ends 20 before the rail");
    assert!(harness.query_by_label("Back to today").is_none(), "at the top");
    // A click low on the rail scrolls the wall far down.
    harness.get_by_role_and_label(Role::ScrollBar, "Jump to a date").hover();
    harness.run();
    crate::states::click_at(&mut harness, rail.center_bottom() - vec2(0.0, 40.0));
    settle(&mut harness);
    assert!(first_shown(&harness) > 30, "scrolled far down: {}", first_shown(&harness));
    harness.get_by_role_and_label(Role::Button, "Back to today").click();
    settle(&mut harness);
    assert_eq!(first_shown(&harness), 1, "Back to today scrolls to the top");
    assert!(harness.query_by_label("Back to today").is_none());
}

/// Regression: the thumb stood still at a day's mark and jumped to the next one; it glides with the
/// view now, so its way between two marks is the share of the view's way between their days.
#[test]
fn the_rail_thumb_glides_with_the_view_between_the_marks() {
    let scratch = Scratch::new("rail-glide");
    let paths = scratch.paths();
    // A clip every two hours over five days: two rows today, far more below.
    support::write_wall(&paths, 60, 120);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    let rail = |harness: &Harness<'_, App>| harness.state().library.rail_drawn().cloned();
    let mut tops = vec![rail(&harness).expect("the rail stands").thumb.top()];
    harness.hover_at(pos2(PAGE_PADDING / 2.0, 450.0));
    for _ in 0..3 {
        wheel(&mut harness, MouseWheelUnit::Point, 40.0);
        tops.push(rail(&harness).expect("the rail stands").thumb.top());
    }
    let steps: Vec<f32> = tops.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(
        steps.iter().all(|step| *step > 0.0 && (step - steps[0]).abs() < 0.05),
        "every 40 points moves the thumb the same way, within today too: {steps:?}"
    );
    let drawn = rail(&harness).expect("the rail stands");
    let (today, next) = (drawn.marks[0].1, drawn.marks[1].1);
    assert_eq!(drawn.lit, Some(today), "today's mark stays lit");
    assert!(
        today.center().y < drawn.thumb.center().y && drawn.thumb.center().y < next.center().y,
        "{:?} between {today:?} and {next:?}",
        drawn.thumb
    );
}

/// The wall scrolls past its end until its last row stands in the view's top third, and the rail
/// does not know about that room: a jump to its bottom stops where the last row meets the window's
/// bottom, and the wheel past it leaves the thumb where it is.
#[test]
fn the_wall_scrolls_past_its_end_and_the_rail_measures_the_tiles_alone() {
    let scratch = Scratch::new("past-end");
    let paths = scratch.paths();
    support::write_wall(&paths, 60, 120);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    let view = harness.get_by_role_and_label(Role::ScrollBar, "Jump to a date").rect();
    let last_row = |harness: &Harness<'_, App>| {
        cards(harness).iter().map(|(_, rect)| *rect).max_by(|a, b| a.top().total_cmp(&b.top()))
    };
    harness.get_by_role_and_label(Role::ScrollBar, "Jump to a date").hover();
    harness.run();
    crate::states::click_at(&mut harness, view.center_bottom() - vec2(0.0, 2.0));
    settle(&mut harness);
    let at_end = last_row(&harness).expect("the last row shows");
    assert!(
        (view.bottom() - PAGE_PADDING - at_end.bottom()).abs() < 1.0,
        "the rail's bottom shows the last row at the window's bottom: {at_end:?} in {view:?}"
    );
    let thumb = harness.state().library.rail_drawn().expect("the rail stands").thumb;
    harness.hover_at(pos2(PAGE_PADDING / 2.0, view.center().y));
    wheel(&mut harness, MouseWheelUnit::Point, 4000.0);
    let past = last_row(&harness).expect("the last row still shows");
    let third = view.top() + view.height() / 3.0;
    assert!((past.top() - third).abs() < 1.0, "the last row reaches the top third: {past:?}");
    let still = harness.state().library.rail_drawn().expect("the rail stands").thumb;
    assert_eq!(still, thumb, "the thumb rests at its bottom in the room");
}

#[test]
fn a_short_wall_has_no_rail() {
    let scratch = Scratch::new("no-rail");
    support::write_clips(&scratch.paths(), 1..=4);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    assert!(!harness.state().library.has_rail());
    assert!(harness.query_by_label("Jump to a date").is_none());
}

#[test]
fn a_picture_too_small_to_show_sharp_stands_in_blurred() {
    let scratch = Scratch::new("blur");
    support::write_clips(&scratch.paths(), 1..=3);
    // A decoder that only gives tiny pictures: stored at 64 wide, drawn blurred.
    let tiny: ui_library::PictureSource =
        Arc::new(|_video: &Path, _moment: Moment, _width: u32| {
            Ok(RgbaImage { width: 64, height: 36, pixels: vec![120; 64 * 36 * 4] })
        });
    let mut app = App::with(&scratch, support::HeldWrites::open(), tiny);
    app.settings.best_clip_big = false;
    let mut harness = support::harness(app, WINDOW);
    settle(&mut harness);
    assert!(drawn(&harness, 1).is_blurred, "the stand-in shows blurred");
    let scratch_sharp = Scratch::new("sharp");
    support::write_clips(&scratch_sharp.paths(), 1..=3);
    let mut harness = support::harness(plain(&scratch_sharp), WINDOW);
    settle(&mut harness);
    assert!(!drawn(&harness, 1).is_blurred, "a sharp picture shows sharp");
}

#[test]
fn the_overlay_stays_away_while_the_hover_preview_is_off() {
    let scratch = Scratch::new("overlay-off");
    support::write_clips(&scratch.paths(), 1..=4);
    let mut app = plain(&scratch);
    app.settings.hover_preview = HoverPreview::Off;
    let mut harness = support::harness(app, WINDOW);
    settle(&mut harness);
    harness.get_by_label_contains("Round 2,").hover();
    for _ in 0..4 {
        harness.step();
    }
    harness.run();
    assert_eq!(harness.state().library.overlay(), None);
    assert!(harness.state().preview.shown.is_none());
}

/// Opens the details panel on "Round {id}" with I.
fn details(harness: &mut Harness<'_, App>, id: u128) {
    harness.get_by_label_contains(&format!("Round {id},")).focus();
    harness.run();
    harness.key_press(Key::I);
    harness.run();
}

/// The name field's words.
fn name(harness: &Harness<'_, App>) -> String {
    harness.get_by_role_and_label(Role::TextInput, "Clip name").value().unwrap_or_default()
}

#[test]
fn the_panel_opens_beside_a_reflowed_wall_and_steps_through_the_clips() {
    let scratch = Scratch::new("panel");
    support::write_clips(&scratch.paths(), 1..=8);
    let mut harness = support::harness(plain(&scratch), vec2(1440.0, 900.0));
    settle(&mut harness);
    assert_eq!(rows(&cards(&harness))[0].len(), 6, "six beside nothing");
    details(&mut harness, 2);
    assert!(harness.state().library.is_details_open());
    assert_eq!(rows(&cards(&harness))[0].len(), 5, "five beside the panel");
    let last = *rows(&cards(&harness))[0].last().unwrap();
    assert!((1440.0 - 360.0 - PAGE_PADDING - last.right()).abs() < 0.5, "{last:?}");
    assert!(
        (rows(&cards(&harness))[0][1].left() - rows(&cards(&harness))[0][0].right() - GAP).abs()
            < 0.01
    );
    assert_eq!(name(&harness), "Round 2");
    for (label, value) in [("Game", "Counter-Strike 2"), ("Length", "0:45")] {
        assert!(harness.query_by_label(&format!("{label}: {value}")).is_some(), "{label}");
    }
    // Up and Down step while no field has the keyboard; the buttons too.
    harness.key_press(Key::ArrowDown);
    harness.run();
    assert_eq!(name(&harness), "Round 3", "Down: the next clip");
    harness.key_press(Key::ArrowUp);
    harness.key_press(Key::ArrowUp);
    harness.run();
    assert_eq!(name(&harness), "Round 1", "Up twice: the first");
    assert!(
        harness.get_by_label_contains("Previous clip").accesskit_node().is_disabled(),
        "none before"
    );
    harness.get_by_label_contains("Next clip").click();
    harness.run();
    assert_eq!(name(&harness), "Round 2");
    // A click on a tile shows it in the panel instead of playing it.
    harness.state_mut().take_actions();
    harness.get_by_label_contains("Round 5,").click();
    harness.run();
    assert_eq!(name(&harness), "Round 5");
    assert!(harness.state_mut().take_edits().is_empty(), "no play: {:?}", harness.state().actions);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Close details").click();
    harness.run();
    assert!(!harness.state().library.is_details_open());
    assert_eq!(rows(&cards(&harness))[0].len(), 6, "the wall takes the width back");
}

#[test]
fn the_panel_names_tags_and_stars_the_clip_at_once() {
    let scratch = Scratch::new("panel-edits");
    let paths = scratch.paths();
    support::write_clips(&paths, 1..=3);
    let mut harness = support::harness(plain(&scratch), vec2(1440.0, 900.0));
    settle(&mut harness);
    details(&mut harness, 2);
    harness.get_by_label("Add a tag").focus();
    harness.run();
    harness.get_by_label("Add a tag").type_text("Mirage");
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert_eq!(shown(harness.state(), 2).sidecar.tags, ["mirage"], "a tag saves at once");
    assert!(harness.query_by_label("Remove tag mirage").is_some(), "as a chip");
    // Another clip's panel suggests the tag it lacks.
    harness.get_by_label_contains("Round 3,").click();
    harness.run();
    harness.get_by_label("+ mirage").click();
    settle(&mut harness);
    assert_eq!(shown(harness.state(), 3).sidecar.tags, ["mirage"], "the suggestion adds it");
    harness.get_by_label("Remove tag mirage").click();
    settle(&mut harness);
    assert!(shown(harness.state(), 3).sidecar.tags.is_empty(), "the chip's x removes it");
    harness.get_by_role_and_label(Role::Button, "Favourite").click();
    settle(&mut harness);
    assert!(shown(harness.state(), 3).sidecar.favourite, "the head's star stars it");
    let field = harness.get_by_role_and_label(Role::TextInput, "Clip name");
    field.focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    harness.get_by_role_and_label(Role::TextInput, "Clip name").type_text("B site retake");
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert_eq!(shown(harness.state(), 3).sidecar.title.as_deref(), Some("B site retake"));
    // The head's search finds a clip by its tag, beside the "All tags" filter.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, Key::F);
    harness.run();
    let search = harness.query_all_by_role(Role::TextInput).find(egui_kittest::Node::is_focused);
    search.expect("Ctrl+F goes to the search").type_text("mirage");
    settle(&mut harness);
    let shown: Vec<u128> = cards(&harness).iter().map(|(clip, _)| clip.as_u128()).collect();
    assert_eq!(shown, [2], "the clip tagged mirage");
}
