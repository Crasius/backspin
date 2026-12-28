//! The wall's geometry: `round(width / 233)` columns of 16:9 tiles 4 apart that fill the content
//! (two to eight), the day groups newest first under their headings with their counts, the day's
//! best clip 2x2 first, tiles that keep their rect while the pointer lights them and the overlay
//! plays (UL-19), a skeleton in the rects the tiles land in (UL-07), the tiles in view while new
//! clips arrive in any count (US-04), the tile size that Ctrl+wheel and Ctrl+Plus/Minus/0 step over
//! the wall with the tiles in view kept, and an idle page that asks for no frame.

use std::path::PathBuf;
use std::sync::Arc;

use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{LibrarySettings, Theme, TileSize};
use bsp_model::time::WallTime;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::ui::PAGE_PADDING;
use ui_library::ui::layout::GAP;
use ui_library::{Action, Group};
use ui_theme::test_support::repaint_sources;

use crate::support::{
    self, App, Clip, FakeCopies, Gate, HeldWrites, NEWEST_MS, PREVIEW_AT, Scratch, WINDOW, cards,
    drawn, rows, settle, wheel,
};

/// The app with the day's best clip drawn like every other.
pub fn plain(scratch: &Scratch) -> App {
    let mut app = App::new(scratch, HeldWrites::open());
    app.settings = LibrarySettings { best_clip_big: false, ..LibrarySettings::default() };
    app
}

#[test]
fn every_row_holds_round_width_by_233_tiles_that_fill_it() {
    let scratch = Scratch::new("rows");
    support::write_clips(&scratch.paths(), 1..=14);
    for (width, columns) in [(960.0, 4_u8), (1280.0, 5), (1440.0, 6), (1920.0, 8)] {
        let mut harness = support::harness(plain(&scratch), vec2(width, 1080.0));
        settle(&mut harness);
        let rows = rows(&cards(&harness));
        let page = harness.state().page;
        let (left, right) = (page.left() + PAGE_PADDING, page.right() - PAGE_PADDING);
        let (full, last) = rows.split_at(rows.len() - 1);
        assert!(!full.is_empty(), "{width}: more than one row shows");
        for row in full {
            assert_eq!(row.len(), usize::from(columns), "{width}: {row:?}");
            let ends = (row[0].left(), row[row.len() - 1].right());
            assert!(
                (ends.0 - left).abs() < 0.5 && (ends.1 - right).abs() < 0.5,
                "{width}: {ends:?} fills {left}..{right}"
            );
            let gaps = row.windows(2).map(|pair| pair[1].left() - pair[0].right());
            assert!(gaps.into_iter().all(|gap| (gap - GAP).abs() < 0.01), "{width}: 4 apart");
            let tile = row[0];
            assert!((tile.width() * 9.0 / 16.0 - tile.height()).abs() < 0.01, "{width}: 16:9");
        }
        assert!(last[0].len() <= usize::from(columns), "{width}: the last row holds no extra");
        let next = last[0][0];
        assert!((next.top() - full[full.len() - 1][0].bottom() - GAP).abs() < 0.01, "rows 4 apart");
    }
}

#[test]
fn the_days_group_the_clips_newest_first_under_their_headings() {
    let scratch = Scratch::new("days");
    let paths = scratch.paths();
    support::write_clips(&paths, 1..=3);
    // 21:30 on the 6th is the newest moment; a day back is the 5th, two days back the 4th.
    Clip::new(4).at(24 * 60).write(&paths);
    Clip::new(5).at(24 * 60 + 30).write(&paths);
    Clip::new(6).at(2 * 24 * 60).write(&paths);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    let order: Vec<u128> = cards(&harness).iter().map(|(clip, _)| clip.as_u128()).collect();
    assert_eq!(order, [1, 2, 3, 4, 5, 6], "newest first");
    let headings: Vec<String> = harness
        .get_all_by_role(Role::Heading)
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    let wednesday = "Wednesday, 4 November, 1 clip";
    assert_eq!(headings, ["Today, 3 clips", "Yesterday, 2 clips", wednesday], "one name per day");
    let heading = |label: &str| harness.get_by_role_and_label(Role::Heading, label).rect();
    let (today, yesterday) = (heading("Today, 3 clips"), heading("Yesterday, 2 clips"));
    assert!(
        today.bottom() <= support::card_rect(&harness, 1).top()
            && support::card_rect(&harness, 3).bottom() <= yesterday.top(),
        "each day's tiles stand under its heading"
    );
    assert!(
        (support::card_rect(&harness, 4).left() - support::card_rect(&harness, 1).left()).abs()
            < 0.5,
        "a day starts a new row"
    );
}

