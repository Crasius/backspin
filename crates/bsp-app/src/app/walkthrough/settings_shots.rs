//! The settings pages as offscreen shots: each page at 1440 by 900 (the page's top is the window's
//! title bar) on fixed sample data (`board_settings`), written only with `BSP_SHOTS` set
//! (`ui_theme::test_support::shots`; run them one at a time, `--test-threads=1`: two harnesses
//! rendering at once crashed wgpu here). Each test also pins the main rects to fixed values, so the
//! geometry holds without the pictures.
//!
//! The games' pictures are plain JPEGs of one colour each, written at test time into a Steam folder
//! in the walkthrough's temp folder: the same on every PC, and nothing of the user's Steam cache is
//! read. The clips folder is `C:\Users\you\Videos\Backspin`, a folder of a user this PC does not
//! have, so nothing reads or writes the user's clips; the drive's free space is the walkthroughs'
//! 612 GB (`World::parts`).
//!
//! Beside the pages, Detection's popover on the CS2 page is shot too; the activity log's dialog is
//! About's (`super::about_shots`). The CS2 page is shot in the light palette too, and THE FINALS'
//! page stands for a game without rounds, whose streak goes by a least count: a game page's rows
//! are the kinds the game declares, so they differ from game to game.

use std::fs;
use std::path::{Path, PathBuf};

use bsp_games::steam_app_id;
use bsp_ipc::Notice;
use bsp_model::control::{DeviceInfo, MicLevel};
use bsp_model::game::{GameId, GameIntegration, GameSource, SourceState, SourceStatus};
use bsp_model::settings::{RuleTable, Settings, Theme};
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use bsp_store::library::picture::{self, Moment, Stamp};
use bsp_store::library::view::{GameUsage, KindUsage};
use egui::accesskit::Role;
use egui::{Rect, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::{Stage, World};
use crate::app::nav::{Page, Section};

/// The shots' window.
const SIZE: Vec2 = vec2(1440.0, 900.0);
/// The page's left: the 228 px sidebar and the page head's 20 px padding.
const LEFT: f32 = 228.0 + 20.0;
/// The page title's middle: the page head's centre line, the 55 px above its line.
const TITLE_MIDDLE: f32 = 27.5;
/// The first line of groups: the 56 px head and the page's 24 px padding.
const FIRST_LINE: f32 = 56.0 + 24.0;
/// `1fr 1fr` with the 24 px gap in the 1172 px main column.
const COLUMN: f32 = 574.0;
const RIGHT: f32 = LEFT + COLUMN + 24.0;
const WIDTH: f32 = 1172.0;
/// The shots' clips folder.
const FOLDER: &str = r"C:\Users\you\Videos\Backspin";

fn secs(secs: i64) -> TimeSpan {
    TimeSpan::from_secs(secs)
}

/// Changes the auto clip rules of the registered game `game`, as its page does.
fn edit_rules(settings: &mut Settings, game: &str, change: impl FnOnce(&mut RuleTable)) {
    let game = bsp_games::by_id(&GameId::new(game)).expect("a registered game");
    settings.auto_clips.edit(&game.game_id(), game.events, change);
}

/// Turns on exactly the targets of `game` whose kinds' ids `on` names.
fn on_only(settings: &mut Settings, game: &str, on: &[&str]) {
    edit_rules(settings, game, |rules| {
        for target in rules.targets_mut() {
            target.enabled = on.contains(&target.def.id);
        }
    });
}

/// The shots' settings: the defaults with the microphone on, Counter-Strike 2 set up with its
/// targets, modes and fight rules, THE FINALS with three targets and League of Legends with two,
/// Dota 2 not set up.
fn board_settings() -> Settings {
    let mut settings = Settings::default();
    settings.storage.clips_folder = Some(PathBuf::from(FOLDER));
    settings.audio.microphone = true;
    let cs2 = GameId::new("cs2");
    settings.integrations.installed.insert(cs2.clone());
    for mode in bsp_games::by_id(&cs2).expect("CS2 is registered").switched_modes() {
        let on = matches!(mode.key, "competitive" | "wingman");
        settings.integrations.set_auto_clips_in(&cs2, mode, on);
    }
    // CS2 declares no Clutch or Assist kind, so its page has no such row; One-tap stays as it ships
    // (off), and there is no Bookmark row: the bookmark only marks.
    let targets = [
        ("multi_kill", true, 12, 4),
        ("headshot", true, 10, 3),
        ("kill", false, 10, 3),
        ("round_win", true, 15, 4),
        ("match_win", true, 20, 5),
        ("death", false, 10, 3),
    ];
    edit_rules(&mut settings, "cs2", |rules| {
        for (id, enabled, before, after) in targets {
            let target = rules.target_mut(id).expect("CS2's target");
            target.enabled = enabled;
            (target.pre_roll, target.post_roll) = (secs(before), secs(after));
            if let Some(streak) = target.streak.as_mut() {
                streak.set_tier(2, false);
            }
        }
        (rules.fight_span, rules.watch, rules.cooldown) = (secs(90), secs(30), secs(0));
        rules.daily_budget = ByteSize::from_gib(20);
    });
    on_only(&mut settings, "the-finals", &["kill", "assist", "revive"]);
    on_only(&mut settings, "league-of-legends", &["kill", "multi_kill"]);
    settings
}

/// A Steam folder in `root` with a header and a hero for each set-up game Steam sells, each a JPEG
/// of its own colour at Steam's sizes (`bsp_store::steam::SteamArt`): the same files on every PC,
/// never the user's Steam cache.
fn steam_pictures(root: &Path) -> PathBuf {
    let folder = root.join("steam");
    let games = [("cs2", [214, 150, 40]), ("the-finals", [200, 40, 60]), ("dota-2", [150, 30, 30])];
    for (game, rgb) in games {
        let Some(app) = steam_app_id(&GameId::new(game)) else { continue };
        let to = folder.join("appcache").join("librarycache").join(app.to_string());
        for (name, size) in [("header.jpg", (460, 215)), ("library_hero.jpg", (1920, 620))] {
            jpeg(&to.join(name), size, rgb);
        }
    }
    folder
}

/// A JPEG of `width` by `height` in one colour at `file`.
fn jpeg(file: &Path, (width, height): (u32, u32), rgb: [u8; 3]) {
    let pixels: Vec<u8> = (0..width * height).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect();
    let moment = Moment { at: TimeSpan::ZERO, earliest: TimeSpan::ZERO };
    let bytes = picture::encode(width, height, &pixels, Stamp { moment, video_bytes: 0 }).unwrap();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, bytes).unwrap();
}

