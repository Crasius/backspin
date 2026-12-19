//! The library's shots (rule `ui`, Acceptance): the whole app at 1440 by 900, its head the window's
//! title bar, each a fixed layout with its own data and pictures, in one state: `Hybrid` (each
//! day's best clip big), `Main` (the switch off, a lit tile), `Scroll` (scrolled to Friday with the
//! sticky day line, the date rail with its bubble, Back to today and four blurred stand-ins),
//! `WallMenu` (the clip menu), `WallEdit` (the details panel renaming the hero) and `WallHover`
//! (the overlay at 6 s of the cut). Each test asserts the shot's rects to a point (in the app's
//! points); with `BSP_SHOTS` set it also renders its frame to `<BSP_SHOTS>/<name>.png`
//! (`ui_theme::test_support::shots`). The day headings say a full library's counts ("16 clips" over
//! thirteen tiles) through the library's seam (`Library::count_days_as`), not the count of the
//! tiles drawn.
//!
//! The pictures are the sample ones (`ui_editor::test_support`: the fixture stills of the main
//! checkout, never in the repository); without them the tiles show grey, the stand-ins blurred
//! grey, and the rects still hold. The clips are synthetic (`clips`): no user's clip is ever read.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use bsp_media::RgbaImage;
use bsp_model::clip::ClipKind;
use bsp_model::collection::filter::EventRule;
use bsp_model::collection::{ClipFilter, CollectionId, Collections};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{LibrarySettings, Settings};
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_store::collections::{CollectionWrites, DiskWrites as DiskCollections};
use bsp_store::library::picture::{self, Moment};
use egui::accesskit::Role;
use egui::{
    Event, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Rect, TouchPhase, Vec2,
    pos2, vec2,
};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::PictureSource;
use ui_library::logic::words::Day;

use super::clips::{Clip, NEWEST_MS};
use super::{Stage, World};
use crate::app::Parts;
use crate::app::frame::QUICK_SETTINGS;
use crate::app::ui_state::UiState;

/// The window of every shot.
const SIZE: Vec2 = vec2(1440.0, 900.0);
/// Sunday 8 November 2026, 20:00 UTC: the shots' today. `NEWEST_MS` is the 6th at 21:30.
pub(super) const BOARD_NOW_MS: i64 = NEWEST_MS + (2 * 24 * 60 - 90) * 60_000;
/// The tiles' titles and lengths by picture (the shots' own).
const TITLES: [&str; 16] = [
    "Headshot",
    "1 kill",
    "2 headshots",
    "Headshot",
    "3 kills, round won",
    "Headshot, round won",
    "Headshot",
    "Headshot",
    "1 kill",
    "Headshot",
    "Headshot",
    "Headshot",
    "Headshot",
    "2 kills, 1 headshot",
    "Headshot",
    "3 kills, 2 headshots",
];
const SECONDS: [i64; 16] = [38, 31, 45, 36, 62, 41, 33, 37, 29, 35, 34, 36, 40, 48, 35, 56];
/// The hovered clip's moments (shot `WallHover`: five kills 6 s apart, "Kill, 3 of 5").
const KILLS_AT: [i64; 5] = [10, 16, 22, 28, 34];
/// The preview's moment in shot `WallHover`: 1 s into the third piece (22 - 1.5), six of its twelve
/// seconds.
const PREVIEW_AT_MS: i64 = 21_500;
pub(super) const HEADSHOT: &str = "headshot";
const KILL: &str = "kill";

/// One clip of a shot and its picture (`cs<n + 1>.jpg`), drawn blurred when `is_blurred`.
pub(super) struct Shot {
    pub(super) clip: Clip,
    pub(super) picture: usize,
    is_blurred: bool,
}

/// Minutes before the newest moment of [`super::clips`] for day `day` of November at `hh:mm`.
fn ago(day: i64, (hh, mm): (i64, i64)) -> i64 {
    -((day - 6) * 24 * 60 + hh * 60 + mm - (21 * 60 + 30))
}

/// A day of a shot: its hero (picture, title) at 23:06, then `rest` five minutes apart from 22:50,
/// each titled and as long as shot `Main` gives its picture. Ids from `first`.
fn day(day: i64, first: u128, hero: Option<(usize, &str)>, rest: &[usize]) -> Vec<Shot> {
    let mut shots = Vec::new();
    if let Some((picture, title)) = hero {
        // The star makes it the day's best, whatever the others hold.
        let clip = Clip::new(first)
            .at(ago(day, (23, 6)))
            .titled(title)
            .lasting(SECONDS[picture])
            .moments(HEADSHOT, &[5, 12])
            .moments(KILL, &[20])
            .favourite();
        shots.push(Shot { clip, picture, is_blurred: false });
    }
    for (n, &picture) in rest.iter().enumerate() {
        let minutes = 22 * 60 + 50 - 5 * i64::try_from(n).unwrap();
        let clip = Clip::new(first + 1 + u128::try_from(n).unwrap())
            .at(ago(day, (minutes / 60, minutes % 60)))
            .titled(TITLES[picture])
            .lasting(SECONDS[picture])
            .moments(HEADSHOT, &[8]);
        shots.push(Shot { clip, picture, is_blurred: false });
    }
    shots
}

