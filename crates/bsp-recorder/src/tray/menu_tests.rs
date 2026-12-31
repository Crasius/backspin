use std::convert::Infallible;

use bsp_model::control::PipelineStatus;
use bsp_model::game::{DetectedGame, Discovery, GameId, GameStore};
use bsp_model::settings::Settings;
use bsp_model::stats::RecorderState;
use bsp_model::time::WallTime;

use super::*;
use crate::tray::TrayView;

/// A text measure in place of `DirectWrite`'s: 7 DIPs per character, 6 in a key cap.
fn measure(scale: f32) -> impl FnMut(&str, TextStyle) -> Result<f32, Infallible> {
    move |text, style| {
        let per_char = if style == TextStyle::Key { 6.0 } else { 7.0 };
        Ok(f32::from(u16::try_from(text.chars().count()).unwrap()) * per_char * scale)
    }
}

fn entries(state: RecorderState, detected: &[DetectedGame]) -> Vec<MenuEntry> {
    let status = PipelineStatus { state, ..PipelineStatus::default() };
    TrayView::new(&status, &[], None, &Settings::default(), detected).menu
}

fn cs2_buffering() -> Vec<MenuEntry> {
    entries(RecorderState::Buffering { game: GameId::new("cs2") }, &[])
}

fn laid_out(entries: &[MenuEntry], scale: f32) -> Menu {
    let Ok(menu) = Menu::new(entries, scale, (0, 0), measure(scale));
    menu
}

fn item(menu: &Menu, index: usize) -> &ItemRow {
    match &menu.rows()[index] {
        Row::Item(row) => row,
        Row::Separator(_) => panic!("row {index} is a separator"),
    }
}

fn centre(rect: Rect) -> (i32, i32) {
    (rect.left.midpoint(rect.right), rect.top.midpoint(rect.bottom))
}

/// The menu at 100 %: 300 by 224 (5 rows of 36, 2 separators of 9, 6 gaps of 2, 6 padding and
/// the 1 px line on each side), each part in its place.
#[test]
fn the_board_menu_lays_out_in_the_boards_sizes_at_100_percent() {
    let menu = laid_out(&cs2_buffering(), 1.0);
    assert_eq!(menu.size(), (300, 224));
    let tops: Vec<_> = menu
        .rows()
        .iter()
        .map(|row| match row {
            Row::Item(row) => (row.rect.top, row.rect.height()),
            Row::Separator(line) => (line.top, line.height()),
        })
        .collect();
    assert_eq!(tops, [(7, 36), (49, 1), (56, 36), (94, 36), (132, 36), (174, 1), (181, 36)]);
    let open = item(&menu, 0);
    assert_eq!((open.rect.left, open.rect.right), (7, 293));
    assert_eq!(open.icon, Rect { left: 18, top: 16, right: 36, bottom: 34 });
    assert_eq!(open.text.left, 49, "padding 10, icon column 20, gap 12");
    assert_eq!(open.text.right, 283, "no trailing part: up to the row's padding");
    assert_eq!((open.key, open.switch), (None, None));
    let replay = item(&menu, 3);
    let switch = replay.switch.unwrap();
    assert_eq!(switch.track, Rect { left: 253, top: 103, right: 283, bottom: 121 });
    assert_eq!(switch.knob, Rect { left: 268, top: 106, right: 280, bottom: 118 }, "on: right");
    let key = replay.key.unwrap();
    // "Ctrl+F9": 7 characters at 6 px, 6 px on each side, the 1 px line.
    assert_eq!(key, Rect { left: 189, top: 102, right: 245, bottom: 122 });
    assert_eq!(replay.text.right, key.left - 12);
    let recording = item(&menu, 4).switch.unwrap();
    assert_eq!(recording.knob.left, recording.track.left + 3, "off: left");
    assert_eq!(menu.rows()[1], Row::Separator(Rect { left: 13, top: 49, right: 287, bottom: 50 }));
}

