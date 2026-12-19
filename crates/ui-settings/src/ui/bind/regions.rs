//! Sharper regions: the row's control and the board its Edit opens, where the user marks the parts
//! of the picture that get more of the bitrate.
//!
//! - **The row** says how many regions are marked ("Off", "2 regions") beside Edit. On a GPU whose
//!   encoder takes no regions (`EncodeSupport::regions`) it says "Off" without Edit and its second
//!   line says why; the board does not open there, and regions stored before stay in the file (the
//!   recorder's `SharpRegionsOff` note says they are not applied). On a game's page it is the
//!   game's own row like every other (`super`): the board then edits the game's regions, and Reset
//!   makes the game follow the regions of all games again.
//! - **The board** is the app's dialog (`ui_widgets::layout::dialog`): a 16:9 picture, one line
//!   that says what the pointer or the keys do now, and the foot's one row of controls. The picture
//!   is the still of the game's newest clip (`SettingsPage::set_clips`), so the user marks the
//!   crosshair and the HUD where they are; a game without a clip, and the board of all games, show
//!   a plain ground with the picture's thirds and its centre. The still keeps its shape: a game
//!   recorded at another shape than 16:9 stands between black bars, never stretched, and the
//!   regions are marked on the picture alone, since they are parts of the recorded frame. The board
//!   shows each region as it is stored; the encoder widens it to its blocks
//!   (`bsp_encode::regions`). What is marked shows at full brightness and the rest dimmed: the rest
//!   is what pays.
//! - **Pointer**: a drag on the picture marks a region, a drag of a region moves it, a drag of a
//!   corner of the picked region sizes it; a click picks a region, a click beside them picks
//!   none (`logic::regions` has the geometry).
//! - **Keys**: every region is a tab stop. The arrows move the focused one, Shift with the
//!   arrows moves its bottom right corner, Delete or Backspace removes it. Centre marks the
//!   middle of the picture and hands the focus to that region, so a board is made without a
//!   pointer: Centre, then the arrows.
//! - **Strength** (Low, Medium, High) and Remove stand under the picture for the picked region;
//!   Centre and Clear are for the board. Clear turns into Undo, which brings the cleared regions
//!   back, until the user marks a region again or closes the board.
//! - **Saving** follows the page's model (crate doc): a finished drag and a button save at once,
//!   the arrows `SAVE_DELAY` after the last one. The recorder takes regions into the running
//!   game's encoder (`ChangeClass::Live`), so there is nothing to apply and nothing to cancel;
//!   Done, Escape and a click beside the dialog close it.
//!
//! The picture is always on the dark ground of the player (`theme::DARK`), in the light theme
//! too: it stands for the game's picture, not for a surface of the app.

use bsp_model::game::GameId;
use bsp_model::settings::{MAX_SHARP_REGIONS, REGION_UNIT, SharpRegion, SharpRegions, Sharpness};
use egui::accesskit::Role;
use egui::epaint::RectShape;
use egui::{
    Color32, EventFilter, Id, Key, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextureHandle,
    Ui, WidgetInfo, vec2,
};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::focus;
use ui_widgets::layout::dialog;

use crate::logic::fields::Field;
use crate::logic::regions::{Corner, KEY_STEP, Point, grown, moved, resized, spanned};
use crate::page::{Page, SettingsPage, encoder};
use crate::save::When;
use crate::ui::about::activity::Dialog;
use crate::ui::controls;

/// The picture's width, which is the dialog's (our own number: half of a 1440 px window, so a
/// region of the least size, 2 % of a side, is still 14 by 8 px), and its 16:9 height.
const WIDTH: f32 = 720.0;
const HEIGHT: f32 = WIDTH * 9.0 / 16.0;
/// A corner grip's square and the room around its centre that takes the pointer.
const GRIP: f32 = 8.0;
const GRIP_REACH: f32 = 18.0;
/// How dark the unmarked picture is drawn (our own number: the marked parts stand out and the
/// HUD under the dimming still reads).
const DIMMED: f32 = 0.45;
pub(crate) const TITLE: &str = "Sharper regions";
/// The row's state on a GPU whose encoder takes no regions (module doc, The row).
pub(crate) const OFF: &str = "Off";
/// The picture's name for screen readers.
pub(crate) const PICTURE: &str = "The picture to mark regions on";
/// The row's button and the dialog's buttons, as screen readers name them.
pub(crate) const EDIT: &str = "Edit the sharper regions";
pub(crate) const DONE: &str = "Close the sharper regions";
pub(crate) const CENTRE: &str = "Mark the centre";
pub(crate) const CLEAR: &str = "Remove every region";
pub(crate) const UNDO: &str = "Bring the cleared regions back";
pub(crate) const REMOVE: &str = "Remove this region";
const KEYS: &str = "The arrows move it, Shift and the arrows size it, Delete removes it.";
const PICKED: &str = "Drag it to move it, a corner to size it.";
const FULL: &str = "4 regions are the most. Remove one to mark another.";
const EMPTY: &str = "Nothing is marked: the whole picture gets the same quality.";
const SOME: &str = "Click a region to set its strength.";