/// Shots `Hybrid`, `WallMenu` and `WallHover`: Yesterday and Friday with their heroes.
pub(super) fn hybrid() -> Vec<Shot> {
    let mut shots = day(7, 100, Some((15, TITLES[15])), &[0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12]);
    shots.extend(day(6, 200, Some((4, TITLES[4])), &[13, 14, 0, 1, 2, 3, 6, 7]));
    shots
}

/// A decoder that gives each clip its sample picture (a blurred one as the stand-in the library
/// makes, a few texels wide), grey where the picture is not there.
fn board_pictures(shots: &[Shot]) -> PictureSource {
    let by_video: HashMap<String, (usize, bool)> = shots
        .iter()
        .map(|shot| {
            let name = format!("{} clip {}.mp4", shot.clip.game, shot.clip.id);
            (name, (shot.picture, shot.is_blurred))
        })
        .collect();
    let folder = ui_editor::test_support::picture_folder();
    let grey = super::clips::plain_pictures();
    Arc::new(move |video: &Path, moment: Moment, width: u32| {
        let name = video.file_name().map(|name| name.to_string_lossy().into_owned());
        let Some(&(n, is_blurred)) = name.and_then(|name| by_video.get(&name)) else {
            return grey(video, moment, width);
        };
        let path =
            folder.as_deref().and_then(|folder| ui_editor::test_support::board_picture(folder, n));
        let decoded = match path.and_then(|path| fs::read(path).ok()) {
            Some(jpeg) => {
                let decoded = picture::decode(&jpeg, width)
                    .map_err(|_| ui_library::Unplayable::Unsupported)?;
                RgbaImage { width: decoded.width, height: decoded.height, pixels: decoded.pixels }
            }
            None => grey(video, moment, width)?,
        };
        Ok(if is_blurred { ui_library::thumbs::stand_in::of(&decoded) } else { decoded })
    })
}

/// The app on `shots` at the shots' size and today, with `library` and the recorder serving.
fn start(name: &str, shots: &[Shot], library: LibrarySettings) -> Stage {
    // These shots show the library without the collections rail: it is closed.
    let world = world(name, shots, library, false);
    open_on(world, shots)
}

/// The world of a shot: `shots` on disk, `library` in the settings, the rail open or closed, the
/// recorder serving.
pub(super) fn world(name: &str, shots: &[Shot], library: LibrarySettings, has_rail: bool) -> World {
    let world = World::new(name);
    // The library keeps a JPEG beside each clip it has shown. Seed these so a long shot does not
    // need a decode and a durable write for every off-screen tile. Reuse an encode only for the
    // same picture, blur and stamp, and only while building this shot.
    let paths = world.scratch.paths();
    let pictures = board_pictures(shots);
    let mut encoded = HashMap::new();
    for shot in shots {
        // The app still scans the files. The fixture already has the sidecar it wrote.
        let (video, sidecar) = shot.clip.seed(&paths, None, |_| {});
        let stamp = picture::Stamp {
            moment: picture::moment(&sidecar),
            video_bytes: fs::metadata(&video).unwrap().len(),
        };
        let jpeg = encoded.entry((shot.picture, shot.is_blurred, stamp)).or_insert_with(|| {
            let image = pictures(&video, stamp.moment, picture::PICTURE_WIDTH).unwrap();
            picture::encode(image.width, image.height, &image.pixels, stamp).unwrap()
        });
        fs::write(picture::picture_path(&video), jpeg).unwrap();
    }
    world.write_settings(&Settings { library, ..Settings::default() });
    world.write_ui_state(&UiState { collections_rail: has_rail, ..UiState::default() });
    world.recorder.serve();
    world
}

/// The app on `world` at the shots' size and today, with the sample pictures.
pub(super) fn open_on(world: World, shots: &[Shot]) -> Stage {
    open_with(world, shots, |_| {})
}

/// [`open_on`] with `setup` changing the app's parts first (an add-on, a seam).
pub(super) fn open_with(world: World, shots: &[Shot], setup: impl FnOnce(&mut Parts)) -> Stage {
    let mut parts = world.parts();
    let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(BOARD_NOW_MS));
    parts.clock = Arc::new(clock);
    parts.pictures = board_pictures(shots);
    setup(&mut parts);
    let mut stage = world.start_with(parts);
    stage.harness.set_size(SIZE);
    stage.settle();
    stage
}