/// The app on the shots' settings at 1440 by 900, with what the recorder would tell: the headset as
/// the default microphone at 46 %, Counter-Strike 2's state, and the library's use.
fn start(name: &str) -> Stage {
    let world = World::new(name);
    world.write_settings(&board_settings());
    world.recorder.serve();
    let mut parts = world.parts();
    parts.steam = Some(steam_pictures(&world.scratch.root));
    let mut stage = world.start_with(parts);
    stage.harness.set_size(SIZE);
    stage.settle();
    let cs2 = GameId::new("cs2");
    let page = &mut stage.harness.state_mut().settings;
    let headset =
        DeviceInfo { id: "headset".to_owned(), name: "Headset".to_owned(), is_default: true };
    page.on_notice(&Notice::AudioDevices(vec![headset]));
    page.on_notice(&Notice::MicLevel(MicLevel::from_peak(0.024)));
    let source = SourceStatus {
        source: GameSource::LocalApiPush,
        state: SourceState::NotRunning,
        last_event: None,
    };
    let integration =
        GameIntegration { game: cs2.clone(), auto_clips: true, sources: vec![source] };
    page.on_notice(&Notice::Integrations(vec![integration]));
    let gib = |gib| KindUsage { count: 1, bytes: ByteSize::from_gib(gib) };
    let none = KindUsage::default();
    let usage =
        GameUsage { game: cs2, manual: none, auto: gib(38), recording: gib(36), export: none };
    page.set_usage(&[usage]);
    stage.harness.run();
    stage
}

/// Waits for the games' pictures and the drive's free space, then writes the shot `board`.
fn shoot(stage: &mut Stage, board: &str) {
    stage.until("the pictures and the free space", |app| !app.settings.is_loading());
    stage.harness.run();
    if let Some(path) = shots::save(&mut stage.harness, board).unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
}

fn rect(stage: &Stage, role: Role, label: &str) -> Rect {
    stage.harness.get_by_role_and_label(role, label).rect()
}

/// `rect`'s left, top and width are the expected ones, within 1 px.
fn at(rect: Rect, (left, top, width): (f32, f32, f32), what: &str) {
    let close = |a: f32, b: f32| (a - b).abs() <= 1.0;
    assert!(
        close(rect.left(), left) && close(rect.top(), top) && close(rect.width(), width),
        "{what}: {rect:?}, expected ({left}, {top}) {width} wide"
    );
}