/// What the pointer holds during a drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// A new region, spanned from where the drag began.
    New { from: Point },
    /// The region `index` as it was (`origin`), held at `from`.
    Body { index: usize, origin: SharpRegion, from: Point },
    /// A corner of the region `index` as it was.
    Corner { index: usize, origin: SharpRegion, corner: Corner },
}

/// A drag that runs: what it holds and the region it shows now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag {
    hold: Hold,
    shown: SharpRegion,
}

impl Drag {
    fn begin(hold: Hold) -> Self {
        let shown = match hold {
            Hold::New { from } => spanned(from, from, Sharpness::default()),
            Hold::Body { origin, .. } | Hold::Corner { origin, .. } => origin,
        };
        Self { hold, shown }
    }

    /// The region with the pointer at `at`.
    fn at(self, at: Point) -> SharpRegion {
        match self.hold {
            Hold::New { from } => spanned(from, at, Sharpness::default()),
            Hold::Body { origin, from, .. } => {
                let way = |to: u16, from: u16| i32::from(to) - i32::from(from);
                moved(origin, (way(at.0, from.0), way(at.1, from.1)))
            }
            Hold::Corner { origin, corner, .. } => resized(origin, corner, at),
        }
    }

    /// `regions` with the drag's region in it, and that region's index.
    fn finished(self, mut regions: SharpRegions) -> (SharpRegions, Option<usize>) {
        let index = match self.hold {
            Hold::New { .. } => regions.push(self.shown),
            Hold::Body { index, .. } | Hold::Corner { index, .. } => {
                regions.set(index, self.shown).then_some(index)
            }
        };
        (regions, index)
    }

    const fn index(self) -> Option<usize> {
        match self.hold {
            Hold::New { .. } => None,
            Hold::Body { index, .. } | Hold::Corner { index, .. } => Some(index),
        }
    }
}

/// The board's state between frames (module doc).
#[derive(Default)]
pub(crate) struct Board {
    dialog: Dialog,
    /// The game whose regions the board edits; `None` edits the regions of all games.
    game: Option<GameId>,
    /// The region whose strength and Remove stand under the picture.
    picked: Option<usize>,
    drag: Option<Drag>,
    /// The region that takes the keyboard focus in the next frame (Centre).
    focus: Option<usize>,
    /// What Clear took, while Undo can bring it back (module doc, Strength).
    cleared: Option<SharpRegions>,
}

impl Board {
    fn open(&mut self, game: Option<GameId>) {
        *self = Self { dialog: Dialog::Opening, game, ..Self::default() };
    }

    /// The region at `index` as the board shows it: the running drag's while it holds it.
    fn shown(&self, index: usize, region: SharpRegion) -> SharpRegion {
        self.drag.filter(|drag| drag.index() == Some(index)).map_or(region, |drag| drag.shown)
    }
}

/// What the user did to the regions in a frame, and when the page saves it.
type Edit = Option<(SharpRegions, When)>;

/// The row's control (module doc, The row).
pub(crate) fn row(ui: &mut Ui, page: &mut SettingsPage, label: Id) -> Option<When> {
    if encoder::regions_block(page).is_some() {
        // No board: the encoder takes no regions, and the row's second line says why.
        controls::status(ui, OFF, controls::quiet_dot(ui)).labelled_by(label);
        return None;
    }
    if controls::button(ui, "Edit", EDIT) {
        let game = page.scope().cloned();
        if let Some(game) = &game {
            page.art.forget_still(game);
        }
        page.view.regions.open(game);
    }
    let regions = page.recording().sharp_regions;
    let palette = theme::palette(ui.ctx());
    let color = if regions.is_empty() { controls::quiet_dot(ui) } else { palette.accent };
    controls::status(ui, &regions.summary(), color).labelled_by(label);
    // The board saves what it changes.
    None
}