/// The headings of the days of November `counts` names say `counts`.
pub(super) fn count_as(stage: &mut Stage, counts: &[(u8, usize)]) {
    let counts = counts.iter().map(|&(day, count)| (Day { year: 2026, month: 11, day }, count));
    stage.harness.state_mut().library.count_days_as(counts.collect());
    stage.harness.run();
}

/// Scrolls the wall under the pointer down by `points` and lets it settle.
fn wheel(stage: &mut Stage, points: f32) {
    stage.harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -points),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    stage.settle();
}

/// The heading of `day` saying `count`, as a screen reader names it.
fn heading(stage: &Stage, day: &str, count: usize) -> Rect {
    let name = format!("{day}, {count} clips");
    stage.harness.get_by_role_and_label(Role::Heading, &name).rect()
}

/// Whether a selection check is drawn anywhere (none on a plain hover, shot Main).
pub(super) fn has_check(stage: &Stage) -> bool {
    stage.harness.query_all_by_role(Role::CheckBox).next().is_some()
}

/// Renders the frame to `<BSP_SHOTS>/<board>.png` when the variable is set.
pub(super) fn shoot(stage: &mut Stage, board: &str) {
    ui_theme::test_support::shots::save(&mut stage.harness, board).unwrap();
}

/// The shot's rect at `(x, y)` of `size`, in the app's points.
fn board(x: f32, y: f32, size: Vec2) -> Rect {
    Rect::from_min_size(pos2(x, y), size)
}

/// `drawn` stands where the shot has it, to a point.
fn assert_at(drawn: Rect, board: Rect, what: &str) {
    let close = |a: f32, b: f32| (a - b).abs() <= 1.0;
    assert!(
        close(drawn.left(), board.left())
            && close(drawn.top(), board.top())
            && close(drawn.width(), board.width())
            && close(drawn.height(), board.height()),
        "{what}: drawn at {drawn:?}, expected {board:?}"
    );
}

/// The rect the last frame drew the clip `id` in.
pub(super) fn tile(stage: &Stage, id: u128) -> Rect {
    let clip = ClipId::from_u128(id);
    stage.cards().into_iter().find(|(drawn, _)| *drawn == clip).map(|(_, rect)| rect).unwrap()
}

/// A tile of six columns on the full wall (1400 wide): 230 by 129.375.
const TILE: Vec2 = vec2(230.0, 129.375);
/// Its hero: two tiles and the gap each way.
const HERO: Vec2 = vec2(464.0, 262.75);
/// The first row's top (the 56 px head, 6 of padding, the 8 px pad and the heading's 19 px line
/// box, 10 to the grid).
const FIRST_ROW: f32 = 99.0;
/// Shot Hybrid's second day: its heading's line and its tiles.
const SECOND_HEADING: f32 = 513.125;
const SECOND_ROW: f32 = 542.125;

#[test]
fn board_hybrid_each_day_opens_with_its_best_clip_big() {
    let mut stage = start("shot-hybrid", &hybrid(), LibrarySettings::default());
    count_as(&mut stage, &[(7, 16), (6, 23)]);
    assert_at(tile(&stage, 100), board(20.0, FIRST_ROW, HERO), "Yesterday's hero");
    assert_at(tile(&stage, 101), board(488.0, FIRST_ROW, TILE), "the first tile beside it");
    assert_at(tile(&stage, 105), board(488.0, FIRST_ROW + TILE.y + 4.0, TILE), "row two");
    let yesterday = heading(&stage, "Yesterday", 16);
    assert!((yesterday.top() - (56.0 + 6.0 + 8.0)).abs() <= 1.0, "{yesterday:?}");
    let friday = heading(&stage, "Friday, 6 November", 23);
    assert!((friday.top() - SECOND_HEADING).abs() <= 1.0, "{friday:?}");
    assert_at(tile(&stage, 200), board(20.0, SECOND_ROW, HERO), "Friday's hero");
    assert_at(tile(&stage, 201), board(488.0, SECOND_ROW, TILE), "the tile beside it");
    shoot(&mut stage, "Hybrid");
}