#[test]
fn the_settings_pages_render_as_their_boards() {
    let mut stage = start("settings-shots");
    let pages = [
        (Section::Recording, "settings-recording", ["Video", "Replay buffer"]),
        (Section::Audio, "set-audio", ["Tracks", "Quality"]),
        (Section::Keys, "set-keys", ["Clips", "Recording"]),
        (Section::Storage, "set-storage", ["Clips folder", "Space"]),
        (Section::General, "set-general", ["App", "Library"]),
    ];
    for (section, board, [left, right]) in pages {
        stage.open(Page::Settings(section));
        let title = rect(&stage, Role::Heading, section.label());
        head_title(title, board);
        at(rect(&stage, Role::Label, left), (LEFT, FIRST_LINE, COLUMN), board);
        at(rect(&stage, Role::Label, right), (RIGHT, FIRST_LINE, COLUMN), board);
        shoot(&mut stage, board);
        controls_at_the_boards_rows(&stage, section);
        if section == Section::Storage {
            let head = rect(&stage, Role::Label, "612 GB free on this drive.");
            at(
                head,
                (LEFT + 1.0, FIRST_LINE + 18.0 + 8.0 + 1.0, COLUMN - 2.0),
                "the folder's head",
            );
            assert!(
                stage.harness.query_by_role_and_label(Role::Label, FOLDER).is_some(),
                "{FOLDER}"
            );
        }
    }
    stage.open(Page::Settings(Section::Audio));
    let meter = stage.harness.get_by_role_and_label(Role::Meter, "Microphone level");
    let level = meter.accesskit_node().numeric_value().map(f64::round);
    assert_eq!(level, Some(46.0), "the shots' 46 %");
}

/// `rect`'s top is `top` to the pixel.
fn top_at(rect: Rect, top: f32, what: &str) {
    assert!((rect.top() - top).abs() <= 0.5, "{what}: {rect:?}, expected top {top}");
}

/// A page title in the page head: at the page's left, on the head's centre line.
fn head_title(title: Rect, what: &str) {
    let is_placed =
        (title.left() - LEFT).abs() <= 0.5 && (title.center().y - TITLE_MIDDLE).abs() <= 0.5;
    assert!(is_placed, "{what}: the title {title:?} in the page head");
}

/// The controls of the rows after a card's first stand on their rows' line (inside the row's
/// 56, under the 56 px page head), the key caps read and measure as intended, the sidebar's search
/// words start after the library search's 15 px magnifier.
fn controls_at_the_boards_rows(stage: &Stage, section: Section) {
    let search = rect(stage, Role::TextInput, "Search settings");
    assert!((search.left() - 47.0).abs() <= 0.5, "the search's words at 47: {search:?}");
    match section {
        Section::Recording => {
            top_at(rect(stage, Role::RadioButton, "30"), 179.0, "Frame rate, a second row");
            top_at(rect(stage, Role::ComboBox, "Resolution"), 232.0, "Resolution, a third row");
            top_at(rect(stage, Role::ComboBox, "Graphics card"), 616.0, "Graphics card");
        }
        Section::Audio => {
            // The level bar's 6 over its caption's 15 line (`.mu`), 5 apart.
            top_at(rect(stage, Role::Meter, "Microphone level"), 382.5, "the level bar");
            top_at(rect(stage, Role::Label, "Good level"), 393.5, "the level's caption");
        }
        Section::Keys => {
            let short = stage.harness.get_by_role_and_label(Role::Button, "Save short clip");
            assert_eq!(short.value().as_deref(), Some("Shift + F8"), "the spaced plus");
            at(short.rect(), (721.0, 212.0, 84.0), "Shift + F8");
            let buffer = rect(stage, Role::Button, "Replay buffer on or off");
            at(buffer, (1325.0, 212.0, 78.0), "Ctrl + F9");
        }
        Section::General => {
            let dark = rect(stage, Role::RadioButton, "Dark");
            top_at(dark, 179.0, "Theme, a second row");
            assert!((dark.left() - 651.0).abs() <= 0.5, "Dark: {dark:?}");
        }
        _ => {}
    }
}

