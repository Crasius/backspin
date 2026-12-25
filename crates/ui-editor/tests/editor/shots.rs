//! The stage's shots (rule ui, Acceptance): the Viewer and Trim with the sample data at 1440 by
//! 932, 1440 by 900 under the room of the 32 px caption strip (the app's frame draws the strip,
//! this crate does not). Each shot is also a walkthrough that pins the main parts' rects: Trim's at
//! fixed values, the Viewer's where the overlay stands them, so the geometry holds without the
//! pictures.
//!
//! With `BSP_SHOTS` set, `ui_theme::test_support::shots` writes the PNGs, and the tests read the
//! picture's corners back from them. Video frames from GL callbacks do not render offscreen: the
//! sample pictures (`ui_editor::test_support`: the fixture stills) stand in for the picture and the
//! filmstrip's cells (read only); flat grey where one is missing.
//!
//! The sample data says "3 kills, 2 headshots", although its five moments count four kills: the
//! stage is told those words. The full-screen shots (`full_shots`) open the same clip on their own
//! screens with [`board_at`].

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bsp_media::test_support::{TempDir, frames};
use bsp_model::clip::tags::TagIndex;
use bsp_model::clip::{AudioTrackKind, Trim};
use bsp_model::collection::{ClipFilter, Collections};
use bsp_model::time::{Clock, ManualClock, TimeSpan, Timestamp};
use bsp_store::library::ClipEntry;
use bsp_testkit::Watchdog;
use egui::accesskit::Role;
use egui::{
    Color32, ColorImage, Key, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_base::runtime::ColdTier;
use ui_editor::strips::{self, StripImage, StripKey};
use ui_editor::test_support;
use ui_editor::{Labels, Mode, Neighbour, OpenClip, Playback, TrackLevel};
use ui_player::{Picture, Speed, Surface};
use ui_theme::test_support::clip_audit::{self, MINIMUM_WINDOW, Window};
use ui_theme::test_support::shots;
use ui_widgets::controls::filmstrip;
use ui_widgets::markers::{self, Mark};

use crate::DEADLINE;
use crate::fixture;
use crate::rig::{BOARD, Rig, Setup};

/// The caption strip's room above the stage.
pub(crate) const CAPTION: f32 = 32.0;
/// The cells' size at one pixel per point: the popup's 256 by 144.
const CELL: (u32, u32) = (256, 144);
/// The shots' picture (`hero`) and cells (`frames`), as indexes of the sixteen pictures.
const HERO: usize = 15;
const CELLS: [usize; 16] = [15, 4, 13, 2, 5, 0, 14, 6, 7, 8, 9, 10, 11, 12, 3, 1];
/// The shots' events (`Saved by`, Trim's header).
pub(crate) const EVENTS: &str = "3 kills, 2 headshots";

/// The sixteen sample pictures (`ui_editor::test_support`), flat grey where one is missing.
fn pictures() -> Vec<image::RgbaImage> {
    let grey = || image::RgbaImage::from_pixel(1280, 720, image::Rgba([72, 72, 78, 255]));
    let folder = test_support::picture_folder();
    (0..16)
        .map(|n| {
            let path = folder.as_deref().and_then(|folder| test_support::board_picture(folder, n));
            path.and_then(|path| image::open(path).ok()).map_or_else(grey, |image| image.to_rgba8())
        })
        .collect()
}

/// A [`Surface`] that paints a stand-in frame where the player's picture goes.
struct PictureSurface {
    picture: Option<ColorImage>,
    texture: Option<TextureHandle>,
    has_picture: bool,
}

impl PictureSurface {
    fn new(frame: &image::RgbaImage) -> Self {
        let size = [frame.width() as usize, frame.height() as usize];
        let picture = ColorImage::from_rgba_unmultiplied(size, frame.as_raw());
        Self { picture: Some(picture), texture: None, has_picture: false }
    }
}

impl Surface for PictureSurface {
    fn show(&mut self, painter: &Painter, rect: Rect, upload: Option<Picture>) {
        self.has_picture |= upload.is_some();
        if let Some(picture) = self.picture.take() {
            let texture =
                painter.ctx().load_texture("shot picture", picture, TextureOptions::LINEAR);
            self.texture = Some(texture);
        }
        if let Some(texture) = &self.texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture.id(), rect, uv, Color32::WHITE);
        }
    }

    fn release(&mut self, _painter: &Painter) {
        self.has_picture = false;
    }

    fn release_again(&mut self, _painter: &Painter) {}

    fn has_picture(&self) -> bool {
        self.has_picture
    }
}