#[test]
fn board_main_the_switch_off_and_a_lit_tile() {
    let mut shots = day(7, 100, None, &(0..15).collect::<Vec<_>>());
    shots.extend(day(6, 200, None, &[15, 14, 13, 12, 11]));
    let off = LibrarySettings { best_clip_big: false, ..LibrarySettings::default() };
    let mut stage = start("shot-main", &shots, off);
    count_as(&mut stage, &[(7, 15), (6, 23)]);
    // Six columns at this width.
    assert_at(tile(&stage, 101), board(20.0, FIRST_ROW, TILE), "the first tile");
    // A plain wall pads its second day by 14 (shot Main), where Hybrid's has 8.
    let friday = heading(&stage, "Friday, 6 November", 23);
    let above = tile(&stage, 115).bottom() + 10.0 + 14.0;
    assert!((friday.top() - above).abs() <= 1.0, "{friday:?} under {above}");
    assert!((tile(&stage, 201).top() - (friday.bottom() + 10.0)).abs() <= 1.0);
    let lit = tile(&stage, 107);
    assert_at(lit, board(20.0, FIRST_ROW + TILE.y + 4.0, TILE), "the seventh tile, row two");
    stage.harness.event(Event::PointerMoved(lit.center()));
    stage.harness.step();
    assert!(
        stage.harness.query_by_label("Add to favourites (F)").is_some(),
        "the lit tile's plates"
    );
    assert!(!has_check(&stage), "a hover shows no selection check without Ctrl");
    assert!(stage.harness.state().library.overlay().is_none(), "before the rest's half second");
    shoot(&mut stage, "Main");
}

/// Shot Scroll's wall: Today and Saturday above the view (their sizes put the rail's marks at
/// [`RAIL_MARKS`]), Friday and Thursday in view (Thursday's last four still stand-ins), then the
/// older days the rail's month marks stand for: Sunday 1 November (the "Nov" mark: the last week
/// has its own marks), six days of October, two of September and two of August, as many rows as put
/// "Oct", "Sep" and "Aug" at their marks.
fn scroll() -> Vec<Shot> {
    let mut shots = day(8, 100, Some((15, TITLES[15])), &[0, 1, 2, 3]);
    shots.extend(day(7, 200, Some((12, TITLES[12])), &(0..15).collect::<Vec<_>>()));
    shots.extend(day(6, 300, Some((4, TITLES[4])), &[13, 14, 0, 1, 2, 3, 6, 7, 8, 9, 10, 11]));
    let mut thursday = day(5, 400, Some((13, TITLES[13])), &[5, 12, 15, 0, 9, 10, 7, 2]);
    for shot in thursday.iter_mut().skip(5) {
        shot.is_blurred = true;
    }
    shots.extend(thursday);
    let many = |count: usize| (0..count).map(|n| n % TITLES.len()).collect::<Vec<_>>();
    shots.extend(day(1, 500, Some((5, TITLES[5])), &many(45)));
    // Days as numbers of November: 0 is 31 October, -46 15 September, -72 20 August.
    for (n, october) in (0..6).enumerate() {
        shots.extend(day(-october, 600 + 10 * u128::try_from(n).unwrap(), None, &[n]));
    }
    shots.extend(day(-46, 700, Some((6, TITLES[6])), &many(15)));
    shots.extend(day(-50, 730, Some((7, TITLES[7])), &many(15)));
    shots.extend(day(-72, 800, Some((9, TITLES[9])), &many(15)));
    shots.extend(day(-80, 830, Some((10, TITLES[10])), &many(21)));
    shots
}

/// The rail's marks of shot Scroll (`top` in the rail, which starts under the head), in the app's
/// points.
const RAIL_MARKS: [(&str, f32); 8] = [
    ("Today", 18.0),
    ("Sat", 74.0),
    ("Fri", 148.0),
    ("Thu", 210.0),
    ("Nov", 300.0),
    ("Oct", 430.0),
    ("Sep", 580.0),
    ("Aug", 740.0),
];