/// The Games page's tiles: the games with auto clips, then the slot that adds a game.
const GAME_TILES: [&str; 12] = [
    "Counter-Strike 2",
    "THE FINALS",
    "Battlefield 6",
    "VALORANT",
    "Apex Legends",
    "Overwatch",
    "League of Legends",
    "Deadlock",
    "Dota 2",
    "KovaaK's",
    "Aimlabs",
    "Add a game",
];

#[test]
fn the_games_pages_render_as_their_boards() {
    let mut stage = start("games-shots");
    stage.open(Page::Settings(Section::Games));
    let tile = stage
        .harness
        .query_all_by_role(Role::Button)
        .find(|node| {
            let label = node.accesskit_node().label();
            label.is_some_and(|label| label.starts_with("Counter-Strike 2, "))
        })
        .expect("a tile for Counter-Strike 2");
    tile.click();
    stage.settle();
    // The CS2 page: its head row is the page head, so the banner (120 inside its 1 px line: 122)
    // opens the page, then `2fr 1fr` 20 under it with the 24 px gap.
    let banner = rect(&stage, Role::Image, "Counter-Strike 2's banner");
    at(banner, (LEFT, FIRST_LINE, WIDTH), "the banner");
    assert_eq!(banner.height(), 122.0, "the banner's height: {banner:?}");
    let below = banner.bottom() + 20.0;
    let (targets, side) = ((WIDTH - 24.0) * 2.0 / 3.0, (WIDTH - 24.0) / 3.0);
    at(rect(&stage, Role::Label, "Clip targets"), (LEFT, below, targets), "Clip targets");
    let modes = (LEFT + targets + 24.0, below, side);
    at(rect(&stage, Role::Label, "Match modes"), modes, "Match modes");
    // The last fight row's dropdown, a row's 170 at the card's 16 px padding: the page ends in the
    // 900.
    let per_day = rect(&stage, Role::ComboBox, "Auto clips per day");
    at(per_day, (LEFT + WIDTH - 16.0 - 170.0, per_day.top(), 170.0), "Auto clips per day");
    assert!(per_day.bottom() <= SIZE.y, "the page ends in the 900: {per_day:?}");
    // The pill inside the banner's 1 px line and 24 of padding: its switch ends 15 before that.
    let pill = rect(&stage, Role::Switch, "Auto clips in this game");
    let end = banner.right() - 1.0 - 24.0 - 15.0;
    assert!((pill.right() - end).abs() <= 0.5, "the pill's switch: {pill:?}");
    assert!(stage.harness.query_by_role_and_label(Role::Switch, "Other modes").is_none());
    assert!(stage.harness.query_by_role_and_label(Role::Label, "Detection").is_none(), "no card");
    // The rows are the kinds the game declares, in its order, and no Bookmark; the recorder's
    // status names none of them.
    let declared = bsp_games::by_id(&GameId::new("cs2")).expect("CS2 is registered").events;
    let tops: Vec<f32> =
        declared.iter().map(|def| rect(&stage, Role::Label, def.words.one).top()).collect();
    assert!(tops.is_sorted_by(|above, below| above < below), "declared order: {tops:?}");
    assert!(stage.harness.query_by_role_and_label(Role::Switch, "Bookmark On").is_none());
    let first = rect(&stage, Role::Switch, "Multi-kill On");
    let last = rect(&stage, Role::Switch, "Death On");
    // The switch column (40 wide) inside the targets' card, and its settings rows of 56.
    let is_in_card = (first.width() - 40.0).abs() < 0.01 && first.right() < LEFT + targets;
    assert!(is_in_card, "the On column: {first:?}");
    #[expect(clippy::cast_precision_loss, reason = "seven kinds")]
    let rows = (declared.len() - 1) as f32;
    let row = ui_theme::theme::tokens::SETTINGS_ROW;
    assert!((last.top() - first.top() - rows * row).abs() <= 0.5, "56 px rows: {last:?}");
    shoot(&mut stage, "set-game-cs2");
    ui_theme::theme::activate(&stage.harness.ctx, Theme::Light);
    stage.harness.run();
    shoot(&mut stage, "set-game-cs2-light");
    ui_theme::theme::activate(&stage.harness.ctx, Theme::Dark);
    stage.harness.run();
    detection_shot(&mut stage, banner);
    stage.harness.get_by_role_and_label(Role::Link, "Back to Games").click();
    stage.settle();
    no_rounds_shot(&mut stage);
    gallery_shot(&mut stage);
}