/// The strip's sixteen cells from the stand-in frames, in the shots' order.
fn strip_image(frames: &[image::RgbaImage]) -> StripImage {
    let cells: Vec<bsp_media::RgbaImage> = CELLS
        .iter()
        .map(|index| {
            let frame = image::DynamicImage::ImageRgba8(frames[*index].clone());
            let cell = frame.resize_to_fill(CELL.0, CELL.1, image::imageops::FilterType::Triangle);
            let cell = cell.to_rgba8();
            bsp_media::RgbaImage {
                width: cell.width(),
                height: cell.height(),
                pixels: cell.into_raw(),
            }
        })
        .collect();
    StripImage::join(&cells).unwrap()
}

/// A shot's stage: the sample clip open in `mode` with `trim` saved, 12th of 418, the sample levels
/// (game 80 %, microphone 55 %, listening 70 %), the strip from the stand-in frames. The second
/// value holds the strip's disk tier for the test's length; the moments are of `moments`' kinds at
/// the sample clip's times.
fn board(name: &str, mode: Mode, trim: Option<Trim>, moments: [&str; 5]) -> (Rig, TempDir) {
    board_at(name, (mode, trim), moments, (BOARD, CAPTION))
}

/// [`board`] on a stage of `size` with `top` of room above it (the full-screen shots: their
/// screens, no caption strip).
pub(crate) fn board_at(
    name: &str,
    (mode, trim): (Mode, Option<Trim>),
    moments: [&str; 5],
    (size, top): (Vec2, f32),
) -> (Rig, TempDir) {
    let entry = |dir: &Path| fixture::board_clip_of(dir, 21, trim, moments);
    board_with(name, mode, (&entry, Some(EVENTS)), (size, top))
}

/// Writes a shot's clip into the folder it is given.
pub(crate) type EntryIn<'a> = &'a dyn Fn(&Path) -> ClipEntry;