#[test]
fn board_scroll_the_day_line_the_rail_its_bubble_and_back_to_today() {
    const HERO_TOP: f32 = -30.0;
    let mut stage = start("shot-scroll", &scroll(), LibrarySettings::default());
    count_as(&mut stage, &[(6, 23), (5, 11)]);
    let rail = stage.harness.get_by_role_and_label(Role::ScrollBar, "Jump to a date").rect();
    // 72 wide and its 1 px border before it, over the wall's padding (the line at 1367).
    assert_at(rail, Rect::from_min_max(pos2(1367.0, 56.0), pos2(1440.0, SIZE.y)), "the rail");
    // The wheel puts Friday's hero 30 above the page's top (`top: -30px`), under the head, so its
    // lower part shows through the day line. In the wall's side padding: on no tile, so no rest
    // loads one. Friday's hero comes into view first, then the wheel takes it the rest of the way.
    stage.harness.event(Event::PointerMoved(pos2(10.0, 500.0)));
    wheel(&mut stage, 600.0);
    let to_scroll = tile(&stage, 300).top() - HERO_TOP;
    wheel(&mut stage, to_scroll);
    // The pointer rests on the rail, which shows the bubble.
    stage.harness.event(Event::PointerMoved(pos2(rail.center().x, rail.bottom() - 40.0)));
    stage.harness.run();
    // Saved before the finer checks, so a failing one still leaves the picture to compare.
    shoot(&mut stage, "Scroll");
    // Beside the rail the wall is 1328 wide: tiles of 218 by 122.625, the hero 440 by 249.25.
    assert_at(tile(&stage, 300), board(20.0, HERO_TOP, vec2(440.0, 249.25)), "Friday's hero");
    assert_at(tile(&stage, 400), board(20.0, 393.0, vec2(440.0, 249.25)), "Thursday's hero");
    let thursday = heading(&stage, "Thursday, 5 November", 11);
    assert!((thursday.top() - 364.0).abs() <= 1.0, "{thursday:?}");
    let drawn = stage.harness.state().library.rail_drawn().expect("the rail stands").clone();
    // Every mark, in its order, each where its day stands, October, September and August spaced
    // about as [`RAIL_MARKS`].
    let labels: Vec<&str> = drawn.marks.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, RAIL_MARKS.map(|(label, _)| label), "the rail's marks");
    let rail_top = 56.0;
    let off: Vec<f32> = drawn
        .marks
        .iter()
        .zip(RAIL_MARKS)
        .map(|((_, rect), (_, board))| rect.top() - rail_top - board)
        .collect();
    // Within 2.5: the shorter thumb gives the marks 2 px more travel than [`RAIL_MARKS`].
    assert!((off[6] - off[5]).abs() <= 2.5 && (off[7] - off[6]).abs() <= 2.5, "{off:?}");
    let lit = drawn.lit.expect("Friday's mark is lit");
    let bubble = drawn.bubble.expect("the bubble shows while the pointer is on the rail");
    let thumb = drawn.thumb;
    // The thumb, 12 by 32, centred on the track; every mark's words end 7 before it; the bubble
    // left of the rail at its height. The thumb follows the view, which stands a little into
    // Friday, so it stands a little past Friday's words on the way to Thursday's.
    assert!((thumb.size() - vec2(12.0, 32.0)).length() <= 0.5, "{thumb:?}");
    assert!((thumb.center().x - (1440.0 - 23.0)).abs() <= 0.5, "on the track: {thumb:?}");
    for (label, rect) in &drawn.marks {
        assert!(rect.right() <= thumb.left() - 7.0 + 0.5, "{label} clear of the thumb: {rect:?}");
        assert!(rect.left() >= rail.left() + 1.0, "{label} inside the rail: {rect:?}");
    }
    let thursday_mark = drawn.marks.iter().find(|(label, _)| label == "Thu").expect("Thursday").1;
    assert!(
        lit.center().y < thumb.center().y && thumb.center().y < thursday_mark.center().y,
        "{thumb:?} between {lit:?} and {thursday_mark:?}"
    );
    assert!((bubble.right() - (rail.left() - 8.0)).abs() <= 1.0, "left of the rail: {bubble:?}");
    assert!((bubble.center().y - thumb.center().y).abs() <= 1.0, "at the thumb: {bubble:?}");
    assert!((bubble.height() - 51.0).abs() <= 1.0, "{bubble:?}");
    let back = stage.harness.get_by_role_and_label(Role::Button, "Back to today").rect();
    assert!(
        (back.bottom() - (SIZE.y - 24.0)).abs() <= 1.0 && (back.height() - 36.0).abs() <= 1.0,
        "{back:?}"
    );
    assert!((back.center().x - SIZE.x / 2.0).abs() <= 1.0, "centred on the page: {back:?}");
    let blurred = stage.harness.state().library.drawn_cards().iter().filter(|card| card.is_blurred);
    assert_eq!(blurred.count(), 4, "Thursday's last four stand in blurred");
}

#[test]
fn board_wall_menu_the_clip_menu_at_the_pointer() {
    let mut stage = start("shot-menu", &hybrid(), LibrarySettings::default());
    count_as(&mut stage, &[(7, 16), (6, 23)]);
    stage.click_at(pos2(640.0, 170.0), PointerButton::Secondary);
    let items: Vec<Rect> =
        stage.harness.get_all_by_role(Role::MenuItem).map(|item| item.rect()).collect();
    // Nine items, "Add to collection…", Export, Re-encode and Select after Play (a selection starts
    // from the menu).
    assert_eq!(items.len(), 13, "the menu's items");
    // The menu's frame at 640, 170, 232 wide: the 1 px edge and 4 of padding inside it around
    // 32 px items, so the items start at 645, 175 and are 222 wide.
    let frame = Rect::from_min_max(items[0].min - Vec2::splat(5.0), items[0].max + vec2(5.0, 0.0));
    assert_at(frame, board(640.0, 170.0, vec2(232.0, 37.0)), "the menu's frame and Play");
    assert_eq!(items[0].width(), 222.0, "the item width");
    assert_at(tile(&stage, 101), board(488.0, FIRST_ROW, TILE), "the ringed tile");
    // The pointer rests on Edit details, which shows its hover fill.
    stage.harness.event(Event::PointerMoved(items[2].center()));
    stage.harness.run();
    assert_eq!(
        stage.harness.get_all_by_role(Role::MenuItem).count(),
        items.len(),
        "the menu stays open"
    );
    assert_at(tile(&stage, 200), board(20.0, SECOND_ROW, HERO), "Friday's hero");
    shoot(&mut stage, "WallMenu");
}