/// Draws the board while it stands open (module doc). `which` is the page under it: a game's
/// board stands over that game's page only.
pub(crate) fn show(ui: &Ui, page: &mut SettingsPage, which: Page, now: f64) {
    if page.view.regions.dialog == Dialog::Closed {
        return;
    }
    // The recorder named a GPU without regions while the board stood open.
    if encoder::regions_block(page).is_some() {
        page.view.regions.dialog = Dialog::Closed;
        return;
    }
    let game = page.view.regions.game.clone();
    if game.is_some() && (which != Page::Games || page.view.game != game) {
        page.view.regions.dialog = Dialog::Closed;
        return;
    }
    let still = game.as_ref().and_then(|game| page.art.still(ui.ctx(), game));
    let is_closed = match game {
        Some(_) => page.in_game(|page| draw(ui, page, still.as_ref(), now)),
        None => draw(ui, page, None, now),
    };
    page.view.regions.dialog = if is_closed { Dialog::Closed } else { Dialog::Open };
}

/// The dialog; true when the user closed it.
fn draw(ui: &Ui, page: &mut SettingsPage, still: Option<&TextureHandle>, now: f64) -> bool {
    let is_new = page.view.regions.dialog == Dialog::Opening;
    let says = match page.view.regions.game.as_ref() {
        Some(game) => format!(
            "Drag on the picture to mark what stays sharp in {}. The rest of the picture pays \
             for it.",
            page.texts.tile(game).map_or(game.as_str(), |tile| tile.game.name.as_str())
        ),
        None => "Drag on the picture to mark what stays sharp in every game. The rest of the \
                 picture pays for it."
            .to_owned(),
    };
    let id = Id::unique("ui-settings sharper regions");
    let modal = dialog::show(ui.ctx(), id, WIDTH, |ui| {
        dialog::title(ui, TITLE);
        dialog::text(ui, &says);
        dialog::gap(ui);
        let regions = page.recording().sharp_regions;
        let (drawn, has_keys) = picture(ui, &mut page.view.regions, regions, still);
        let hint = hint(&page.view.regions, drawn.map_or(regions, |(list, _)| list), has_keys);
        dialog::text(ui, hint);
        dialog::gap(ui);
        let (set, close) = foot(ui, &mut page.view.regions, regions, is_new);
        (drawn.or(set), close)
    });
    let is_closed = modal.should_close();
    let (edit, close) = modal.inner;
    if let Some((regions, when)) = edit {
        page.recording_mut().sharp_regions = regions;
        page.commit(Field::SharpRegions, when, now);
    }
    close || is_closed
}

/// The line under the picture: what the pointer or the keys do now (module doc).
fn hint(board: &Board, regions: SharpRegions, has_keys: bool) -> &'static str {
    match board.picked {
        Some(_) if has_keys => KEYS,
        Some(_) => PICKED,
        None if regions.is_full() => FULL,
        None if regions.is_empty() => EMPTY,
        None => SOME,
    }
}