/// [`board_at`] with the clip `entry` writes into the rig's folder, told the events' words
/// `events` or left with the clip's own.
pub(crate) fn board_with(
    name: &str,
    mode: Mode,
    (entry, events): (EntryIn<'_>, Option<&str>),
    (size, top): (Vec2, f32),
) -> (Rig, TempDir) {
    board_in(name, mode, (entry, events), (size, top, false))
}

/// [`board_with`] in the light palette when `is_light`.
pub(crate) fn board_in(
    name: &str,
    mode: Mode,
    (entry, events): (EntryIn<'_>, Option<&str>),
    (size, top, is_light): (Vec2, f32, bool),
) -> (Rig, TempDir) {
    let frames = pictures();
    let cold_dir = TempDir::new(&format!("{name}-cold"));
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(Timestamp::from_hns(0), fixture::NOW));
    let cold = Arc::new(ColdTier::open(cold_dir.path().to_path_buf(), 1, 1 << 28, clock).unwrap());
    let setup = Setup {
        surface: Some(Box::new(PictureSurface::new(&frames[HERO]))),
        cold: Some(Arc::clone(&cold)),
        top,
        is_light,
        ..Setup::labels(Labels::Off)
    };
    let mut rig = Rig::new(name, size, setup);
    let entry = entry(rig.dir.path());
    let key = StripKey::of(&entry, strips::pixel_height(1.0));
    cold.write(key.cold_key(), strip_image(&frames).encode());
    assert!(cold.flush(Duration::from_secs(10)), "the strip on disk");
    let neighbour = |name: &str, id: u128| Neighbour {
        entry: fixture::clip_entry(rig.dir.path(), name, id),
        here: true,
        title: name.to_owned(),
    };
    let (previous, next) = (neighbour("Round 11", 22), neighbour("Round 13", 23));
    let level = |kind, volume| TrackLevel { kind, volume, muted: false };
    let levels = vec![level(AudioTrackKind::Game, 0.8), level(AudioTrackKind::Microphone, 0.55)];
    rig.editor().set_levels(levels);
    let playback =
        Playback { volume: 0.7, muted: false, speed: Speed::NORMAL, snap: true, loops: false };
    rig.editor().set_playback(playback);
    rig.editor().enter(mode);
    rig.open_clip(OpenClip {
        entry,
        title: "Triple on B site".to_owned(),
        previous: Some(previous),
        next: Some(next),
        place: Some((12, 418)),
    });
    if let Some(events) = events {
        rig.editor().tell_events(events);
    }
    rig.settle("the three strips", |shell| shell.editor().held_strips() == 3);
    (rig, cold_dir)
}

/// Seeks to 21.3 s (0:21 at 38 %) with a click on the strip and takes the pointer away.
pub(crate) fn to_the_boards_playhead(rig: &mut Rig) {
    rig.click_at(rig.strip_at(21.31 / 56.0));
    rig.settle_on(639);
    rig.harness.remove_cursor();
    rig.harness.run_steps(2);
}

/// Asserts `rect` at `(x, y, width, height)`, `y` below the caption strip, within a point.
#[track_caller]
fn at(rect: Rect, (x, y, width, height): (f32, f32, f32, f32), what: &str) {
    let board = Rect::from_min_size(pos2(x, y + CAPTION), vec2(width, height));
    let near = (rect.min - board.min).length() <= 1.0 && (rect.max - board.max).length() <= 1.0;
    assert!(near, "{what}: {rect:?}, expected {board:?}");
}

fn rect_of(rig: &Rig, role: Role, name: &str) -> Rect {
    rig.harness.get_by_role_and_label(role, name).rect()
}

fn popup(rig: &Rig) -> Option<(String, Rect)> {
    let mut tooltips = rig.harness.query_all_by_role(Role::Tooltip);
    tooltips.find_map(|node| Some((node.accesskit_node().label()?, node.rect())))
}

/// The two cards share a top and bottom edge, with the chevrons beside the picture.
fn overlay_grid(rig: &Rig) {
    let places = rig.places();
    let around = places.around;
    assert!(around.is_wide);
    at(places.aside, (1076.0, 104.0, 348.0, 701.0), "the separate details card");
    assert_eq!(around.card.y_range(), places.aside.y_range());
    let ratio = places.picture.width() / places.picture.height();
    assert!((ratio - 16.0 / 9.0).abs() < 0.01, "the picture 16:9: {:?}", places.picture);
    assert!(around.previous.right() <= around.card.left(), "{:?}", around.previous);
    assert!(around.next.left() >= around.card.right(), "{:?}", around.next);
    assert!(around.hint.top() >= around.card.bottom() - 0.5, "{:?}", around.hint);
}

/// Trim's grid.
fn grid(rig: &Rig) {
    let places = rig.places();
    at(places.head, (0.0, 0.0, 1440.0, 56.0), "the header");
    at(places.picture, (16.0, 72.0, 1140.0, 641.0), "the picture panel");
    at(places.aside, (1168.0, 72.0, 256.0, 641.0), "the side panel");
    at(places.bottom, (16.0, 725.0, 1408.0, 159.0), "the bottom panel");
    at(places.strip, (31.0, 736.0, 1378.0, 86.0), "the filmstrip");
    at(places.controls, (31.0, 830.0, 1378.0, 43.0), "the control row");
}

/// The colour at `(x, y)` of `shot`.
fn pixel(shot: &image::RgbaImage, (x, y): (u32, u32)) -> Color32 {
    let [red, green, blue, _] = shot.get_pixel(x, y).0;
    Color32::from_rgb(red, green, blue)
}

/// Saves the shot `name`, if shots are on, and checks the picture's corners in it: the page's
/// ground (the card's, in the Viewer) in the corner pixels of the picture panel's inside, where a
/// square picture would show, the picture 8 further in on the diagonal, inside the 9 px curve;
/// and the picture up to the panel's line at both sides. The shot, for the caller's own pixel
/// checks.
fn save(rig: &mut Rig, name: &str) -> Option<image::RgbaImage> {
    let path = shots::save(&mut rig.harness, name).unwrap()?;
    println!("shot {}", path.display());
    let shot = image::open(&path).unwrap().to_rgba8();
    let ground = ui_theme::theme::palette(&rig.harness.ctx).frame;
    let pixel = |at: (u32, u32)| pixel(&shot, at);
    let panel = rig.places().picture;
    let (left, top) = pixel_under(panel.min + vec2(1.0, 1.0));
    let (right, bottom) = pixel_under(panel.max - vec2(2.0, 2.0));
    for (x, y, inside) in [
        (left, top, (left + 8, top + 8)),
        (right, top, (right - 8, top + 8)),
        (left, bottom, (left + 8, bottom - 8)),
        (right, bottom, (right - 8, bottom - 8)),
    ] {
        assert_eq!(pixel((x, y)), ground, "{name}: the picture's corner at {x}, {y} is round");
        assert_ne!(pixel(inside), ground, "{name}: the picture at {inside:?}");
    }
    // The picture covers the panel's inside to its line: no column of the panel's fill at either
    // side.
    let fill = ui_theme::theme::palette(&rig.harness.ctx).panel;
    let middle = pixel_under(panel.center()).1;
    for x in [left, right] {
        for y in [middle - 150, middle, middle + 150] {
            assert_ne!(pixel((x, y)), fill, "{name}: the panel's fill at {x}, {y}");
        }
    }
    Some(shot)
}

/// Show the assigned chips, quick suggestions, manual folders and a matching rule together.
fn with_organization(rig: &mut Rig) {
    let clock = ManualClock::new(Timestamp::from_hns(0), fixture::NOW);
    let mut entry = rig.shell().editor().clip().unwrap().clone();
    let mut tree = Collections::default();
    let highlights = tree.create(&clock, "Highlights", None).unwrap();
    entry.sidecar.collections.push(highlights);
    tree.create(&clock, "Clutch plays", None).unwrap();
    tree.create(&clock, "Weekly picks", None).unwrap();
    let auto = tree.create(&clock, "CS2 rounds", None).unwrap();
    let filter = ClipFilter { games: vec![entry.sidecar.game.clone()], ..ClipFilter::default() };
    tree.set_filter(auto, Some(filter)).unwrap();
    let other = ["clutch", "headshot", "entry"].map(str::to_owned);
    let tags = TagIndex::new([entry.sidecar.tags.as_slice(), other.as_slice()]);
    rig.editor().set_organizer(Arc::new(tags), Some(Arc::new(tree)), &entry, true);
    rig.harness.run_steps(3);
    let automatic = rig.harness.get_by_role_and_label(Role::CheckBox, "CS2 rounds");
    assert!(automatic.accesskit_node().is_disabled());
    assert!(rig.harness.query_by_role_and_label(Role::Button, "+ clutch").is_some());
}

/// All the sections share the space between the facts and the file actions. On a
/// short screen the wheel moves that column, and a search returns to the same spot.
#[test]
fn the_viewer_uses_the_height_of_the_card_and_scrolls_only_the_details() {
    let _watchdog = Watchdog::new("viewer details", DEADLINE);
    for (tone, light) in [("dark", false), ("light", true)] {
        let entry = |dir: &Path| {
            let entry = fixture::board_clip(dir, 21, None);
            fixture::add_input(&entry, 56, 7);
            entry
        };
        let (mut rig, _cold) = board_in(
            &format!("shot-details-{tone}"),
            Mode::Viewer,
            (&entry, Some(EVENTS)),
            (vec2(2560.0, 1440.0), CAPTION, light),
        );
        with_organization(&mut rig);
        to_the_boards_playhead(&mut rig);
        let rows = [
            (Role::Label, "Size: 412\u{a0}MB"),
            (Role::Heading, "Overlay"),
            (Role::Button, "All Tags"),
            (Role::Button, "All Collections"),
            (Role::Heading, "Moments"),
            (Role::Button, "Jump to the kill at 0:12"),
            (Role::Button, "Jump to the headshot at 0:17"),
            (Role::Button, "Jump to the kill at 0:26"),
            (Role::Button, "Jump to the headshot at 0:32"),
            (Role::Button, "Jump to the round won at 0:40"),
            (Role::Heading, "Listening mix"),
            (Role::Slider, "Microphone volume"),
            (Role::Button, "Export"),
        ];
        let mut top = rig.places().aside.top();
        for (role, label) in rows {
            let row = rect_of(&rig, role, label);
            assert!(rig.places().aside.contains_rect(row) && row.top() >= top, "{label}: {row:?}");
            top = row.bottom();
        }
        check_detail_spacing(&rig);
        shots::save(&mut rig.harness, &format!("Viewer-tall-{tone}")).unwrap();
        rig.press(Key::C);
        rig.settle_on_label("Done Collections");
        let choice = rect_of(&rig, Role::CheckBox, "Highlights");
        assert!(choice.height() >= 44.0, "search keeps the same target size");
        shots::save(&mut rig.harness, &format!("Viewer-picker-{tone}")).unwrap();
        rig.press(Key::Escape);
        rig.settle_on_label("Listening mix");
        let small = Window { size: MINIMUM_WINDOW.into(), pixels_per_point: 1.25 };
        clip_audit::resize(&mut rig.harness, small);
        shots::save(&mut rig.harness, &format!("Viewer-small-{tone}")).unwrap();
        scroll_details(&mut rig, tone);
    }
}

fn check_detail_spacing(rig: &Rig) {
    let mouse = rect_of(rig, Role::ComboBox, "Mouse look");
    let keys = rect_of(rig, Role::ComboBox, "Keys look");
    let assigned = rect_of(rig, Role::Label, "mirage");
    let field = rect_of(rig, Role::Button, "Find or create a tag");
    let suggestion = rect_of(rig, Role::Button, "+ clutch");
    let collections = rect_of(rig, Role::Button, "All Collections");
    for (above, below) in [(mouse, keys), (assigned, field), (field, suggestion)] {
        assert!(below.top() - above.bottom() >= 12.0, "controls too close: {above:?} {below:?}");
    }
    assert!(collections.top() - suggestion.bottom() >= 28.0, "separate the two groups");
    let folder = rect_of(rig, Role::CheckBox, "Highlights");
    let moment = rect_of(rig, Role::Button, "Jump to the kill at 0:12");
    let game = rect_of(rig, Role::Switch, "Game");
    let mic = rect_of(rig, Role::Switch, "Microphone");
    assert!(folder.height() >= 44.0 && moment.height() >= 44.0);
    assert!(mic.center().y - game.center().y >= 44.0);
}

fn scroll_details(rig: &mut Rig, tone: &str) {
    let fixed = |rig: &Rig| {
        [
            rect_of(rig, Role::TextInput, "Clip name"),
            rect_of(rig, Role::Label, "Size: 412\u{a0}MB"),
            rect_of(rig, Role::Button, "Export"),
            rig.places().picture,
        ]
    };
    let before = fixed(rig);
    let mouse = rect_of(rig, Role::ComboBox, "Mouse look");
    assert!(mouse.bottom() < before[2].top(), "the first dropdown stays above Export");
    let mix = |rig: &Rig| rect_of(rig, Role::Slider, "Microphone volume");
    assert!(mix(rig).top() > before[2].bottom(), "the mix starts below the fold");
    rig.harness.hover_at(rig.places().aside.center());
    rig.harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -1600.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    });
    rig.settle_tree("scroll down to the microphone", |tree| {
        tree.get_by_role_and_label(Role::Slider, "Microphone volume").rect().bottom()
            < before[2].top()
    });
    let bottom = mix(rig);
    assert_eq!(fixed(rig), before);
    let heading = rect_of(rig, Role::Heading, "Listening mix");
    assert!(heading.top() > before[1].bottom() && bottom.top() > heading.bottom());
    shots::save(&mut rig.harness, &format!("Viewer-scrolled-{tone}")).unwrap();
    rig.press(Key::C);
    rig.settle_tree("collection search has focus", |tree| {
        tree.get_by_role_and_label(Role::TextInput, "Find or create a collection").is_focused()
    });
    let field = rect_of(rig, Role::TextInput, "Find or create a collection");
    assert!(field.top() > before[1].bottom() && field.bottom() < before[2].top());
    rig.press(Key::Escape);
    rig.settle_on_label("Listening mix");
    assert_eq!(mix(rig), bottom, "the search kept the scroll position");
}