#[test]
fn board_wall_edit_the_details_panel_renames_the_hero() {
    let mut shots = day(7, 100, Some((15, "Triple on B site")), &[0, 1, 2, 3, 5, 6, 7, 8, 9]);
    shots.extend(day(6, 200, Some((4, TITLES[4])), &[13, 14, 0, 1, 2, 3, 6, 7, 10]));
    let hero = &mut shots[0].clip;
    *hero = hero.clone().tagged(&["mirage", "highlight"]).sized(412_000_000);
    // The tile beside the hero was saved after it, so the hero has a clip before it and Previous
    // clip is live; the wall still opens with the hero.
    let newer = &mut shots[1].clip;
    *newer = newer.clone().at(ago(7, (23, 30)));
    // The tags by use: clutch, funny, for-video (the suggestions the hero lacks).
    for (n, tags) in [
        &["clutch", "funny", "for-video"][..],
        &["clutch", "funny", "mirage"],
        &["clutch", "highlight"],
    ]
    .into_iter()
    .enumerate()
    {
        let shot = &mut shots[11 + n].clip;
        *shot = shot.clone().tagged(tags);
    }
    let mut stage = start("shot-edit", &shots, LibrarySettings::default());
    count_as(&mut stage, &[(7, 16), (6, 23)]);
    stage.harness.get_by_label_contains("Triple on B site,").focus();
    stage.harness.run();
    stage.harness.key_press(egui::Key::F2);
    stage.harness.run();
    // The caret at the end, instead of the whole name selected.
    stage.harness.key_press(egui::Key::End);
    stage.settle();
    let wall = vec2(204.8, 115.2);
    assert_at(
        tile(&stage, 100),
        board(20.0, FIRST_ROW, wall * 2.0 + Vec2::splat(4.0)),
        "the hero in five columns",
    );
    assert_at(tile(&stage, 101), board(20.0 + 2.0 * (wall.x + 4.0), FIRST_ROW, wall), "beside it");
    let close = stage.harness.get_by_role_and_label(Role::Button, "Close details").rect();
    // A head button, with the favourite star left of it.
    assert_at(close, board(1386.0, 76.0, Vec2::splat(34.0)), "the close button");
    let name = stage.harness.get_by_role_and_label(Role::TextInput, "Clip name");
    assert!(name.is_focused(), "the name has the keyboard");
    for (label, value) in
        [("Recorded", "Yesterday 23:06"), ("Length", "0:56"), ("Size", "412\u{a0}MB")]
    {
        assert!(stage.harness.query_by_label(&format!("{label}: {value}")).is_some(), "{label}");
    }
    for tag in ["clutch", "funny", "for-video"] {
        assert!(stage.harness.query_by_label(&format!("+ {tag}")).is_some(), "suggests {tag}");
    }
    // The panel's content starts 21 in (its 1 px line and 20 of padding), the picture 320 wide. The
    // tag field stays in the box's first row after the two chips, up to the box's padding; the
    // suggestions are one 28 px row 8 under the box, and the facts follow 16 under them: the
    // favourite is the star in the head, no row of its own, and the head is 34 high.
    let field = stage.harness.get_by_role_and_label(Role::TextInput, "Add a tag").rect();
    assert!(field.left() > 1101.0 + 150.0, "after the chips: {field:?}");
    let row = Rect::from_min_max(pos2(field.left(), 434.0), pos2(1412.0, 462.0));
    assert_at(field, row, "the tag field");
    let clutch = stage.harness.get_by_label("+ clutch").rect();
    assert_at(clutch, board(1101.0, 478.0, vec2(clutch.width(), 28.0)), "the first suggestion");
    let game = stage.harness.get_by_label("Game: Counter-Strike 2").rect();
    assert_at(game, board(1101.0, 522.0, vec2(319.0, 32.0)), "the first fact");
    // The controls end at the panel's padding, 1420: the 320 px picture, a point wider than the
    // panel's 319 of content, does not widen them.
    assert!((game.right() - 1420.0).abs() < 0.01, "the fact's right: {game:?}");
    assert!((field.right() - (1420.0 - 8.0)).abs() < 0.01, "the tag field's right: {field:?}");
    // The chips stand 8 inside the box, as the field does (2 lower under the 34 px head).
    let chip = stage.harness.get_by_role_and_label(Role::Label, "mirage").rect();
    assert_at(chip, board(1109.0, 434.0, vec2(chip.width(), 28.0)), "the first tag chip");
    for button in ["Previous clip", "Next clip"] {
        let node = stage.harness.get_by_role_and_label(Role::Button, button);
        assert!(!node.accesskit_node().is_disabled(), "{button} is live");
    }
    shoot(&mut stage, "WallEdit");
}

