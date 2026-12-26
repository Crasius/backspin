//! The settings pages across the window's width: at the smallest window, at 1280 and at 1920 px the
//! lines fill the area beside the sidebar, two columns once both get [`crate::ui::CARD_MIN`], one
//! under the other below that, and no row or control runs past its card. With `BSP_SHOTS` set
//! General is shot at each width in both palettes as `settings-width-<width>-<palette>`.

use bsp_model::settings::{Settings, Theme};
use egui::accesskit::Role;
use egui::{Rect, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::{Scratch, State, build, draw, rect_of, show_page};
use crate::Page;
use crate::ui::table;

/// The windows: the app's smallest, a 1280 px and a 1920 px one.
const WINDOWS: [f32; 3] = [720.0, 1280.0, 1920.0];
/// The sidebar beside the page (`tokens::SIDEBAR_WIDTH`) and the page's padding, the head's.
const SIDEBAR: f32 = ui_theme::theme::tokens::SIDEBAR_WIDTH;
const PAD: f32 = ui_theme::theme::tokens::HEAD_PAD;
/// kittest's panel margin around the page.
const MARGIN: f32 = 8.0;

fn page_at(scratch: &Scratch, window: f32, theme: Theme) -> Harness<'static, State> {
    let size = vec2(window - SIDEBAR + 2.0 * MARGIN, 900.0);
    let mut harness = build(Harness::builder(), scratch, Settings::default(), size, draw);
    ui_theme::theme::activate(&harness.ctx, theme);
    show_page(&mut harness, Page::General);
    harness
}

/// The group titles of General's first line, left and right.
fn first_line(harness: &Harness<'_, State>) -> (Rect, Option<Rect>) {
    let mut line = table::groups_of(Page::General).filter(|group| group.line == 0);
    let left = line.find(|group| !group.right).expect("General's first line has a left group");
    let right = table::groups_of(Page::General).find(|group| group.line == 0 && group.right);
    (
        rect_of(harness, Role::Label, left.title.get()),
        right.map(|group| rect_of(harness, Role::Label, group.title.get())),
    )
}

#[test]
fn general_fills_the_area_at_every_window_width() {
    general("");
}

/// General at every width; `tag` ends its shots' names.
pub(super) fn general(tag: &str) {
    let scratch = Scratch::new("settings-widths");
    for window in WINDOWS {
        for theme in [Theme::Dark, Theme::Light] {
            let mut harness = page_at(&scratch, window, theme);
            let area_right = window - SIDEBAR + MARGIN;
            let (left, right) = first_line(&harness);
            let right = right.expect("General's first line has two groups");
            let last = right.right().max(left.right());
            assert!((last - (area_right - PAD)).abs() <= 1.0, "{window}: ends at {last}");
            let two = left.top().total_cmp(&right.top()).is_eq();
            let room = area_right - MARGIN - 2.0 * PAD;
            assert_eq!(two, room >= crate::ui::two_columns(), "{window}: {left:?} {right:?}");
            let problems = ui_theme::test_support::clip_check::inspect(&mut harness);
            assert!(problems.is_empty(), "{window}: {problems:?}");
            let palette = if theme == Theme::Light { "light" } else { "dark" };
            let name = format!("settings-width-{window}-{palette}{tag}");
            ui_theme::test_support::shots::save(&mut harness, &name).unwrap();
        }
    }
}

/// Regression (the staircase): in each card the dropdowns stand in one column, every one ending at
/// the card's padding and starting where the card's widest does. General and Recording at 1280 and
/// 1920 px in both palettes, shot as `settings-column-<page>-<window>-<palette>`.
#[test]
fn every_cards_dropdowns_stand_in_one_column() {
    dropdowns("");
}

/// The cards' dropdowns; `tag` ends their shots' names.
pub(super) fn dropdowns(tag: &str) {
    let scratch = Scratch::new("settings-column");
    for (page, page_name) in [(Page::General, "general"), (Page::Recording, "recording")] {
        for window in [1280.0, 1920.0] {
            for theme in [Theme::Dark, Theme::Light] {
                let size = vec2(window - SIDEBAR + 2.0 * MARGIN, 1400.0);
                let mut harness =
                    build(Harness::builder(), &scratch, Settings::default(), size, draw);
                ui_theme::theme::activate(&harness.ctx, theme);
                show_page(&mut harness, page);
                harness.run();
                let titles: Vec<Rect> = table::groups_of(page)
                    .map(|group| rect_of(&harness, Role::Label, group.title.get()))
                    .collect();
                let mut cards: Vec<(usize, Rect)> = Vec::new();
                for node in harness.query_all_by_role(Role::ComboBox) {
                    let control = node.rect();
                    // The card is the one under the nearest title above in the same column.
                    let card = titles
                        .iter()
                        .enumerate()
                        .filter(|(_, title)| {
                            title.top() < control.top()
                                && title.x_range().contains(control.center().x)
                        })
                        .max_by(|a, b| a.1.top().total_cmp(&b.1.top()))
                        .map(|(index, _)| index);
                    let Some(card) = card else { continue };
                    if let Some((_, first)) = cards.iter().find(|(seen, _)| *seen == card) {
                        let at = format!("{page_name} {window}: {first:?} {control:?}");
                        assert!((first.left() - control.left()).abs() < 0.5, "left, {at}");
                        assert!((first.right() - control.right()).abs() < 0.5, "right, {at}");
                    } else {
                        cards.push((card, control));
                    }
                }
                assert!(!cards.is_empty(), "{page_name}: dropdowns found");
                let palette = if theme == Theme::Light { "light" } else { "dark" };
                let name = format!("settings-column-{page_name}-{window}-{palette}{tag}");
                ui_theme::test_support::shots::save(&mut harness, &name).unwrap();
            }
        }
    }
}