/// The Games page: the gallery of the games with auto clips, three tiles to a line, 24 apart, under
/// the title.
fn gallery_shot(stage: &mut Stage) {
    head_title(rect(stage, Role::Heading, "Games"), "Games");
    let tile = (WIDTH - 2.0 * 24.0) / 3.0;
    let tiles = stage.harness.query_all_by_role(Role::Button).filter_map(|node| {
        let label = node.accesskit_node().label()?;
        let name = label.split(", ").next()?.to_owned();
        Some((name, node.rect()))
    });
    let tiles: Vec<(String, Rect)> = tiles.filter(|(_, rect)| rect.width() > 300.0).collect();
    let names: Vec<&str> = tiles.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, GAME_TILES);
    for (index, (name, rect)) in tiles.iter().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "twelve tiles")]
        let (line, column) = ((index / 3) as f32, (index % 3) as f32);
        let left = LEFT + column * (tile + 24.0);
        let top = FIRST_LINE + line * (rect.height() + 24.0);
        at(*rect, (left, top, tile), name);
    }
    shoot(stage, "set-games");
}

/// THE FINALS' page: a game without rounds, whose streak row shows the least count in the
/// Condition column where CS2's shows its tiers; then back to the gallery.
fn no_rounds_shot(stage: &mut Stage) {
    let tile = stage
        .harness
        .query_all_by_role(Role::Button)
        .find(|node| {
            let label = node.accesskit_node().label();
            label.is_some_and(|label| label.starts_with("THE FINALS, "))
        })
        .expect("a tile for THE FINALS");
    tile.click();
    stage.settle();
    let fewer = rect(stage, Role::Button, "One kill fewer");
    let before = rect(stage, Role::ComboBox, "Multi-kill Before");
    // The Condition column starts 232 + 16 before the Before column, as the tiers do.
    assert!((before.left() - 248.0 - fewer.left()).abs() <= 2.0, "{fewer:?} before {before:?}");
    assert!(stage.harness.query_by_role_and_label(Role::Button, "2K").is_none(), "no tiers");
    shoot(stage, "set-game-the-finals");
    stage.harness.get_by_role_and_label(Role::Link, "Back to Games").click();
    stage.settle();
}

/// The banner's (i) after the source chips, and the list of how the game's clips are made
/// under it; the integration port is not on a game's page (it sits in the gallery's head).
fn detection_shot(stage: &mut Stage, banner: Rect) {
    const HOW_MADE: &str = "How clips are made in Counter-Strike 2";
    let info = rect(stage, Role::Button, HOW_MADE);
    assert_eq!(info.width(), 28.0, "a 28 px square");
    assert!(banner.contains_rect(info), "in the banner");
    stage.harness.get_by_role_and_label(Role::Button, HOW_MADE).click();
    stage.settle();
    let source = rect(stage, Role::ListItem, "Game events: On");
    assert!(source.top() > info.bottom(), "the list opens under its button: {source:?}");
    assert!(stage.harness.query_by_role_and_label(Role::Label, "Integration port").is_none());
    shoot(stage, "set-game-cs2-detection");
    stage.harness.key_press(egui::Key::Escape);
    stage.settle();
    assert!(stage.harness.query_by_role_and_label(Role::ListItem, "Game events: On").is_none());
}

/// Each game's auto clip page, from the Games gallery, as `media-auto-<n>-<game>` (`BSP_SHOTS`).
#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn media_every_games_auto_clip_page() {
    if !super::shots_on() {
        return;
    }
    let mut stage = start("media-auto");
    for (n, game) in GAME_TILES.iter().take(GAME_TILES.len() - 1).enumerate() {
        stage.open(Page::Settings(Section::Games));
        let prefix = format!("{game}, ");
        let tile = stage.harness.query_all_by_role(Role::Button).find(|node| {
            node.accesskit_node().label().is_some_and(|label| label.starts_with(&prefix))
        });
        // By the keyboard: a tile below the fold scrolls into view as it takes the focus.
        tile.unwrap_or_else(|| panic!("a tile for {game}")).focus();
        stage.settle();
        stage.harness.key_press(egui::Key::Enter);
        stage.settle();
        let banner = format!("{game}'s banner");
        assert!(stage.harness.query_by_role_and_label(Role::Image, &banner).is_some(), "{game}");
        let slug: String = game
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        shoot(&mut stage, &format!("media-auto-{n:02}-{slug}"));
        stage.harness.get_by_role_and_label(Role::Link, "Back to Games").click();
        stage.settle();
    }
}