#[test]
fn the_viewer_board_and_its_popup() {
    let _watchdog = Watchdog::new("viewer board", DEADLINE);
    let (mut rig, _cold) = board("shot-viewer", Mode::Viewer, None, fixture::BOARD_KINDS);
    with_organization(&mut rig);
    to_the_boards_playhead(&mut rig);
    rig.press(Key::Space);
    rig.harness.run_steps(2);
    overlay_grid(&rig);
    save(&mut rig, "Viewer-idle");
    // The shot shows the strip's popup too: the dwell, then the popup's first frame, which egui
    // lays out unseen.
    rig.harness.hover_at(rig.strip_at(0.58));
    rig.harness.run_steps(4);
    let (words, rect) = popup(&rig).expect("the popup after the dwell");
    assert_eq!(words, "0:32, Headshot");
    assert!((rect.center().x - rig.strip_at(0.58).x).abs() <= 1.0, "centred on the pointer");
    assert!(
        (rig.places().bottom.top() - rect.bottom() - 10.0).abs() <= 1.0,
        "10 above the time row: {rect:?}"
    );
    // Saved before the finer checks, so a failing one still leaves the picture to compare.
    save(&mut rig, "Viewer");
    for words in ["Counter-Strike 2, yesterday 23:06", "12 of 418", "0:21 / 0:56"] {
        assert!(rig.harness.query_by_label(words).is_some(), "{words}");
    }
    let name = rig.harness.get_by_role_and_label(Role::TextInput, "Clip name");
    assert_eq!(name.value().as_deref(), Some("Triple on B site"), "the title in its field");
    let saved_by = format!("Saved by: Auto clip, {EVENTS}");
    for words in ["Size: 412\u{a0}MB", "Pause (Space)", &saved_by] {
        assert!(rig.harness.query_by_label(words).is_some(), "{words}");
    }
    // The 120 point volume, centred on the control row.
    let volume = rect_of(&rig, Role::Slider, "Volume");
    let row = rig.places().controls;
    assert!((volume.width() - 120.0).abs() <= 1.0, "120 wide: {volume:?}");
    assert!((volume.center().y - row.center().y).abs() <= 1.0, "centred on the row: {volume:?}");
    assert!(rig.harness.query_by_role_and_label(Role::RadioButton, "0.25\u{d7}").is_some());
}