/// The picture with its regions (module doc); what the user changed, and whether a region has the
/// keyboard focus on show.
fn picture(
    ui: &mut Ui,
    board: &mut Board,
    regions: SharpRegions,
    still: Option<&TextureHandle>,
) -> (Edit, bool) {
    // The picture and the corners are the pointer's; the keys reach the regions (module doc).
    let (rect, ground) = ui.allocate_exact_size(vec2(WIDTH, HEIGHT), Sense::CLICK | Sense::DRAG);
    ground.widget_info(|| WidgetInfo::labeled(Role::Image, true, PICTURE));
    let id = ground.id;
    // The game's picture at its own shape inside the box (module doc, The board).
    let frame = still.map_or(rect, |still| fitted(still.size_vec2(), rect));
    if ground.clicked() {
        board.picked = None;
        // A focused region would pick itself again.
        ui.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
    }
    // A full board marks no further region; the line under the picture says so.
    let mut edit = if regions.is_full() {
        None
    } else {
        held(ui, board, &ground, frame, regions, |from| Hold::New { from })
    };
    let mut has_keys = false;
    let mut faces = Vec::with_capacity(MAX_SHARP_REGIONS);
    for (index, &region) in regions.as_slice().iter().enumerate() {
        let at = on_picture(frame, board.shown(index, region));
        let response = ui.interact(at, id.with(("region", index)), Sense::click_and_drag());
        let name = format!("Region {}, {}", index + 1, region.strength.label());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        if board.focus == Some(index) {
            board.focus = None;
            response.request_focus();
        }
        if response.clicked() {
            board.picked = Some(index);
            response.request_focus();
        }
        let hold = |from| Hold::Body { index, origin: region, from };
        edit = edit.or(held(ui, board, &response, frame, regions, hold));
        if response.has_focus() {
            board.picked = Some(index);
            has_keys = focus::is_visible(ui.ctx());
            edit = edit.or(keys(ui, board, &response, regions, index));
        }
        faces.push((at, response));
    }
    // The picked region's corners lie over every region, so a corner under another region
    // still takes the pointer.
    let picked = board.picked.and_then(|index| Some((index, regions.get(index)?)));
    if let Some((index, region)) = picked {
        for corner in Corner::ALL {
            let centre = on_picture_point(frame, corner.of(board.shown(index, region)));
            let reach = Rect::from_center_size(centre, vec2(GRIP_REACH, GRIP_REACH));
            let response = ui.interact(reach, id.with(("grip", corner)), Sense::DRAG);
            let hold = |_| Hold::Corner { index, origin: region, corner };
            edit = edit.or(held(ui, board, &response, frame, regions, hold));
        }
    }
    if ui.is_rect_visible(rect) {
        paint(ui, board, (rect, frame), regions, still);
        for (at, response) in &faces {
            focus::ring_inside(ui, response, *at, 0);
        }
        if let Some((index, region)) = picked {
            let shown = board.shown(index, region);
            for corner in Corner::ALL {
                paint_grip(ui, on_picture_point(frame, corner.of(shown)));
            }
        }
    }
    (edit, has_keys)
}

/// A drag of `response`: it begins holding what `hold` names at the place the pointer went
/// down, follows the pointer, and ends as the changed regions.
fn held(
    ui: &Ui,
    board: &mut Board,
    response: &Response,
    picture: Rect,
    regions: SharpRegions,
    hold: impl FnOnce(Point) -> Hold,
) -> Edit {
    if response.drag_started() {
        let origin = ui.input(|input| input.pointer.press_origin());
        if let Some(from) = origin.or(response.interact_pointer_pos()) {
            let drag = Drag::begin(hold(to_point(picture, from)));
            board.picked = drag.index();
            board.drag = Some(drag);
        }
    }
    let pointer = response.interact_pointer_pos().map(|at| to_point(picture, at));
    if response.dragged()
        && let (Some(drag), Some(at)) = (board.drag.as_mut(), pointer)
    {
        drag.shown = drag.at(at);
    }
    if !response.drag_stopped() {
        return None;
    }
    let (regions, index) = board.drag.take()?.finished(regions);
    board.picked = index;
    Some((regions, When::Now))
}

/// The keys of the focused region `index` (module doc, Keys).
fn keys(
    ui: &Ui,
    board: &mut Board,
    response: &Response,
    mut regions: SharpRegions,
    index: usize,
) -> Edit {
    // The arrows move the region; egui would move the focus with them otherwise.
    let filter =
        EventFilter { horizontal_arrows: true, vertical_arrows: true, ..EventFilter::default() };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    let (way, sizes, removes) = ui.input(|input| {
        let step = |less: Key, more: Key| {
            KEY_STEP * (i32::from(input.key_pressed(more)) - i32::from(input.key_pressed(less)))
        };
        let way = (step(Key::ArrowLeft, Key::ArrowRight), step(Key::ArrowUp, Key::ArrowDown));
        let removes = input.key_pressed(Key::Delete) || input.key_pressed(Key::Backspace);
        (way, input.modifiers.shift, removes)
    });
    if removes {
        regions.remove(index)?;
        board.picked = None;
        return Some((regions, When::Now));
    }
    if way == (0, 0) {
        return None;
    }
    let region = regions.get(index)?;
    let changed = if sizes { grown(region, way) } else { moved(region, way) };
    (changed != region && regions.set(index, changed)).then_some((regions, When::Soon))
}