#[test]
fn board_wall_hover_the_overlay_plays_the_cut_at_six_seconds() {
    let mut shots = hybrid();
    let hovered = &mut shots[1].clip;
    // Only the five kills: the day's headshot at 8 s would merge with the first and stretch the cut
    // past twelve seconds.
    hovered.moments.clear();
    *hovered = hovered.clone().lasting(44).moments(KILL, &KILLS_AT);
    let mut stage = start("shot-hover", &shots, LibrarySettings::default());
    count_as(&mut stage, &[(7, 16), (6, 23)]);
    stage.harness.state_mut().preview.fix_at(TimeSpan::from_millis(PREVIEW_AT_MS));
    let rested = tile(&stage, 101);
    stage.move_to(rested.center());
    // The rest runs on the harness's clock; the preview's decoder opens on a worker.
    stage.until("the overlay to hold its frame", |app| {
        app.library
            .overlay()
            .is_some_and(|(clip, _, at)| clip == ClipId::from_u128(101) && at.is_some())
    });
    let (clip, rect, at) = stage.harness.state().library.overlay().expect("the overlay shows");
    assert_eq!((clip, at), (ClipId::from_u128(101), Some(TimeSpan::from_millis(PREVIEW_AT_MS))));
    assert_at(rect, board(408.0, 72.0, vec2(390.0, 219.0)), "the overlay");
    assert!(!has_check(&stage), "the hovered tile shows no selection check");
    shoot(&mut stage, "WallHover");
}

/// The shots' shelf of collections: Highlights with Headshots (a saved filter: Counter-Strike
/// 2 with a headshot) and Clutches, For video with Raw, and Funny; the ids of Highlights, Clutches,
/// Raw and Funny, the collections a clip joins by hand.
pub(super) fn write_shelf(world: &World) -> [CollectionId; 4] {
    let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(BOARD_NOW_MS));
    let mut held = Collections::default();
    let highlights = held.create(&clock, "Highlights", None).unwrap();
    let headshots = held.create(&clock, "Headshots", Some(highlights)).unwrap();
    let rule = ClipFilter {
        games: vec![GameId::new("cs2")],
        events: vec![EventRule { kind: HEADSHOT.to_owned(), at_least: 1 }],
        ..ClipFilter::default()
    };
    held.set_filter(headshots, Some(rule)).unwrap();
    let clutches = held.create(&clock, "Clutches", Some(highlights)).unwrap();
    let for_video = held.create(&clock, "For video", None).unwrap();
    let raw = held.create(&clock, "Raw", Some(for_video)).unwrap();
    let funny = held.create(&clock, "Funny", None).unwrap();
    DiskCollections::new(&world.scratch.paths()).save_definitions(&held).unwrap();
    [highlights, clutches, raw, funny]
}

/// The rail's row of the collection `name`.
pub(super) fn rail_row(stage: &Stage, name: &str) -> Rect {
    let prefix = format!("{name}, ");
    let row = stage
        .harness
        .query_all_by_role(Role::TreeItem)
        .find(|node| node.accesskit_node().label().is_some_and(|label| label.starts_with(&prefix)));
    row.unwrap_or_else(|| panic!("a row {name}")).rect()
}

/// Ctrl and a click on each tile of `ids`.
pub(super) fn pick_tiles(stage: &mut Stage, ids: &[u128]) {
    for &id in ids {
        let at = tile(stage, id).center();
        // Ctrl held for the frame (egui reads the frame's modifiers, not the event's).
        let modifiers = Modifiers::COMMAND;
        stage.harness.event(Event::PointerMoved(at));
        stage.harness.event(Event::ModifiersChanged(modifiers));
        for pressed in [true, false] {
            let button = PointerButton::Primary;
            stage.harness.event(Event::PointerButton { pos: at, button, pressed, modifiers });
        }
        stage.harness.event(Event::ModifiersChanged(Modifiers::NONE));
        stage.harness.run();
    }
}

/// The library shots' wall with the collections rail open on a collection of a saved filter.
fn collection_stage(name: &str) -> Stage {
    let shots = hybrid();
    let world = world(name, &shots, LibrarySettings::default(), true);
    write_shelf(&world);
    let mut stage = open_on(world, &shots);
    let row = rail_row(&stage, "Headshots");
    stage.click_at(row.center(), PointerButton::Primary);
    stage.settle();
    stage
}