/// Sharp at every scale: whole pixels from DIP positions, 1 px lines until 200 %.
#[test]
fn every_part_sits_on_whole_pixels_inside_the_menu_at_every_scale() {
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5] {
        let menu = laid_out(&cs2_buffering(), scale);
        let (width, height) = menu.size();
        let inside = |rect: Rect| {
            rect.left >= 0 && rect.top >= 0 && rect.right <= width && rect.bottom <= height
        };
        let mut bottom = 0;
        for row in menu.rows() {
            let rect = match row {
                Row::Item(row) => {
                    for part in
                        [Some(row.icon), Some(row.text), row.key, row.switch.map(|s| s.track)]
                            .into_iter()
                            .flatten()
                    {
                        assert!(
                            inside(part)
                                && part.top >= row.rect.top
                                && part.bottom <= row.rect.bottom,
                            "{scale}: {part:?} in {row:?}"
                        );
                    }
                    assert_eq!(row.icon.width(), row.icon.height());
                    if let Some(key) = row.key {
                        assert!(row.text.right < key.left, "{scale}: text runs into the key cap");
                    }
                    row.rect
                }
                Row::Separator(line) => {
                    assert_eq!(line.height(), menu.line(), "{scale}");
                    *line
                }
            };
            assert!(inside(rect) && rect.top > bottom, "{scale}: rows in order, apart: {rect:?}");
            bottom = rect.bottom;
        }
        assert_eq!(menu.line(), if scale < 2.0 { 1 } else { 2 });
    }
    let large = laid_out(&cs2_buffering(), 1.5);
    assert_eq!(large.size(), (450, 336));
    assert_eq!(item(&large, 0).icon.width(), 27);
}

/// A long game name widens the menu; the trailing parts stay at the right edge.
#[test]
fn a_long_game_name_widens_the_menu() {
    let game = detected("Celeste", "A Game With A Remarkably Long Title: The Definitive Edition");
    let state = RecorderState::Buffering { game: game.id.clone() };
    let menu = laid_out(&entries(state, &[game]), 1.0);
    let label = "Don't record A Game With A Remarkably Long Title: The\u{2026}";
    let row = item(&menu, 6);
    assert_eq!(row.item.label, label);
    let needed = 2 * 7 + 10 + 20 + 12 + 7 * i32::try_from(label.chars().count()).unwrap() + 10;
    assert_eq!(menu.size().0, needed);
    assert!(row.text.width() >= 7 * i32::try_from(label.chars().count()).unwrap());
    let replay = item(&menu, 3).switch.unwrap();
    assert_eq!(replay.track.right, menu.size().0 - 7 - 10);
}

fn detected(id: &str, name: &str) -> DetectedGame {
    DetectedGame {
        id: GameId::new(id),
        name: name.to_owned(),
        found: Discovery::Store(GameStore::Steam),
        executables: vec![format!("{id}.exe")],
        first_seen: WallTime::from_unix_millis(1),
        last_seen: WallTime::from_unix_millis(2),
        record: true,
        judged: true,
        misses: 0,
    }
}

/// Up and Down go round the enabled rows only; Home and End take the first and the last; Enter
/// chooses the highlighted one, and nothing without one.
#[test]
fn the_keys_skip_separators_and_dimmed_rows_and_go_round() {
    let mut menu = laid_out(&entries(RecorderState::WaitingForGame, &[]), 1.0);
    let key = |menu: &mut Menu, key| menu.handle(MenuInput::Key(key));
    assert_eq!(key(&mut menu, MenuKey::Choose), MenuOutcome::Unchanged, "nothing highlighted");
    assert_eq!(key(&mut menu, MenuKey::Down), MenuOutcome::Redraw);
    assert_eq!(menu.highlight(), Some(0), "Open Backspin");
    key(&mut menu, MenuKey::Down);
    assert_eq!(menu.highlight(), Some(6), "past the separator and three dimmed rows to Quit");
    key(&mut menu, MenuKey::Down);
    assert_eq!(menu.highlight(), Some(0), "round to the top");
    key(&mut menu, MenuKey::Up);
    assert_eq!(menu.highlight(), Some(6), "and round to the bottom");
    assert_eq!(key(&mut menu, MenuKey::End), MenuOutcome::Unchanged, "already the last");
    key(&mut menu, MenuKey::Home);
    assert_eq!(menu.highlight(), Some(0));
    assert_eq!(key(&mut menu, MenuKey::Choose), MenuOutcome::Chosen(MenuCommand::OpenApp));

    let mut menu = laid_out(&cs2_buffering(), 1.0);
    key(&mut menu, MenuKey::Down);
    key(&mut menu, MenuKey::Down);
    assert_eq!(menu.highlight(), Some(2), "Save clip, with the buffer on");
    key(&mut menu, MenuKey::End);
    key(&mut menu, MenuKey::Up);
    assert_eq!(menu.highlight(), Some(4), "Recording, above the separator");
    assert_eq!(key(&mut menu, MenuKey::Choose), MenuOutcome::Chosen(MenuCommand::StartRecording));
    let mut menu = laid_out(&[], 1.0);
    assert_eq!(key(&mut menu, MenuKey::Down), MenuOutcome::Unchanged, "an empty menu");
}