/// The dialog's foot (`ui_widgets::layout::dialog`, module doc): Strength and Remove for the picked
/// region at the left, Centre, Clear and Done at the right; what the user changed, and whether Done
/// was pressed.
fn foot(ui: &mut Ui, board: &mut Board, mut regions: SharpRegions, is_new: bool) -> (Edit, bool) {
    let size = vec2(WIDTH, tokens::ROW_CONTROL);
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.spacing_mut().item_spacing = vec2(tokens::SPACE_S, 0.0);
        let mut edit = None;
        let picked = board.picked.and_then(|index| Some((index, regions.get(index)?)));
        if let Some((index, region)) = picked {
            let names = Sharpness::ALL.map(Sharpness::label);
            let at = Sharpness::ALL.iter().position(|step| *step == region.strength);
            let step = controls::segments(ui, &names, at.unwrap_or(usize::MAX));
            if let Some(strength) = step.and_then(|step| Sharpness::ALL.get(step)) {
                regions.set(index, SharpRegion { strength: *strength, ..region });
                edit = Some((regions, When::Now));
            }
            if Button::secondary("Remove").named(REMOVE).show(ui).clicked() {
                regions.remove(index);
                board.picked = None;
                edit = Some((regions, When::Now));
            }
        }
        // Undo stands only over the empty board Clear left.
        board.cleared = board.cleared.filter(|_| regions.is_empty());
        let (clear_words, clear_name) =
            if board.cleared.is_some() { ("Undo", UNDO) } else { ("Clear", CLEAR) };
        let (centre, clear, done) = (
            Button::secondary("Centre").named(CENTRE),
            Button::secondary(clear_words).named(clear_name),
            Button::primary("Done").named(DONE),
        );
        let right = centre.width(ui) + clear.width(ui) + done.width(ui) + 2.0 * tokens::SPACE_S;
        ui.add_space((ui.available_width() - right).max(0.0));
        let same_place = |region: &SharpRegion| {
            SharpRegion { strength: SharpRegion::CENTRE.strength, ..*region } == SharpRegion::CENTRE
        };
        let marked = regions.as_slice().iter().position(same_place);
        let can_centre = marked.is_some() || !regions.is_full();
        let centre = ui.add_enabled_ui(can_centre, |ui| centre.show(ui).clicked()).inner;
        if centre {
            let index = marked.or_else(|| {
                let index = regions.push(SharpRegion::CENTRE);
                edit = Some((regions, When::Now));
                index
            });
            board.picked = index;
            board.focus = index;
        }
        let can_clear = !regions.is_empty() || board.cleared.is_some();
        let clear = ui.add_enabled_ui(can_clear, |ui| clear.show(ui).clicked()).inner;
        if clear && edit.is_none() {
            board.picked = None;
            let back = board.cleared.take();
            board.cleared = back.is_none().then_some(regions);
            edit = Some((back.unwrap_or(SharpRegions::NONE), When::Now));
        }
        let done = done.show(ui);
        if is_new {
            done.request_focus();
        }
        (edit, done.clicked())
    })
    .inner
}