/// A match's heading shows what was built as small pictures, as many sets as there is room for.
#[test]
fn a_matchs_heading_shows_its_build_and_names_each_piece() {
    let scratch = Scratch::new("build");
    support::write_clips(&scratch.paths(), 1..=3);
    let picture = |name: &str, ink: [u8; 4]| {
        let file = scratch.paths().addon_dir(&AddonId::new("matches").unwrap()).join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(64, 64, image::Rgba(ink)).save(&file).unwrap();
        file
    };
    let augment = (picture("1.png", [255, 255, 255, 200]), "All For You".to_owned());
    let item = (picture("2.png", [200, 160, 40, 255]), "Guardian Angel".to_owned());
    let gone = (PathBuf::from("gone.png"), "Not here".to_owned());
    let group = Group {
        id: "1".to_owned(),
        at: WallTime::from_unix_millis(NEWEST_MS),
        title: "Talon 23/14/13".to_owned(),
        result: Some(("Victory".to_owned(), true)),
        details: "ARAM: Mayhem, 19 min, 32.4k damage".to_owned(),
        picture: None,
        pictures: vec![vec![augment; 4], vec![item, gone]],
    };
    for (theme, width) in [(Theme::Dark, 1440.0), (Theme::Light, 1440.0), (Theme::Dark, 725.0)] {
        let mut app = App::new(&scratch, HeldWrites::open());
        let groups = (1..=3).map(|id| (ClipId::from_u128(id), group.clone())).collect();
        app.copies = Some(FakeCopies { groups, ..FakeCopies::default() });
        let mut harness = support::harness(app, vec2(width, WINDOW.y));
        ui_theme::theme::activate(&harness.ctx, theme);
        settle(&mut harness);
        let name = format!("library-build-{theme:?}-{width}").to_lowercase();
        ui_theme::test_support::shots::save(&mut harness, &name).unwrap();
        let pieces: Vec<String> = harness
            .query_all_by_role(Role::Image)
            .filter_map(|node| node.accesskit_node().label())
            .collect();
        let whole = [vec!["All For You"; 4], vec!["Guardian Angel"]].concat();
        assert_eq!(
            pieces,
            if width > 1000.0 { whole } else { whole[..4].to_vec() },
            "{width}: what fits"
        );
    }
}

#[test]
fn a_day_of_three_opens_with_its_best_clip_big_and_the_switch_turns_it_off() {
    let scratch = Scratch::new("hero");
    let paths = scratch.paths();
    // The 6th: a plain clip, a headshot and a starred one; the 5th: two clips, no hero.
    Clip::new(1).write(&paths);
    Clip::new(2).with(&["headshot"]).write(&paths);
    Clip::new(3).favourite().write(&paths);
    Clip::new(4).at(24 * 60).write(&paths);
    Clip::new(5).at(24 * 60 + 10).valued("multi_kill", 5).write(&paths);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    let hero = drawn(&harness, 3);
    assert!(hero.is_hero, "the star wins the day");
    let small = support::card_rect(&harness, 1);
    assert!((hero.rect.width() - (2.0 * small.width() + GAP)).abs() < 0.01, "2x2: {hero:?}");
    assert!((hero.rect.height() - (2.0 * small.height() + GAP)).abs() < 0.01);
    let order: Vec<u128> = cards(&harness).iter().map(|(clip, _)| clip.as_u128()).collect();
    assert_eq!(order[0], 3, "the hero stands first");
    assert!((small.left() - hero.rect.right() - GAP).abs() < 0.01, "the rest flows beside it");
    assert!(!drawn(&harness, 5).is_hero, "a day of two has no hero");
    assert!(harness.query_by_label_contains("best of the day").is_some(), "it says so");
    // A star on another clip in view does not swap the big tile under the pointer.
    support::star(&mut harness, 2);
    settle(&mut harness);
    assert!(drawn(&harness, 3).is_hero, "the hero stays while its day is in view");
    // A better clip that arrives takes the big tile at once, a lesser one leaves it where it is.
    Clip::new(6).at(-5).write(&paths);
    harness.state_mut().refresh();
    settle(&mut harness);
    assert!(drawn(&harness, 3).is_hero, "a lesser new clip leaves the hero");
    Clip::new(7).at(-6).favourite().with(&["headshot"]).write(&paths);
    harness.state_mut().refresh();
    settle(&mut harness);
    assert!(drawn(&harness, 7).is_hero, "a better new clip takes the big tile in view");
    let order: Vec<u128> = cards(&harness).iter().map(|(clip, _)| clip.as_u128()).collect();
    assert_eq!(order[0], 7, "and stands first");
    harness.state_mut().settings.best_clip_big = false;
    harness.run();
    let ids: Vec<u128> = cards(&harness).iter().map(|(clip, _)| clip.as_u128()).collect();
    assert!(ids.iter().all(|&id| !drawn(&harness, id).is_hero), "General > Library: off");
}