#[test]
fn media_collection_of_a_saved_filter() {
    let mut stage = collection_stage("media-collection");
    assert!(stage.harness.query_by_label_contains("Headshots").is_some(), "the collection");
    stage.harness.event(Event::PointerMoved(pos2(10.0, 880.0)));
    stage.harness.run();
    shoot(&mut stage, "media-collection");
}

#[test]
fn media_collection_quick_add_of_three_clips() {
    let mut stage = collection_stage("media-quick-add");
    let ids: Vec<u128> = stage.cards().iter().take(4).map(|(id, _)| id.as_u128()).collect();
    pick_tiles(&mut stage, &ids[1..]);
    stage.harness.event(Event::PointerMoved(pos2(10.0, 880.0)));
    stage.harness.run();
    stage.harness.key_press(egui::Key::C);
    stage.harness.run();
    stage.harness.run();
    assert!(has_check(&stage), "the picked tiles show their checks");
    shoot(&mut stage, "media-quick-add");
}

/// The selection's menu on the library shots' wall: three tiles picked with Ctrl, the menu of one
/// of them acts on the three ("Favourite 3 clips") and greys what is of one clip.
#[test]
fn media_selection_menu_acts_on_the_picked_clips() {
    let mut stage = start("media-selection", &hybrid(), LibrarySettings::default());
    count_as(&mut stage, &[(7, 16), (6, 23)]);
    pick_tiles(&mut stage, &[101, 102, 106]);
    assert!(has_check(&stage), "the picked tiles show their checks");
    let picked = tile(&stage, 106).center();
    stage.click_at(picked, PointerButton::Secondary);
    let favourite = stage.harness.get_by_role_and_label(Role::MenuItem, "Favourite 3 clips").rect();
    assert!(stage.harness.query_by_role_and_label(Role::MenuItem, "Delete 3 clips").is_some());
    stage.harness.event(Event::PointerMoved(favourite.center()));
    stage.harness.run();
    shoot(&mut stage, "media-selection-menu");
}

/// The quick settings popover (title bar's recorder state) over the library shots' wall.
#[test]
fn media_quick_settings_over_the_wall() {
    let mut stage = start("media-quick", &hybrid(), LibrarySettings::default());
    count_as(&mut stage, &[(7, 16), (6, 23)]);
    let recorder = stage.harness.get_by_role_and_label(Role::Button, QUICK_SETTINGS).rect();
    stage.click_at(recorder.center(), PointerButton::Primary);
    stage.settle();
    stage.harness.event(Event::PointerMoved(pos2(10.0, 880.0)));
    stage.settle();
    shoot(&mut stage, "media-quick-settings");
}

/// The library's filter on the library shots' wall, its heroes and every third clip saved as auto
/// clips: the open Saved as list, then the wall of the auto clips alone.
#[test]
fn media_filter_by_how_saved() {
    let mut shots = hybrid();
    for (n, shot) in shots.iter_mut().enumerate() {
        if n % 3 == 0 || shot.clip.favourite {
            shot.clip = shot.clip.clone().kind(ClipKind::Auto);
        }
    }
    let mut stage = start("media-filter", &shots, LibrarySettings::default());
    let filter = stage.harness.get_by_role_and_label(Role::Button, "Filter").rect();
    stage.click_at(filter.center(), PointerButton::Primary);
    stage.settle();
    // The facets of a game show once the game is picked.
    let game = stage.harness.get_by_role_and_label(Role::Button, "Game").rect();
    stage.click_at(game.center(), PointerButton::Primary);
    stage.settle();
    let cs2 = stage
        .harness
        .query_all_by_role(Role::MenuItemCheckBox)
        .find(|node| {
            node.accesskit_node().label().is_some_and(|label| label.starts_with("Counter-Strike 2"))
        })
        .expect("Counter-Strike 2 in the games")
        .rect();
    stage.click_at(cs2.center(), PointerButton::Primary);
    stage.settle();
    let saved_as = stage.harness.get_by_role_and_label(Role::Button, "Saved as").rect();
    stage.click_at(saved_as.center(), PointerButton::Primary);
    stage.settle();
    let auto = stage
        .harness
        .query_all_by_role(Role::MenuItemCheckBox)
        .find(|node| node.accesskit_node().label().is_some_and(|label| label.starts_with("Auto")))
        .expect("an Auto clips entry")
        .rect();
    stage.harness.event(Event::PointerMoved(auto.center()));
    stage.settle();
    shoot(&mut stage, "media-filter-saved-as");
    stage.click_at(auto.center(), PointerButton::Primary);
    stage.settle();
    stage.click_at(pos2(8.0, 880.0), PointerButton::Primary);
    stage.settle();
    shoot(&mut stage, "media-filter-auto-wall");
}