/// The pointer highlights enabled rows only; a click on a dimmed row, a separator or the padding
/// does nothing; leaving clears the highlight; losing the activation and Escape close.
#[test]
fn the_pointer_highlights_and_chooses_enabled_rows_only() {
    let mut menu = laid_out(&entries(RecorderState::WaitingForGame, &[]), 1.0);
    let at = |menu: &Menu, index: usize| centre(item(menu, index).rect);
    let (x, y) = at(&menu, 2);
    assert_eq!(
        menu.handle(MenuInput::Move { x, y }),
        MenuOutcome::Unchanged,
        "Save clip is dimmed"
    );
    assert_eq!(menu.handle(MenuInput::Release { x, y }), MenuOutcome::Unchanged);
    let (x, y) = at(&menu, 6);
    assert_eq!(menu.handle(MenuInput::Move { x, y }), MenuOutcome::Redraw);
    assert_eq!(menu.highlight(), Some(6));
    assert_eq!(menu.handle(MenuInput::Move { x: x + 1, y }), MenuOutcome::Unchanged, "same row");
    let Row::Separator(line) = menu.rows()[1] else { panic!("a separator") };
    let (x, y) = centre(line);
    assert_eq!(menu.handle(MenuInput::Move { x, y }), MenuOutcome::Redraw);
    assert_eq!(menu.highlight(), None, "a separator is no row");
    assert_eq!(menu.handle(MenuInput::Release { x, y }), MenuOutcome::Unchanged);
    assert_eq!(menu.handle(MenuInput::Release { x: 2, y: 2 }), MenuOutcome::Unchanged, "padding");
    let (x, y) = at(&menu, 0);
    menu.handle(MenuInput::Move { x, y });
    assert_eq!(menu.handle(MenuInput::Leave), MenuOutcome::Redraw);
    assert_eq!(menu.highlight(), None);
    assert_eq!(menu.handle(MenuInput::Release { x, y }), MenuOutcome::Chosen(MenuCommand::OpenApp));
    let (x, y) = at(&menu, 6);
    assert_eq!(menu.handle(MenuInput::Release { x, y }), MenuOutcome::Chosen(MenuCommand::Quit));
    assert_eq!(menu.handle(MenuInput::Deactivated), MenuOutcome::Close);
    assert_eq!(menu.handle(MenuInput::Key(MenuKey::Close)), MenuOutcome::Close);
    assert_eq!(menu.handle(MenuInput::Paint), MenuOutcome::Redraw);
}

/// Dimmed rows take the faint colour for icon, text and key cap and a faded switch.
#[test]
fn dimmed_rows_are_faint() {
    let idle = laid_out(&entries(RecorderState::WaitingForGame, &[]), 1.0);
    let save = item(&idle, 2);
    assert_eq!(
        (save.text_colour(), save.icon_colour(), save.key_colour()),
        (colours::FAINT, colours::FAINT, colours::FAINT)
    );
    let replay = item(&idle, 3);
    assert_eq!(
        replay.switch_paint(replay.switch.unwrap()),
        (colours::SWITCH_OFF, colours::DIMMED_SWITCH)
    );
}

/// A line of a page.
fn line(does: Does, label: &str) -> MenuEntry {
    let (label, icon) = (label.to_owned(), MenuIcon::Added);
    MenuEntry::Item(MenuItem {
        does,
        label,
        icon,
        key: None,
        switch: None,
        enabled: true,
        primary: false,
    })
}