/// The head's title, the page title of the app's one page head.
fn head_title(rig: &Rig, title: &str) {
    // The app's page head: a heading on the centre of the 55 px above its line.
    let rect = rect_of(rig, Role::Heading, title);
    assert!((rect.center().y - CAPTION - 27.5).abs() <= 0.5, "{title}: {rect:?}");
}

#[test]
fn the_trim_board_and_its_handle_popup() {
    let _watchdog = Watchdog::new("trim board", DEADLINE);
    let kept = Trim { start: TimeSpan::from_millis(12_400), end: frames(1232) };
    let (mut rig, _cold) = board("shot-trim", Mode::Trim, Some(kept), fixture::BOARD_KINDS);
    rig.harness.get_by_role_and_label(Role::Switch, "Keep Microphone").click();
    rig.harness.get_by_role_and_label(Role::Button, "Loop").click();
    rig.harness.step();
    to_the_boards_playhead(&mut rig);
    grid(&rig);
    // The shot shows the start handle's popup too: a press on the handle, moved 8 points, still on
    // the kill, the popup over the handle.
    let start = rig.strip_at(12.4 / 56.0);
    let handle = start - vec2(7.0, 0.0);
    rig.harness.hover_at(handle);
    rig.harness.step();
    rig.harness.drag_at(handle);
    rig.harness.step();
    rig.harness.hover_at(handle + vec2(8.0, 0.0));
    rig.harness.run_steps(3);
    let (words, rect) = popup(&rig).expect("the popup over the handle");
    assert_eq!(words, "Start 0:12.40, Kill");
    assert!((rect.center().x - start.x).abs() <= 1.0, "centred on the start: {rect:?}");
    assert_eq!(rig.shell().editor().trim().map(|trim| trim.0), Some(kept.start), "on the kill");
    // Saved before the finer checks, so a failing one still leaves the picture to compare.
    save(&mut rig, "Trim");
    for words in ["Trim", EVENTS, "0:21", "New size: about 210\u{a0}MB"] {
        assert!(rig.harness.query_by_label(words).is_some(), "{words}");
    }
    for value in ["0:12.40", "0:41.10"] {
        assert!(rig.harness.query_by_role_and_label(Role::SpinButton, value).is_some(), "{value}");
    }
    assert!(rig.harness.query_by_role_and_label(Role::Label, "0:28.70").is_some(), "Length");
    head_title(&rig, "Trim");
    // The control row's buttons where a browser lays them out (left and width, measured): the
    // words, the key caps in the words' weight and the gaps put every edge within half a point, so
    // they round to the same pixels. The left group stands `frame_steps` further right: the two
    // frame buttons added after play.
    let frame_steps = 84.22;
    for (button, left, width) in [
        ("Set start", 119.78 + frame_steps, 102.47),
        ("Set end", 228.25 + frame_steps, 102.86),
        ("Loop", 337.11 + frame_steps, 59.09),
    ] {
        let rect = rect_of(&rig, Role::Button, button);
        let near = (rect.left() - left).abs() <= 0.5 && (rect.width() - width).abs() <= 0.5;
        assert!(near, "{button}: {rect:?}, expected {left} and {width} wide");
    }
    // The right group (Cancel, Export, "Trim this clip", "Save as new clip Enter") keeps its right
    // edge, its 6 between the buttons and Cancel's width.
    let [cancel, export, cut, save_new] =
        ["Cancel", "Export", "Trim this clip", "Save as new clip"]
            .map(|name| rect_of(&rig, Role::Button, name));
    assert!((save_new.right() - 1409.0).abs() <= 0.5, "the row's right edge: {save_new:?}");
    assert!((cancel.width() - 71.16).abs() <= 0.5, "Cancel: {cancel:?}");
    for (left, right) in [(cancel, export), (export, cut), (cut, save_new)] {
        assert!((right.left() - left.right() - 6.0).abs() <= 0.5, "{left:?} then {right:?}");
    }
    // The question over the stage.
    rig.harness.get_by_role_and_label(Role::Button, "Trim this clip").click();
    rig.harness.run_steps(3);
    assert!(rig.harness.query_by_role_and_label(Role::Button, "Trim clip").is_some());
    if let Some(path) = shots::save(&mut rig.harness, "Trim-question").unwrap() {
        println!("shot {}", path.display());
    }
    rig.press(Key::Escape);
    rig.harness.step();
    let speeds = rect_of(&rig, Role::RadioButton, "0.25\u{d7}");
    assert!((speeds.left() - (432.0 + frame_steps)).abs() <= 1.0, "the first speed: {speeds:?}");
}