/// The picture, dimmed, with every region at full brightness under its frame and its strength
/// (module doc, The board).
fn paint(
    ui: &Ui,
    board: &Board,
    (rect, frame): (Rect, Rect),
    regions: SharpRegions,
    still: Option<&TextureHandle>,
) {
    let palette = theme::palette(ui.ctx());
    let dark = theme::DARK;
    let painter = ui.painter().with_clip_rect(rect);
    let still = still.map(TextureHandle::id);
    // The part of the still that `part` of the board shows.
    let uv = |part: Rect| {
        let at = |point: Pos2| ((point - frame.min) / frame.size()).to_pos2();
        Rect::from_min_max(at(part.min), at(part.max))
    };
    if let Some(still) = still {
        // Black bars beside a picture of another shape than the box: it is never stretched.
        ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, Color32::BLACK);
        let tint = Color32::WHITE.gamma_multiply(DIMMED);
        let fills = frame.width() + 0.5 > rect.width() && frame.height() + 0.5 > rect.height();
        let corners = if fills { tokens::RADIUS_CONTROL } else { 0 };
        let shape = RectShape::filled(frame, corners, tint);
        ui.painter().add(shape.with_texture(still, uv(frame)));
    } else {
        ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, dark.deep);
        let line = Stroke::new(1.0, dark.line);
        for third in [1.0, 2.0] {
            painter.vline(rect.left() + rect.width() * third / 3.0, rect.y_range(), line);
            painter.hline(rect.x_range(), rect.top() + rect.height() * third / 3.0, line);
        }
        let (centre, arm) = (rect.center(), tokens::SPACE_S);
        let mark = Stroke::new(1.0, dark.text_faint);
        painter.hline(centre.x - arm..=centre.x + arm, centre.y, mark);
        painter.vline(centre.x, centre.y - arm..=centre.y + arm, mark);
    }
    let new = board.drag.filter(|drag| drag.index().is_none()).map(|drag| (None, drag.shown));
    let shown = regions
        .as_slice()
        .iter()
        .enumerate()
        .map(|(index, region)| (Some(index), board.shown(index, *region)));
    for (index, region) in shown.chain(new) {
        let at = on_picture(frame, region);
        if let Some(still) = still {
            painter.image(still, at, uv(at), Color32::WHITE);
        } else {
            painter.rect_filled(at, 0, dark.raise);
        }
        let is_picked = index.is_none() || index == board.picked;
        let stroke = if is_picked {
            Stroke::new(2.0, palette.accent)
        } else {
            Stroke::new(1.0, dark.text_primary.gamma_multiply(0.8))
        };
        painter.rect_stroke(at, 0, stroke, StrokeKind::Inside);
        paint_strength(ui, &painter, at, region.strength);
    }
    let edge = Stroke::new(1.0, palette.line);
    ui.painter().rect_stroke(rect, tokens::RADIUS_CONTROL, edge, StrokeKind::Inside);
}

/// The region's strength as a word in its top left corner, where the region has the room.
fn paint_strength(ui: &Ui, painter: &egui::Painter, region: Rect, strength: Sharpness) {
    let dark = theme::DARK;
    let font = TypeRole::Small.font();
    let words = text::line(ui, strength.label(), font, dark.text_primary, f32::INFINITY);
    let pad = vec2(tokens::SPACE_XS + 2.0, 2.0);
    let plate = Rect::from_min_size(region.min + vec2(4.0, 4.0), words.size() + 2.0 * pad);
    if !region.shrink(2.0).contains_rect(plate) {
        return;
    }
    painter.rect_filled(plate, tokens::RADIUS_TILE, Color32::BLACK.gamma_multiply(0.6));
    painter.galley(plate.min + pad, words, dark.text_primary);
}

/// A corner grip of the picked region.
fn paint_grip(ui: &Ui, centre: Pos2) {
    let palette = theme::palette(ui.ctx());
    let grip = Rect::from_center_size(centre, vec2(GRIP, GRIP));
    ui.painter().rect_filled(grip, 2, theme::DARK.text_primary);
    ui.painter().rect_stroke(grip, 2, Stroke::new(1.5, palette.accent), StrokeKind::Outside);
}

/// Where an image of `image` size lies in `rect`: as large as fits, at its own shape, in the
/// middle (`object-fit: contain`).
pub(super) fn fitted(image: egui::Vec2, rect: Rect) -> Rect {
    if image.x <= 0.0 || image.y <= 0.0 {
        return rect;
    }
    let scale = (rect.width() / image.x).min(rect.height() / image.y);
    Rect::from_center_size(rect.center(), image * scale)
}

/// `region` on the picture at `rect`.
fn on_picture(rect: Rect, region: SharpRegion) -> Rect {
    let min = on_picture_point(rect, (region.x, region.y));
    let far = (region.x.saturating_add(region.width), region.y.saturating_add(region.height));
    Rect::from_min_max(min, on_picture_point(rect, far))
}

fn on_picture_point(rect: Rect, (x, y): Point) -> Pos2 {
    let unit = f32::from(REGION_UNIT);
    rect.min + vec2(f32::from(x) / unit * rect.width(), f32::from(y) / unit * rect.height())
}

/// The place of `at` on the picture at `rect` in the model's units; a pointer beside the
/// picture is at its nearest edge.
fn to_point(rect: Rect, at: Pos2) -> Point {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=REGION_UNIT before the cast"
    )]
    let along = |at: f32, low: f32, side: f32| {
        let unit = f32::from(REGION_UNIT);
        ((at - low) / side.max(1.0) * unit).round().clamp(0.0, unit) as u16
    };
    (along(at.x, rect.left(), rect.width()), along(at.y, rect.top(), rect.height()))
}