#[test]
fn a_lit_tile_keeps_its_rect_shows_its_plates_and_the_overlay_after_a_rest() {
    let scratch = Scratch::new("hover");
    support::write_clips(&scratch.paths(), 1..=6);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    let before = cards(&harness);
    assert!(harness.query_by_label_contains("More for Round 2").is_none(), "nothing at rest");
    harness.get_by_label_contains("Round 2,").hover();
    harness.step();
    assert!(harness.query_by_label("Add to favourites (F)").is_some(), "the lit tile's star");
    assert!(harness.query_by_label_contains("More for Round 2").is_some(), "and its More");
    assert_eq!(harness.state().library.overlay(), None, "no overlay before half a second");
    // Two steps of a quarter second are past the half second's rest: the overlay plays.
    harness.step();
    harness.step();
    harness.run();
    let (clip, rect, at) = harness.state().library.overlay().expect("the overlay shows");
    assert_eq!((clip.as_u128(), at), (2, Some(PREVIEW_AT)), "the preview shows its moment");
    assert!(rect.width() > 389.5 && rect.height() > 218.5, "390 by 219: {rect:?}");
    let tile = support::card_rect(&harness, 2);
    assert!((rect.center().x - tile.center().x).abs() < 0.5, "grown from its tile: {rect:?}");
    assert_eq!(harness.state().preview.shown.map(ClipId::as_u128), Some(2));
    assert!(harness.query_by_label("Preview of Round 2").is_some(), "a screen reader names it");
    assert_eq!(cards(&harness), before, "UL-19");
    harness.get_by_label_contains("Round 6,").hover();
    harness.step();
    assert_eq!(harness.state().preview.releases, 1, "leaving the tile lets the preview go");
    assert_eq!(harness.state().library.overlay(), None, "and the overlay closes");
    assert_eq!(cards(&harness), before, "UL-19");
}

#[test]
fn a_pointer_resting_on_a_plate_opens_no_overlay() {
    let scratch = Scratch::new("hover-plate");
    support::write_clips(&scratch.paths(), 1..=6);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    harness.get_by_label_contains("Round 2,").hover();
    harness.step();
    for plate in ["Add to favourites (F)", "More for Round 2"] {
        harness.get_by_label_contains(plate).hover();
        for _ in 0..4 {
            harness.step();
        }
        harness.run();
        assert_eq!(harness.state().library.overlay(), None, "no preview over {plate}");
        assert!(harness.state().preview.shown.is_none(), "nothing plays under {plate}");
    }
    // Back on the picture the rest counts again.
    harness.get_by_label_contains("Round 2,").hover();
    for _ in 0..3 {
        harness.step();
    }
    harness.run();
    assert!(harness.state().library.overlay().is_some(), "the picture still opens it");
}