/// The Viewer's strip with a kill, a headshot, a death, a kill and a round won: each moment's plate
/// at its time with its kind's marker in its kind's colour, the playhead below the plates. The shot
/// `Viewer-markers` shows them on the sample cells.
#[test]
fn the_viewer_strip_marks_each_moment_with_its_kind() {
    let _watchdog = Watchdog::new("viewer markers", DEADLINE);
    // Each moment's kind and the mark the clip's own kinds give it.
    let moments = [
        ("kill", Mark::Diamond),
        ("headshot", Mark::RingWithDot),
        ("death", Mark::Cross),
        ("kill", Mark::Diamond),
        ("round_win", Mark::Square),
    ];
    let kinds = moments.map(|(kind, _)| kind);
    let (mut rig, _cold) = board("shot-markers", Mode::Viewer, None, kinds);
    to_the_boards_playhead(&mut rig);
    overlay_grid(&rig);
    let strip = rig.places().strip;
    // The sample clip's moments' times over its 56 s.
    let fractions = [12.4, 17.4, 26.4, 32.5, 40.0].map(|seconds: f32| seconds / 56.0);
    let ticks: Vec<filmstrip::Tick> = moments
        .into_iter()
        .zip(fractions)
        // The headshot is the round's second kill.
        .map(|((kind, mark), at)| {
            filmstrip::Tick::of(at, mark).tagged((kind == "headshot").then_some("2K"))
        })
        .collect();
    let plates: Vec<filmstrip::Plate> = filmstrip::plates(strip, &ticks).collect();
    assert_eq!(plates.len(), moments.len(), "the moments stand apart: one plate each");
    let plates_width = plates.iter().map(|plate| plate.width).fold(f32::MAX, f32::min);
    let Some(shot) = save(&mut rig, "Viewer-markers") else { return };
    for plate in plates {
        // The marker's middle: its colour on every kind's shape (the ring's dot, the cross's
        // crossing), the dark palette's on the dark plate.
        // A named plate is longer than a round one and carries its mark at the left end.
        let left = (plate.width - plates_width) / 2.0;
        let at = pixel_under(plate.center - egui::vec2(left, 0.0));
        let marker = plate.marker().expect("a marker");
        let want = markers::color(marker, &ui_theme::theme::DARK);
        let got = pixel(&shot, at);
        let channels = got.to_array().into_iter().zip(want.to_array()).take(3);
        let close = channels.into_iter().all(|(a, b)| a.abs_diff(b) <= 24);
        assert!(close, "{marker:?} at {at:?}: {got:?}, its colour {want:?}");
    }
}

#[test]
fn the_viewer_keeps_the_picture_still_when_the_cut_actions_appear() {
    let _watchdog = Watchdog::new("viewer cut", DEADLINE);
    let (mut rig, _cold) = board("shot-direct-cut", Mode::Viewer, None, fixture::BOARD_KINDS);
    with_organization(&mut rig);
    let picture = rig.places().picture;
    to_the_boards_playhead(&mut rig);
    rig.press(Key::I);
    rig.harness.run_steps(3);
    assert_eq!(rig.places().picture, picture);
    assert!(rig.harness.query_by_label("Save as new clip").is_some());
    save(&mut rig, "Viewer-direct-trim");
}

/// The shot's pixel under `point` (one pixel per point).
fn pixel_under(point: egui::Pos2) -> (u32, u32) {
    let [x, y] = [point.x, point.y].map(|value| value.round().max(0.0));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded, not negative"
    )]
    let at = (x as u32, y as u32);
    at
}
