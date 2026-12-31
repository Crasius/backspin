//! The page and the window of a move with the longest a user can have in them (12,345 clips, 1.2 TB,
//! a deep path on a share, long titles, every place), in every state, every language, a normal and
//! the smallest window: no two texts overlap, none leaves its box or runs under a button, no name is
//! cut, and the signs, the words and the buttons stand on their columns ([`window_in`],
//! [`card_in`]). What is read is what was painted (`ui_theme::test_support::painted`).
//! [`window_states`] and [`card_states`] are the shots' too.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use backspin_contract::clip::ClipId;
use backspin_contract::moving::{ClipUnderWay, MoveStand, MoveState, MoveTo, MoveWay};
use bsp_ipc::storage::message::FromStorage;
use bsp_ipc::storage::message::status::{Activity, Problem, Space, Status};
use bsp_model::addon::AddonId;
use bsp_model::settings::Theme;
use bsp_model::units::ByteSize;
use egui::accesskit::Role;
use egui::{LayerId, Rect, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_base::platform::PickedFolder;
use ui_theme::test_support::painted::{self, Captured, PaintedText};
use ui_theme::theme::palette::{contrast, over};
use ui_theme::theme::tokens;

use super::yard::*;
use crate::app::addons::moving::plan;
use crate::app::walkthrough::{Clip, Stage};

pub const NORMAL: Vec2 = vec2(1440.0, 900.0);
pub const MINIMUM: Vec2 = vec2(720.0, 480.0);

const CLIPS: u128 = 12_345;
const BYTES: u64 = 1_234_000_000_000;
const SHARED: &str = r"\\fileserver-wohnzimmer.local\Medien und Sicherungen\Aufnahmen aus allen Spielen\2026\Dezember\nas-clips";
const TITLE: &str =
    "Ace auf Mirage mit der letzten Kugel, gewonnen im Eins gegen Fünf kurz vor Schluss";
const WHY: &str = "The server closed the connection before the whole file was there, and the next \
                   three attempts ended the same way after more than two minutes.";

/// A row's height in the window and the inset of what is in it.
const ROW: f32 = 44.0;
const INSET: f32 = 12.0;
/// The card's inset: its line and the padding of a settings row.
const CARD_INSET: f32 = 17.0;
/// A sign and the gap to its words.
const TEXT: f32 = 24.0;
/// How far a glyph's ink may stand off where its text starts.
const BEARING: f32 = 3.0;
/// Layout rounds to whole pixels.
const PIXEL: f32 = 1.0;

/// What every drive has free.
static FREE: AtomicU64 = AtomicU64::new(0);

#[expect(clippy::unnecessary_wraps, reason = "the seam's type")]
fn free(_: &Path) -> io::Result<ByteSize> {
    Ok(ByteSize::from_bytes(FREE.load(Ordering::SeqCst)))
}

fn tile_at(stage: &mut Stage, at: usize) {
    stage.harness.get_all_by_role(Role::RadioButton).nth(at).unwrap().click();
    stage.settle();
}

/// The window counts a library of [`CLIPS`] clips, for `folder` when it leads to one.
fn weigh(stage: &mut Stage, folder: Option<&str>) {
    let window = stage.harness.state_mut().moves.window.as_mut().unwrap();
    window.weigh((CLIPS, BYTES), folder.map(PathBuf::from));
    stage.settle();
}

fn status(change: impl FnOnce(&mut Status)) -> FromStorage {
    let mut status = Status { activity: Activity::Waiting, ..Status::default() };
    change(&mut status);
    FromStorage::Status(status)
}

/// Shows `each` the window in every state, by its name.
pub fn window_states(
    tag: &str,
    language: &'static bsp_i18n::Language,
    mut each: impl FnMut(&mut Stage, &str),
) {
    let (world, yard) = (world(&format!("hard-window-{tag}")), Yard::default());
    yard.clip(&world, 1, S3, false);
    yard.clip(&world, 2, S3, true);
    yard.clip(&world, 3, CLOUD, true);
    yard.record(&yard.entry(1), SHARE, true);
    let folder = world.scratch.paths().local_dir().with_file_name("nas-clips");
    std::fs::create_dir_all(&folder).unwrap();
    let asked = AtomicUsize::new(0);
    FREE.store(4_000 * GB, Ordering::SeqCst);
    let (mut stage, dials, _host) = start_with(world, &yard, &[S3, CLOUD, SHARE], |parts| {
        parts.free_space = free;
        // The first picker is closed without a folder.
        parts.pick_folder = Box::new(move |_, _| {
            let (answer, answered) = std::sync::mpsc::channel();
            let is_first = asked.fetch_add(1, Ordering::SeqCst) == 0;
            let chosen = PickedFolder::Chosen(folder.clone());
            answer.send(if is_first { PickedFolder::Cancelled } else { chosen }).unwrap();
            answered
        });
    });
    stage.speak(language);
    let space = Space { used: 0, limit: 3_999 * GB, full: false };
    dials.of(CLOUD).push(status(|status| status.space = Some(space)));
    stage.settle();
    plan::open(stage.harness.state_mut(), AddonId::new(S3).unwrap());
    stage.settle();
    weigh(&mut stage, None);
    each(&mut stage, "pc");
    tile_at(&mut stage, 1);
    weigh(&mut stage, None);
    each(&mut stage, "no-folder");
    tile_at(&mut stage, 1);
    weigh(&mut stage, Some(SHARED));
    each(&mut stage, "folder");
    tile_at(&mut stage, 2);
    weigh(&mut stage, None);
    each(&mut stage, "storage");
    tile_at(&mut stage, 3);
    each(&mut stage, "already-there");
    tile_at(&mut stage, 5);
    weigh(&mut stage, None);
    each(&mut stage, "delete");
    dials.of(S3).push(status(|status| status.can_delete = Some(false)));
    stage.settle();
    each(&mut stage, "no-right");
    dials.of(S3).push(status(|status| status.can_delete = Some(true)));
    stage.settle();
    tile_at(&mut stage, 2);
    weigh(&mut stage, None);
    press_main(&mut stage);
    each(&mut stage, "question");
    stage.harness.key_press(egui::Key::Escape);
    stage.settle();
    let full = Space { used: 2_999 * GB, limit: 3_999 * GB, full: false };
    dials.of(CLOUD).push(status(|status| status.space = Some(full)));
    stage.settle();
    each(&mut stage, "storage-too-little");
    let problem = Problem { at: 0, message: WHY.to_owned() };
    dials.of(CLOUD).push(status(|status| {
        status.activity = Activity::Stopped;
        status.last_problem = Some(problem);
    }));
    stage.settle();
    each(&mut stage, "storage-trouble");
    dials.of(CLOUD).kill();
    stage.settle();
    each(&mut stage, "storage-ended");
    FREE.store(999 * GB, Ordering::SeqCst);
    tile_at(&mut stage, 1);
    weigh(&mut stage, Some(SHARED));
    each(&mut stage, "folder-too-little");
    tile_at(&mut stage, 0);
    weigh(&mut stage, None);
    each(&mut stage, "pc-too-little");
}

/// Presses the primary button of the window, whatever its language.
fn press_main(stage: &mut Stage) {
    let digits = |label: &str| label.chars().filter(char::is_ascii_digit).collect::<String>();
    let found = stage.harness.query_all_by_role(Role::Button).find(|node| {
        let label = node.accesskit_node().label();
        label.is_some_and(|label| digits(&label) == CLIPS.to_string())
    });
    found.expect("the main button").click();
    stage.settle();
}

/// Shows `each` the card on the page in every state of a move of [`CLIPS`] clips, by its name.
pub fn card_states(
    tag: &str,
    language: &'static bsp_i18n::Language,
    mut each: impl FnMut(&mut Stage, &str),
) {
    FREE.store(4_000 * GB, Ordering::SeqCst);
    let folder = way(S3, MoveTo::Folder(SHARED.to_owned()), false);
    let nas = way(S3, to_storage(SHARE), true);
    let base = |way: &MoveWay, stand| MoveState {
        clips: u64::try_from(CLIPS).unwrap(),
        bytes: BYTES,
        done: 11_111,
        done_bytes: BYTES / 10 * 9,
        ..state(way.clone(), 0, stand)
    };
    let failed = |state: MoveState, count: u64| MoveState {
        failed: count,
        why: Some(WHY.to_owned()),
        ..state
    };
    let all = |state: MoveState| MoveState { done: state.clips, done_bytes: BYTES, ..state };
    let running = MoveState {
        rate: 312_500_000,
        left_s: Some(89 * 60),
        under_way: (1..=48)
            .map(|clip| ClipUnderWay { clip: ClipId(clip), bytes: 9 * GB, done: 4 * GB })
            .collect(),
        ..base(&nas, MoveStand::Goes)
    };
    let everything = failed(base(&nas, MoveStand::Ended), 1_234);
    let states = [
        ("ended", MoveState { took_s: Some(89 * 60), ..all(base(&folder, MoveStand::Ended)) }),
        ("ended-moved", all(base(&nas, MoveStand::Ended))),
        ("failed", failed(base(&folder, MoveStand::Ended), 7)),
        ("everything", MoveState { left_there: 11, twice: 12, ..everything }),
        ("one-failed", failed(base(&folder, MoveStand::Ended), 1)),
        ("stopped", failed(base(&folder, MoveStand::Stopped), 7)),
        ("held", failed(base(&folder, MoveStand::Holds(WHY.to_owned())), 7)),
        ("running", failed(running.clone(), 7)),
        ("waits", MoveState { waits: Some(WHY.to_owned()), rate: 0, ..running }),
    ];
    let (world, yard) = (world(&format!("hard-card-{tag}")), Yard::default());
    yard.put(&world, 1, &Clip::new(1).titled(TITLE), S3, false);
    let (mut stage, _dials, host) =
        start_with(world, &yard, &[S3, CLOUD, SHARE], |parts| parts.free_space = free);
    stage.speak(language);
    for (name, state) in states {
        says(&mut stage, &host, Some(state));
        stage.until_drawn("the add-on's own view", |stage| own_view(stage).is_some());
        stage.settle();
        each(&mut stage, name);
    }
}

/// One layer of a frame: its texts, icons and boxes as far as they are visible.
struct Layer {
    texts: Vec<PaintedText>,
    icons: Vec<Rect>,
    boxes: Vec<Rect>,
}

impl Layer {
    fn of(captured: &Captured, layer: LayerId) -> Self {
        let texts = captured.texts.iter();
        let texts =
            texts.filter(|text| text.layer == layer && text.visible().is_positive()).cloned();
        let seen = |shapes: &[(LayerId, Rect, Rect)]| -> Vec<Rect> {
            let its = shapes.iter().filter(|(its, ..)| *its == layer);
            its.map(|(_, rect, clip)| rect.intersect(*clip)).filter(Rect::is_positive).collect()
        };
        Self { texts: texts.collect(), icons: seen(&captured.icons), boxes: seen(&captured.boxes) }
    }

    /// No two texts overlap, and each is in or out of every box.
    fn is_apart(&self, name: &str) {
        for (at, text) in self.texts.iter().enumerate() {
            for other in &self.texts[at + 1..] {
                assert!(!text.overlaps(other), "{name}: {:?} on {:?}", text.text, other.text);
            }
            let ink = text.visible();
            for shape in &self.boxes {
                let common = ink.intersect(*shape);
                let is_out = common.width() <= PIXEL || common.height() <= PIXEL;
                let is_in = shape.expand(PIXEL).contains_rect(ink);
                assert!(is_out || is_in, "{name}: {:?} {ink:?} crosses {shape:?}", text.text);
            }
        }
    }

    fn within(&self, shape: Rect) -> impl Iterator<Item = &PaintedText> {
        self.texts.iter().filter(move |text| shape.contains_rect(text.visible()))
    }
}

/// The rows, the tiles and the foot of the window: where they are is where nothing moves.
#[derive(Clone, Debug, PartialEq)]
struct Places {
    rows: Vec<Rect>,
    tiles: Vec<Rect>,
    foot: Rect,
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= PIXEL
}

/// The layer of the window or of its question, painted last.
fn top_layer(captured: &Captured) -> LayerId {
    let mut layers = captured.texts.iter().rev().map(|text| text.layer);
    layers.find(|layer| painted::is_popup(*layer)).expect("a window")
}

/// Checks the window as painted, which shows whole in every size; where its parts are.
fn window_fits(stage: &mut Stage, name: &str) -> Places {
    let captured = painted::frame(&mut stage.harness);
    let layer = Layer::of(&captured, top_layer(&captured));
    layer.is_apart(name);
    let wide = |shape: &&Rect| near(shape.width(), 600.0) && near(shape.height(), ROW);
    let mut rows: Vec<Rect> = layer.boxes.iter().filter(wide).copied().collect();
    rows.sort_by(|a, b| a.top().total_cmp(&b.top()));
    let is_tile = |shape: &&Rect| near(shape.width(), 144.0) && shape.height() > ROW;
    let tiles: Vec<Rect> = layer.boxes.iter().filter(is_tile).copied().collect();
    for row in &rows {
        let sign = layer.icons.iter().find(|icon| row.contains_rect(**icon)).expect("a sign");
        assert!(near(sign.left(), row.left() + INSET), "{name}: the sign {sign:?} in {row:?}");
        assert!(near(sign.center().y, row.center().y), "{name}: the sign {sign:?} in {row:?}");
        assert!(near(sign.width(), tokens::ICON), "{name}: the sign {sign:?}");
        let first = layer.within(*row).map(|text| text.ink.left()).fold(f32::MAX, f32::min);
        let column = row.left() + INSET + TEXT;
        assert!((column - PIXEL..=column + BEARING).contains(&first), "{name}: {first} {column}");
        let inner = layer.boxes.iter().filter(|shape| *shape != row && row.contains_rect(**shape));
        let end = inner.map(Rect::right).max_by(f32::total_cmp);
        assert!(end.is_none_or(|end| near(end, row.right() - INSET)), "{name}: {end:?} in {row:?}");
    }
    let last = *rows.last().expect("the sentence");
    let foot = layer.boxes.iter().filter(|shape| shape.top() > last.bottom());
    let foot = foot.fold(Rect::NOTHING, |all, shape| all.union(*shape));
    assert_eq!((rows.len(), tiles.len()), (4, 4), "{name}");
    for tile in &tiles {
        let texts: Vec<_> = layer.within(*tile).collect();
        assert_eq!(texts.len(), 2, "{name}: a name and how it stands");
        for text in texts {
            assert!(text.rows.len() == 1 && !text.is_elided, "{name}: {:?}", text.text);
        }
    }
    assert!(near(tiles[0].left(), rows[0].left()), "{name}");
    let gaps = [
        rows[2].top() - rows[1].bottom(),
        rows[3].top() - rows[2].bottom(),
        foot.top() - rows[3].bottom(),
    ];
    assert!(gaps.iter().all(|gap| near(*gap, tokens::SPACE_L)), "{name}: {gaps:?}");

    Places { rows, tiles, foot }
}

/// Where the add-on's own view stands on its page, once it is there.
pub fn own_view(stage: &Stage) -> Option<Rect> {
    let title = stage.harness.query_by_role_and_label(Role::Heading, "Upload a copy (stand-in)")?;
    let title = title.rect();
    Some(title.with_min_y(title.top() - f32::from(ui_widgets::layout::page::PAD_TOP)))
}

/// Whether `text` is the action behind `own` in its line, as far from it as a small button's padding and a
/// gap are.
fn acts_beside(text: &PaintedText, own: &PaintedText) -> bool {
    let from = own.ink.right() + 2.0 * tokens::SPACE_S;
    let is_in_line = own.ink.y_range().contains(text.ink.center().y);
    is_in_line && (from - BEARING..=from + BEARING).contains(&text.ink.left())
}

/// Checks the card of a move as painted.
fn card_fits(stage: &mut Stage, name: &str) {
    let captured = painted::frame(&mut stage.harness);
    let layer = Layer::of(&captured, LayerId::background());
    layer.is_apart(name);
    let bars = layer.boxes.iter().filter(|shape| shape.height() <= 6.0);
    let bar = bars.max_by(|a, b| a.width().total_cmp(&b.width())).expect("the bar");
    let around =
        layer.boxes.iter().filter(|shape| shape.contains_rect(bar.expand(CARD_INSET / 2.0)));
    let card = *around.min_by(|a, b| a.area().total_cmp(&b.area())).expect("the card");
    let view = own_view(stage).expect("the add-on's own view");
    assert!(near(view.top(), card.bottom()), "{name}: {view:?} under {card:?}");
    let (left, right) = (card.left() + CARD_INSET, card.right() - CARD_INSET);
    assert!(near(bar.left(), left) && near(bar.right(), right), "{name}: {bar:?} in {card:?}");
    let is_button = |shape: &&Rect| near(shape.height(), 32.0) && card.contains_rect(**shape);
    let buttons: Vec<Rect> = layer.boxes.iter().filter(is_button).copied().collect();
    let end = buttons.iter().map(Rect::right).fold(f32::MIN, f32::max);
    assert!(near(end, right), "{name}: the buttons end at {end}, not at {right}");
    let first = layer.icons.iter().filter(|icon| card.contains_rect(**icon));
    let way = first.min_by(|a, b| a.top().total_cmp(&b.top())).expect("the first place's icon");
    for icon in layer.icons.iter().filter(|icon| card.contains_rect(**icon)) {
        assert!(near(icon.width(), tokens::ICON), "{name}: the sign {icon:?}");
    }
    let starts = |ink: f32, at: f32| (at - PIXEL..=at + BEARING).contains(&ink);
    for text in layer.within(card) {
        let is_in_button = buttons.iter().any(|button| button.contains_rect(text.ink));
        let is_way = text.ink.top() < way.bottom();
        if !is_in_button && !is_way {
            assert!(!text.is_elided, "{name}: {:?} is cut", text.text);
            // At the card's left edge, behind a sign, up to its right edge, or as the action beside
            // the words it belongs to.
            let row = text.rows[0];
            let signs = layer.icons.iter().filter(|icon| row.y_range().contains(icon.center().y));
            let mut signs = signs.map(|icon| icon.left() + TEXT);
            let is_on = starts(text.ink.left(), left)
                || signs.any(|at| starts(text.ink.left(), at))
                || layer.within(card).any(|own| acts_beside(text, own))
                || (right - BEARING..=right + PIXEL).contains(&text.ink.right());
            assert!(is_on, "{name}: {:?} at {:?} in {left} to {right}", text.text, text.ink);
        }
    }
    let path = layer.within(card).find(|text| text.text.contains('\\'));
    assert!(path.is_none_or(|path| path.text.ends_with("nas-clips")), "{name}: the last folder");
}

/// The window in each language and size (module doc). In one size nothing of it moves: not with the
/// place that is picked and not with what the sentence says.
fn window_in(tag: &str) {
    let language = bsp_i18n::LANGUAGES.iter().find(|language| language.tag == tag).unwrap();
    let mut first: [Option<Places>; 2] = [None, None];
    window_states(tag, language, |stage, state| {
        for (size, first) in [MINIMUM, NORMAL].into_iter().zip(&mut first) {
            stage.harness.set_size(size);
            stage.settle();
            let name = format!("{state}, {tag}, {size:?}");
            if state == "question" {
                let captured = painted::frame(&mut stage.harness);
                Layer::of(&captured, top_layer(&captured)).is_apart(&name);
                continue;
            }
            let places = window_fits(stage, &name);
            let first = first.get_or_insert_with(|| places.clone());
            assert_eq!((&first.rows, &first.tiles), (&places.rows, &places.tiles), "{name}");
            assert!(near(first.foot.bottom(), places.foot.bottom()), "{name}");
        }
    });
}

/// The card in each state and size (module doc).
fn card_in(tag: &str) {
    let language = bsp_i18n::LANGUAGES.iter().find(|language| language.tag == tag).unwrap();
    card_states(tag, language, |stage, state| {
        for size in [MINIMUM, NORMAL] {
            stage.harness.set_size(size);
            stage.settle();
            card_fits(stage, &format!("{state}, {tag}, {size:?}"));
        }
    });
}

#[test]
fn the_window_fits_in_english() {
    window_in("en");
}

#[test]
fn the_window_fits_in_german() {
    window_in("de");
}

#[test]
fn the_window_fits_in_spanish() {
    window_in("es");
}

#[test]
fn the_card_fits_in_english() {
    card_in("en");
}

#[test]
fn the_card_fits_in_german() {
    card_in("de");
}

#[test]
fn the_card_fits_in_spanish() {
    card_in("es");
}

/// How a place stands is read as well on the picked tile, at rest and under the pointer.
#[test]
fn the_picked_tile_can_be_read() {
    let ctx = egui::Context::default();
    ui_theme::test_support::install(&ctx);
    for theme in [Theme::Dark, Theme::Light] {
        ui_theme::theme::activate(&ctx, theme);
        let palette = ui_theme::theme::palette(&ctx);
        let rest = over(palette.frame, palette.selection);
        for ground in [rest, over(rest, palette.hover)] {
            for ink in [palette.text_strong, palette.text_primary] {
                let ratio = contrast(ink, ground);
                assert!(ratio >= 4.5, "{theme:?}: {ratio}");
            }
        }
    }
}