#[test]
fn the_skeleton_stands_where_the_tiles_land() {
    let scratch = Scratch::new("skeleton");
    support::write_clips(&scratch.paths(), 1..=12);
    for best in [false, true] {
        let gate = Arc::new(Gate::shut());
        let mut app = plain(&scratch);
        app.settings.best_clip_big = best;
        app.occupy = Some(gate.clone());
        let mut harness = support::harness(app, WINDOW);
        assert!(harness.state().library.is_loading(), "the scan waits behind the busy workers");
        let skeleton = support::skeleton(&harness);
        assert!(
            !skeleton.is_empty() && skeleton.iter().all(|tile| tile.clip.is_none()),
            "{skeleton:?}"
        );
        assert!(
            harness.query_by_label("Loading clips\u{2026}").is_some(),
            "the page says it loads, once"
        );
        gate.open();
        settle(&mut harness);
        let loaded = cards(&harness);
        assert!(loaded.len() >= skeleton.len(), "{} for {}", loaded.len(), skeleton.len());
        for (placeholder, (_, tile)) in skeleton.iter().zip(&loaded) {
            assert_eq!(placeholder.rect, *tile, "UL-07, best of the day {best}");
        }
    }
}

#[test]
fn the_tiles_in_view_stay_in_view_while_clips_arrive_above_in_any_count() {
    let scratch = Scratch::new("anchor");
    let paths = scratch.paths();
    // Ten rows: the wall scrolls far enough to leave the first row behind.
    support::write_wall(&paths, 60, 10);
    let mut harness = support::harness(plain(&scratch), vec2(1440.0, 900.0));
    settle(&mut harness);
    assert_eq!(rows(&cards(&harness))[0].len(), 6, "six tiles a row");
    for _ in 0..3 {
        // The fourth row's second tile, in view all the way.
        harness.get_by_label_contains("Round 20,").scroll_down();
        harness.run();
    }
    settle(&mut harness);
    let before = cards(&harness);
    assert!(before.iter().all(|(clip, _)| clip.as_u128() != 1), "scrolled past the first row");
    // Three new clips, not a whole row: placed in the wall, they would push every tile in view
    // along its row and the last ones out of the view.
    for n in 1..=3 {
        Clip::new(100 + n).at(-i64::try_from(n).unwrap()).write(&paths);
    }
    harness.state_mut().refresh();
    settle(&mut harness);
    assert_eq!(support::ids(harness.state()).len(), 63, "the new clips arrived");
    let after = cards(&harness);
    let ids = |cards: &[(ClipId, egui::Rect)]| {
        cards.iter().map(|(clip, _)| clip.as_u128()).collect::<Vec<_>>()
    };
    assert_eq!(ids(&after), ids(&before), "the same tiles show");
    for ((clip, was), (_, is)) in before.iter().zip(&after) {
        assert!(
            (is.min - was.min).length() < 0.01,
            "{clip:?} moved from {was:?} to {is:?} (US-04)"
        );
    }
    for _ in 0..8 {
        harness.get_by_label_contains("Round 20,").scroll_up();
        harness.run();
    }
    settle(&mut harness);
    let top: Vec<u128> = ids(&cards(&harness)).into_iter().take(5).collect();
    assert_eq!(top, [103, 102, 101, 1, 2], "back at the top, the new clips come first");
}

/// The app's wheel pace (egui's 40 points a notch felt too slow): one wheel notch moves the wall by
/// the app's [`ui_theme::theme::style::WHEEL_LINE`], not egui's default.
#[test]
fn a_wheel_notch_scrolls_the_wall_by_the_apps_pace() {
    let scratch = Scratch::new("wheel");
    support::write_wall(&scratch.paths(), 60, 10);
    let mut harness = support::harness(plain(&scratch), vec2(1440.0, 900.0));
    settle(&mut harness);
    let before = drawn(&harness, 1).rect.top();
    harness.hover_at(pos2(PAGE_PADDING / 2.0, 450.0));
    wheel(&mut harness, MouseWheelUnit::Line, 1.0);
    let moved = before - drawn(&harness, 1).rect.top();
    let pace = ui_theme::theme::style::WHEEL_LINE;
    assert!((moved - pace).abs() < 0.5, "one notch moved the wall {moved}, not {pace}");
}

#[test]
fn an_idle_page_asks_for_no_frame() {
    let scratch = Scratch::new("idle");
    let paths = scratch.paths();
    for id in 1..=8 {
        Clip::new(id).with(&[if id % 2 == 0 { "headshot" } else { "kill" }]).write(&paths);
    }
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    harness.step();
    assert_eq!(repaint_sources(&harness.ctx), Vec::<String>::new(), "idle without a pointer");
    harness.get_by_label_contains("Round 3,").hover();
    harness.run();
    harness.step();
    harness.run();
    harness.step();
    harness.run();
    harness.step();
    assert_eq!(
        repaint_sources(&harness.ctx),
        Vec::<String>::new(),
        "idle after the rest on a tile"
    );
}