/// A page behind the line of a group: the arrow says so, the page is no smaller than the menu, and
/// the keys go in and out as in Windows' menus. The highlight goes along and comes back.
#[test]
fn a_line_that_opens_a_page_leads_there_and_back() {
    let own = [
        line(Does::Runs(MenuCommand::OpenApp), "Open Backspin"),
        line(Does::Opens(1), "Uploads"),
        line(Does::Runs(MenuCommand::Quit), "Quit"),
    ];
    let page = [
        line(Does::Back(0), "Uploads"),
        MenuEntry::Separator,
        line(Does::Runs(MenuCommand::Added(0)), "Backblaze"),
    ];
    let key = |menu: &mut Menu, key| menu.handle(MenuInput::Key(key));
    let mut menu = laid_out(&own, 1.0);
    let group = item(&menu, 1);
    assert_eq!(group.opens, Some(Rect { left: 269, top: 56, right: 283, bottom: 70 }));
    assert_eq!(group.text.right, 269 - 12, "the words end before the arrow");
    assert_eq!(group.icons().map(|(icon, ..)| icon).last(), Some(MenuIcon::Opens));
    assert_eq!(item(&menu, 0).opens, None);

    assert_eq!(key(&mut menu, MenuKey::Open), MenuOutcome::Unchanged, "nothing highlighted");
    key(&mut menu, MenuKey::Down);
    assert_eq!(key(&mut menu, MenuKey::Open), MenuOutcome::Unchanged, "it runs, it opens nothing");
    assert_eq!(key(&mut menu, MenuKey::Back), MenuOutcome::Unchanged, "the menu itself");
    key(&mut menu, MenuKey::Down);
    assert_eq!(key(&mut menu, MenuKey::Open), MenuOutcome::Turn(1));
    assert_eq!(key(&mut menu, MenuKey::Choose), MenuOutcome::Turn(1));
    let (x, y) = centre(item(&menu, 1).rect);
    assert_eq!(menu.handle(MenuInput::Release { x, y }), MenuOutcome::Turn(1));

    let Ok(mut inside) = Menu::new(&page, 1.0, menu.size(), measure(1.0));
    assert_eq!(inside.size(), menu.size(), "no smaller than the menu");
    inside.go_on(0);
    assert_eq!(inside.highlight(), Some(2), "the first line below the way back");
    for back in [MenuKey::Back, MenuKey::Escape] {
        assert_eq!(key(&mut inside, back), MenuOutcome::Turn(0));
    }
    assert_eq!(key(&mut inside, MenuKey::Close), MenuOutcome::Close);
    assert_eq!(key(&mut inside, MenuKey::Choose), MenuOutcome::Chosen(MenuCommand::Added(0)));

    menu.go_on(1);
    assert_eq!(menu.highlight(), Some(1), "back on the line that opened it");
    assert_eq!(key(&mut menu, MenuKey::Escape), MenuOutcome::Close);
}

/// The menu opens like `TrackPopupMenu` with `TPM_BOTTOMALIGN`, inside the work area.
#[test]
fn the_menu_opens_above_the_click_and_stays_in_the_work_area() {
    let size = (300, 224);
    let work = Rect { left: 0, top: 0, right: 1920, bottom: 1032 };
    // A taskbar at the bottom: above the click, left of it near the right edge.
    assert_eq!(place((1500, 1050), size, work), (1500, 808), "clamped above the taskbar");
    assert_eq!(place((1500, 1000), size, work), (1500, 776), "its bottom at the click");
    assert_eq!(place((1800, 1050), size, work), (1500, 808), "flipped left of the click");
    // A taskbar at the top: opens downwards from the click, below the taskbar.
    let below_bar = Rect { top: 48, bottom: 1080, ..work };
    assert_eq!(place((700, 20), size, below_bar), (700, 48));
    // A taskbar at the left on a monitor left of the primary one.
    let left_monitor = Rect { left: -1872, top: 0, right: 0, bottom: 1080 };
    assert_eq!(place((-1900, 900), size, left_monitor), (-1872, 676));
    // A menu larger than the work area keeps its top left inside it.
    assert_eq!(place((10, 10), (300, 2000), work), (10, 0));
}