/// A Ctrl+wheel of `up` notches where the pointer is, then settled.
fn ctrl_wheel(harness: &mut Harness<'_, App>, up: f32) {
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, up),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::COMMAND,
    });
    settle(harness);
}

/// `key` pressed and let go with Ctrl, then settled.
fn ctrl_key(harness: &mut Harness<'_, App>, key: Key) {
    for pressed in [true, false] {
        harness.event(Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        });
    }
    settle(harness);
}

fn columns(harness: &Harness<'_, App>) -> usize {
    rows(&cards(harness)).iter().map(Vec::len).max().unwrap_or(0)
}

/// Fewer and larger or more and smaller clips a row, from the setting and from Ctrl+wheel and
/// Ctrl+Plus/Minus/0 over the wall, the tiles in view kept in view; the app is handed each size to
/// save. With `BSP_SHOTS` set, the wall at Smallest, Medium and Largest as
/// `library-tile-size-<size>`.
#[test]
fn ctrl_wheel_and_keys_over_the_wall_step_the_tile_size_and_keep_the_view() {
    let scratch = Scratch::new("tile-size");
    support::write_wall(&scratch.paths(), 90, 10);
    let mut harness = support::harness(plain(&scratch), vec2(1440.0, 900.0));
    settle(&mut harness);
    assert_eq!(columns(&harness), 6, "Medium is 6 at 1440");
    for size in [TileSize::Smallest, TileSize::Medium, TileSize::Largest] {
        harness.state_mut().settings.tile_size = size;
        settle(&mut harness);
        let expected = match size {
            TileSize::Smallest => 9,
            TileSize::Largest => 4,
            _ => 6,
        };
        assert_eq!(columns(&harness), expected, "the setting applies live: {size:?}");
        let name = format!("library-tile-size-{}", size.label().to_lowercase());
        ui_theme::test_support::shots::save(&mut harness, &name).unwrap();
    }
    harness.state_mut().settings.tile_size = TileSize::Medium;
    settle(&mut harness);
    for _ in 0..3 {
        harness.get_by_label_contains("Round 20,").scroll_down();
        harness.run();
    }
    settle(&mut harness);
    let page = harness.state().page;
    let (kept, _) = *cards(&harness)
        .iter()
        .find(|(_, rect)| rect.top() >= page.top() + 60.0)
        .expect("a whole tile in view");
    assert!(cards(&harness).iter().all(|(clip, _)| clip.as_u128() != 1), "scrolled down");
    harness.state_mut().take_actions();
    // On the wall's side padding: on the wall, on no tile.
    harness.hover_at(pos2(PAGE_PADDING / 2.0, 450.0));
    let in_view = |harness: &Harness<'_, App>| {
        let page = harness.state().page;
        cards(harness).iter().any(|(clip, rect)| {
            *clip == kept && rect.bottom() > page.top() && rect.top() < page.bottom()
        })
    };
    let steps = [
        (Step::Wheel(1.0), TileSize::Large, 5),
        (Step::Key(Key::Minus), TileSize::Medium, 6),
        (Step::Key(Key::Minus), TileSize::Small, 7),
        (Step::Key(Key::Num0), TileSize::Medium, 6),
        (Step::Key(Key::Plus), TileSize::Large, 5),
        (Step::Wheel(-5.0), TileSize::Smallest, 9),
        (Step::Wheel(-1.0), TileSize::Smallest, 9),
    ];
    for (step, size, count) in steps {
        match step {
            Step::Wheel(up) => ctrl_wheel(&mut harness, up),
            Step::Key(key) => ctrl_key(&mut harness, key),
        }
        assert_eq!(harness.state().settings.tile_size, size, "{step:?}");
        assert_eq!(columns(&harness), count, "{step:?}");
        assert!(in_view(&harness), "{step:?}: the tile that led the view stays in it");
    }
    let saved: Vec<TileSize> = harness
        .state_mut()
        .take_actions()
        .into_iter()
        .filter_map(|action| if let Action::TileSize(size) = action { Some(size) } else { None })
        .collect();
    let expected = [
        TileSize::Large,
        TileSize::Medium,
        TileSize::Small,
        TileSize::Medium,
        TileSize::Large,
        TileSize::Smallest,
    ];
    assert_eq!(saved, expected, "each change, once");
    // Off the wall, in the head, Ctrl+wheel is the app zoom's.
    harness.hover_at(pos2(300.0, 20.0));
    ctrl_wheel(&mut harness, 1.0);
    assert_eq!(harness.state().settings.tile_size, TileSize::Smallest, "the head keeps it");
    // A tile with the keyboard takes the keys wherever the pointer is.
    let first = cards(&harness)[0].0.as_u128();
    harness.get_by_label_contains(&format!("Round {first},")).focus();
    harness.run();
    ctrl_key(&mut harness, Key::Plus);
    assert_eq!(harness.state().settings.tile_size, TileSize::Small, "a focused tile's Ctrl+Plus");
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Wheel(f32),
    Key(Key),
}

/// The clips of one row of the wall in view, by their numbers.
fn in_row(harness: &Harness<'_, App>) -> Vec<u128> {
    cards(harness).iter().map(|(clip, _)| clip.as_u128()).collect()
}

/// The View button sets the clip size and stands a match in one line, whose arrows, wheel and keys
/// bring the rest of its clips.
#[test]
fn the_view_button_sets_the_size_and_stands_a_match_in_one_line() {
    let scratch = Scratch::new("line");
    support::write_clips(&scratch.paths(), 1..=9);
    let group = Group {
        id: "1".to_owned(),
        at: WallTime::from_unix_millis(NEWEST_MS),
        title: "Talon 23/14/13".to_owned(),
        result: Some(("Victory".to_owned(), true)),
        details: "ARAM: Mayhem, 19 min".to_owned(),
        picture: None,
        pictures: Vec::new(),
    };
    let mut app = App::new(&scratch, HeldWrites::open());
    let groups = (1..=9).map(|id| (ClipId::from_u128(id), group.clone())).collect();
    app.copies = Some(FakeCopies { groups, ..FakeCopies::default() });
    let mut harness = support::harness(app, WINDOW);
    settle(&mut harness);
    assert_eq!(in_row(&harness).len(), 9, "rows, as before");
    harness.get_by_role_and_label(Role::Button, "View").click();
    settle(&mut harness);
    harness.get_by_role_and_label(Role::Switch, "Matches in one line").click();
    settle(&mut harness);
    assert!(harness.state().settings.match_line, "the setting");
    harness.get_by_role_and_label(Role::Slider, "Clip size").focus();
    harness.run();
    harness.key_press(Key::ArrowRight);
    settle(&mut harness);
    assert_eq!(harness.state().settings.tile_size, TileSize::Large);
    ui_theme::test_support::shots::save(&mut harness, "library-view-popup").unwrap();
    harness.key_press(Key::Escape);
    settle(&mut harness);
    assert_eq!(in_row(&harness), [1, 2, 3, 4], "one line of what fits");
    let arrow = |harness: &Harness<'_, App>, name: &str| {
        let node = harness.get_by_label_contains(name);
        (node.accesskit_node().is_disabled(), node.rect())
    };
    assert!(arrow(&harness, "Clips before").0 && !arrow(&harness, "More clips").0);
    let before = arrow(&harness, "More clips").1;
    for shown in [[5, 6, 7, 8], [6, 7, 8, 9]] {
        harness.get_by_label_contains("More clips").click();
        settle(&mut harness);
        assert_eq!(in_row(&harness), shown, "by what it shows");
    }
    assert!(!arrow(&harness, "Clips before").0 && arrow(&harness, "More clips").0);
    assert_eq!(arrow(&harness, "More clips").1, before, "the arrows stay under the pointer");
    ui_theme::test_support::shots::save(&mut harness, "library-match-line").unwrap();
    // Shift+wheel up goes a clip back.
    harness.get_by_label_contains("Round 6,").hover();
    harness.run();
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::SHIFT,
    });
    settle(&mut harness);
    assert_eq!(in_row(&harness), [5, 6, 7, 8]);
    // Shift+Left from the first tile brings the one before it, and the keyboard goes with it.
    harness.get_by_label_contains("Round 5,").focus();
    harness.run();
    harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    settle(&mut harness);
    assert_eq!(in_row(&harness), [4, 5, 6, 7]);
    assert!(harness.get_by_label_contains("Round 4,").is_focused());
}
