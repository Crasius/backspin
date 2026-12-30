//! One canvas for the overlay: the picture with the parts on it, the same in the Settings' overlay
//! page and on the clip editor's player.
//!
//! - **Stages, one picture**. At Layout ([`Stage::Layout`]) the layers are parts: a click selects one
//!   (the inspector shows it), a drag moves it, its corner handles size it, all on the snap lines
//!   (`crate::part`). The stage of a layer's pieces ([`Stage::Pieces`]) is reached by its tab, a
//!   double-click on the layer or Enter on it ([`Editing::step_in`]): the same picture zooms until
//!   the shown pieces are large, the scene and the other layers stay under them dimmed 30 % and take
//!   no clicks, and the pieces are moved, sized, picked and hidden (`crate::arrange`). A click beside
//!   them only lets the picked one go; the stage is left by its tab or Escape. At Background (the
//!   settings') the picture is the Layout's; the tray holds the choice.
//! - **Zoom** is one view for every stage (`crate::view`): the wheel zooms at the pointer, a drag
//!   on the picture's ground pans while it is zoomed. Settings draws the zoom and map on
//!   the scene. The Viewer keeps both in its details card so no control covers a piece.
//!   At Fit the parts are true to the picture.
//! - **What is behind the parts** is the caller's ([`Ground`]): the drawn sample scene
//!   (`crate::scene`), a still (a game's newest clip's, or the frame of a clip the settings'
//!   page picked as its backdrop), or the clip's video, which the editor's player paints at
//!   [`picture`] itself.
//! - **The selected part** shows the safe area of the snap lines as a dashed line, its outline in
//!   the accent colour, its four corner handles and a name tag with its size.
//! - **Cost.** Nothing here asks for a frame but the zoom's move, and only while it runs
//!   (`crate::view::Camera`); under reduced motion the view changes without a move.

use std::collections::HashMap;

use backspin_contract::layer::UNIT;
use bsp_i18n::{Text, t, text};
use bsp_model::clip::InputOverlay;
use egui::accesskit::Role;
use egui::{
    Color32, CursorIcon, FontId, Id, Key, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    TextureHandle, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::{self, motion, tokens};
use ui_widgets::controls::buttons::Button;
use ui_widgets::picture::{PALETTE as PICTURE, black, white};

use crate::film::{self, Lies};
use crate::layers::{LayerOf, Layers};
use crate::panel::Memo;
use crate::scene::Scene;
use crate::view::{Camera, View};
use crate::{Ctx, Editing, Part, Target, arrange, drawn, rules, snap};

/// The dim over the scene inside the pieces (30 %).
const DIM: f32 = 0.3;
/// The things on the picture: their distance from its edges, their height and corners, the map's
/// size.
const INSET: f32 = tokens::SPACE_M;
const CHIP: f32 = tokens::CONTROL_HEIGHT_SMALL;
const CHIP_PAD: f32 = 10.0;
const MAP: Vec2 = vec2(160.0, 90.0);
/// The room kept around the pieces when stepping in: one unit at Fit, and the room the zoom
/// chip takes above them (ours).
pub(crate) const STEP_MARGIN: f32 = 1.0;
const ROOM_INSET: f32 = tokens::SPACE_XL;
const ROOM_TOP: f32 = 52.0;
/// The words of the zoom chip at Fit.
const FIT: Text = text!("zoom.fit");

/// What the editor works on (module doc): one tab each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Layout,
    /// The pieces of a layer.
    Pieces(Part),
    /// The settings' choice of what stands behind the parts.
    Background,
}

impl Stage {
    pub fn label(self, layers: &Layers) -> &str {
        match self {
            Self::Layout => t!("stage.layout"),
            Self::Pieces(part) => {
                let pieces = layers.get(part).and_then(|own| own.pieces());
                pieces.map_or("", |own| own.words.stage.as_str())
            }
            Self::Background => t!("stage.background"),
        }
    }
}

/// What the canvas keeps between frames.
#[derive(Default)]
pub struct Canvas {
    pub stage: Stage,
    pub(crate) camera: Camera,
    /// The picture fitted in its room on the last frame: what changes from the tray and the
    /// inspector keep the pieces in place on.
    pub fit: Option<Rect>,
    /// The visible picture on the last frame, inside its insets: where stepping in frames
    /// the pieces.
    pub(crate) room: Option<Rect>,
    /// The box of each layer of pieces on the picture at Fit on the last frame, and its unit there.
    pub(crate) at_fit: HashMap<Part, (Rect, f32)>,
    zoom_text: Memo<u32>,
    /// The selected part's name tag, per part (`crate::part`).
    pub(crate) tags: HashMap<Part, Memo<u32>>,
    scene: Scene,
    map_scene: Scene,
    /// The shortcut sheet of the tray is open (`crate::tray`).
    pub is_sheet_open: bool,
    /// Counts the steps in and out of the pieces: an inspector salts its scroll with it, so each
    /// stage starts at its top.
    visits: u32,
}

impl Canvas {
    /// The zoom over Fit the camera rests at or moves to.
    pub fn zoom(&self) -> f32 {
        self.camera.aim().zoom
    }

    /// What an inspector salts its scroll with (the field's doc).
    pub fn visits(&self) -> u32 {
        self.visits
    }

    /// One more step in or out.
    pub(crate) fn visit(&mut self) {
        self.visits = self.visits.wrapping_add(1);
    }

    /// Goes back to Fit with a move.
    pub fn fit_view(&mut self) {
        let fit = self.fit.unwrap_or(Rect::ZERO);
        self.camera.go(View::FIT, None, fit, 0.0);
    }
}

/// Where the canvas stands: its room on screen, which clips everything on it, and the picture
/// fitted in it.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub room: Rect,
    pub fit: Rect,
}

/// What stands behind the parts (module doc).
pub enum Ground<'a> {
    /// The drawn sample scene.
    Scene,
    /// A still: a game's newest clip's, or a frame the caller picked.
    Still(&'a TextureHandle),
    /// The clip's video, painted by the caller at [`picture`].
    Video,
}

/// The picture on screen this frame for a canvas whose picture is fitted at `fit`: where a caller
/// that paints the ground itself (the editor's player) paints it.
pub fn picture<B>(ui: &Ui, edit: &Editing<B>, fit: Rect) -> Rect {
    let (now, seconds) = timing(ui);
    edit.canvas.camera.at(now, fit, seconds).picture(fit)
}

fn timing(ui: &Ui) -> (f64, f32) {
    (ui.input(|input| input.time), motion::seconds(ui.ctx(), motion::MEDIUM))
}

/// What the canvas did with the pointer this frame, for the caller's own clicks.
pub struct Shown {
    /// The ground under the parts: a click that no part took.
    pub ground: Response,
}

/// The canvas in `frame` (module doc); `name` is what screen readers call the picture.
pub fn show<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    frame: Frame,
    (ground, name): (Ground<'_>, &str),
) -> Shown {
    let (now, seconds) = timing(ui);
    let canvas = &mut ctx.edit.canvas;
    canvas.fit = Some(frame.fit);
    let visible = frame.fit.intersect(frame.room);
    let room = if matches!(ground, Ground::Video) {
        visible.shrink(INSET)
    } else {
        Rect::from_min_max(
            visible.min + vec2(ROOM_INSET, ROOM_TOP),
            visible.max - Vec2::splat(ROOM_INSET),
        )
    };
    ctx.edit.canvas.room = Some(room);
    let canvas = &mut ctx.edit.canvas;
    if canvas.camera.tick(now, seconds) {
        ui.ctx().request_repaint();
    }
    let view = canvas.camera.at(now, frame.fit, seconds);
    let picture = view.picture(frame.fit);

    let clip = ui.clip_rect().intersect(frame.room);
    let mut child = ui.new_child(UiBuilder::new().max_rect(frame.room));
    child.set_clip_rect(clip);
    let ui = &mut child;
    // The canvas zooms itself; its parts and their handles overlap by design.
    ui_theme::surfaces::mark_self_zoom(ui, frame.room);
    let ground_id = Id::unique("overlay canvas ground");
    let ground_response = ui.interact(frame.room, ground_id, Sense::click_and_drag());
    ground_response.widget_info(|| WidgetInfo::labeled(Role::Image, true, name));
    let painter = ui.painter().clone();
    match ground {
        Ground::Scene => ctx.edit.canvas.scene.paint(&painter, picture),
        Ground::Still(still) => {
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            painter.image(still.id(), picture, uv, Color32::WHITE);
        }
        Ground::Video => {}
    }
    zoom_and_pan(ui, ctx.edit, frame, (view, &ground_response));
    match ctx.edit.canvas.stage {
        Stage::Layout | Stage::Background => picture_level(ui, ctx, frame, picture),
        Stage::Pieces(part) => pieces_level(ui, ctx, part, (frame, picture), &ground_response),
    }
    if !matches!(ground, Ground::Video) {
        zoom_chip(ui, ctx.edit, visible);
        let view = ctx.edit.canvas.camera.at(now, frame.fit, seconds);
        if !view.is_fit() {
            let size = vec2(MAP.x, MAP.x * frame.fit.height() / frame.fit.width().max(1.0));
            let rect = Rect::from_min_size(visible.max - size - Vec2::splat(INSET), size);
            map(ui, ctx.edit, (frame.fit, rect), (view, &ground));
        }
    }
    Shown { ground: ground_response }
}

/// The wheel zooms at the pointer, a drag on the ground pans while zoomed (module doc, Zoom).
fn zoom_and_pan<B>(
    ui: &Ui,
    edit: &mut Editing<B>,
    frame: Frame,
    (view, ground): (View, &Response),
) {
    let is_held = edit.drag.is_some() || edit.piece_drag.is_some();
    if is_held {
        return;
    }
    if ground.dragged() && !view.is_fit() {
        let by = ground.drag_delta();
        edit.canvas.camera.set(view.panned(frame.fit, by));
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        return;
    }
    let pointer = ui.input(|input| input.pointer.hover_pos());
    let Some(pointer) =
        pointer.filter(|at| ui.rect_contains_pointer(frame.room) && frame.room.contains(*at))
    else {
        return;
    };
    let scroll = ui.input(|input| input.smooth_scroll_delta.y);
    if scroll != 0.0 {
        let to = view.zoomed_at(frame.fit, pointer, View::wheel_factor(scroll));
        edit.canvas.camera.set(to);
        ui.ctx().request_repaint();
    }
}

/// The parts at Layout (module doc, Stages).
fn picture_level<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, frame: Frame, picture: Rect) {
    if ctx.edit.selected.is_some() {
        safe_area(ui, picture);
    }
    let enter = ui.input(|input| input.key_pressed(Key::Enter));
    let layers = ctx.layers;
    let selected = ctx.edit.selected;
    let shows =
        |own: &LayerOf, overlay: &InputOverlay| own.is_on(overlay) || selected == Some(own.part);
    for (part, response) in lying(ui, ctx, picture, shows, true) {
        if response.clicked() || response.drag_started() {
            ctx.edit.select(part);
        }
        let steps_in = response.double_clicked() || (response.has_focus() && enter);
        if steps_in && layers.get(part).is_some_and(|layer| layer.pieces().is_some()) {
            ctx.edit.step_in(part);
        }
    }
    // Where the pieces stand at Fit, for the next step in.
    ctx.edit.canvas.at_fit.clear();
    for layer in layers.of_pieces() {
        let drawn = ctx.edit.drawn(layer.part);
        let Some(rect) = drawn.rect else { continue };
        let view = View::of_picture(frame.fit, picture);
        let share = |at: Pos2| view.to_picture(frame.fit, at);
        let (min, max) = (share(rect.min), share(rect.max));
        let on_fit = |share: Vec2| frame.fit.min + share * frame.fit.size();
        let boxed = Rect::from_min_max(on_fit(min), on_fit(max));
        let units = f32::from(drawn.layout.height.max(1)) / f32::from(UNIT);
        ctx.edit.canvas.at_fit.insert(layer.part, (boxed, boxed.height() / units));
    }
}

/// All that lies over `picture`, each over the one before (`crate::film::stack`) and of the layers those that
/// `shows` says yes to, handled by the user when `is_live`; the responses then.
pub fn lying<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    picture: Rect,
    shows: impl Fn(&LayerOf, &InputOverlay) -> bool,
    is_live: bool,
) -> Vec<(Part, Response)> {
    let layers = ctx.layers;
    let mut pressed = Vec::new();
    for lies in film::stack(layers, &ctx.target.overlay().films) {
        let (part, response) = match lies {
            Lies::Layer(part) => {
                if !layers.get(part).is_some_and(|own| shows(own, ctx.target.overlay())) {
                    continue;
                }
                (part, drawn::show(ui, ctx, part, picture, is_live))
            }
            Lies::Film(id) => (Part::of_film(id), film::show(ui, ctx, id, picture, is_live)),
        };
        pressed.extend(response.map(|response| (part, response)));
    }
    pressed
}

/// Inside the pieces of `part` (module doc, Stages): the other layers shown, the scene dimmed, the
/// pieces large.
fn pieces_level<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    part: Part,
    (frame, picture): (Frame, Rect),
    ground: &Response,
) {
    let layers = ctx.layers;
    lying(ui, ctx, picture, |own, overlay| own.part != part && own.is_on(overlay), false);
    ui.painter().rect_filled(frame.room, 0, black(DIM));
    let Some(layer) = layers.get(part) else { return };
    let place = layer.look(ctx.target.overlay()).place;
    let extent = drawn::arrange_shown(ctx, part);
    let rect = rules::part_rect(place, extent, picture);
    if !drawn::paint_shown(ui, ctx, layer, (rect, picture)) {
        return;
    }
    // A click beside the pieces lets the picked one go; it never leaves the stage.
    if ground.clicked() {
        ctx.edit.picked = None;
    }
    arrange::stage(ui, ctx, layer, (picture, rect), frame.room);
}

/// The safe area the snap lines stop at, as a dashed line (module doc, The selected part).
fn safe_area(ui: &Ui, picture: Rect) {
    let inset = snap::MARGIN_SHARE * picture.height();
    let safe = picture.shrink(inset);
    let stroke = Stroke::new(1.0, white(0.28));
    let corners = [safe.left_top(), safe.right_top(), safe.right_bottom(), safe.left_bottom()];
    let mut path = corners.to_vec();
    path.push(safe.left_top());
    ui.painter().extend(Shape::dashed_line(&path, stroke, 6.0, 5.0));
}

/// A plate on the picture (`.onpic`) at `rect`.
fn plate(ui: &Ui, rect: Rect) {
    let edge = Stroke::new(1.0, white(0.14));
    let fill = Color32::from_rgba_unmultiplied(18, 18, 20, 209);
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, edge, StrokeKind::Inside);
}

fn chip_font() -> FontId {
    FontId::new(12.0, fonts::family(TextWeight::Medium))
}

/// The Viewer puts Fit and the map beside Layout and Keys, even in the smallest window.
pub fn viewer_tools<B>(ui: &mut Ui, edit: &mut Editing<B>) {
    let Some(fit) = edit.canvas.fit else { return };
    let (now, seconds) = timing(ui);
    let view = edit.canvas.camera.at(now, fit, seconds);
    let button = Button::secondary(zoom_words(&mut edit.canvas))
        .small()
        .named(t!("zoom.name"))
        .tooltip(t!("zoom.tooltip"));
    let gap = (ui.available_width() - button.width(ui)).max(0.0);
    ui.add_space(gap);
    let response = button.show(ui);
    if response.clicked() {
        edit.canvas.fit_view();
    }
    if !view.is_fit() && gap > tokens::SPACE_S {
        let scale = ((gap - tokens::SPACE_S) / fit.width()).min(CHIP / fit.height());
        let size = fit.size() * scale;
        let edge = response.rect.left_center() - vec2(tokens::SPACE_S, 0.0);
        let rect = Rect::from_center_size(edge - vec2(size.x / 2.0, 0.0), size);
        map(ui, edit, (fit, rect), (view, &Ground::Video));
    }
}

fn zoom_words(canvas: &mut Canvas) -> &str {
    let percent = whole_percent(canvas.zoom());
    if percent == 100 {
        FIT.get()
    } else {
        canvas.zoom_text.of(percent, |percent| format!("{percent}\u{a0}%"))
    }
}

/// Settings keeps its zoom control on the sample picture.
fn zoom_chip<B>(ui: &mut Ui, edit: &mut Editing<B>, visible: Rect) {
    let words = zoom_words(&mut edit.canvas);
    let galley = text::line(ui, words, chip_font(), PICTURE.text_control, f32::INFINITY);
    let width = (galley.size().x + 2.0 * CHIP_PAD).max(48.0);
    let rect = Rect::from_min_size(
        pos2(visible.right() - INSET - width, visible.top() + INSET),
        vec2(width, CHIP),
    );
    let response = ui.interact(rect, Id::unique("overlay canvas zoom"), Sense::click());
    let value = words.to_owned();
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, true, t!("zoom.name"));
        info.current_text_value = Some(value.clone());
        info
    });
    plate(ui, rect);
    if response.hovered() {
        ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, white(0.06));
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, PICTURE.text_control);
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    if response.clicked() {
        edit.canvas.fit_view();
    }
    response.on_hover_text(t!("zoom.tooltip"));
}

/// `zoom` in whole percent.
fn whole_percent(zoom: f32) -> u32 {
    crate::panel::whole(zoom * 100.0)
}

/// While zoomed, show each part and the visible area relative to the whole picture.
fn map<B>(
    ui: &Ui,
    edit: &mut Editing<B>,
    (fit, rect): (Rect, Rect),
    (view, ground): (View, &Ground<'_>),
) {
    let size = rect.size();
    let painter = ui.painter_at(rect.expand(2.0));
    painter.rect_filled(rect, tokens::RADIUS_SMALL, PICTURE.deep);
    match ground {
        Ground::Scene => edit.canvas.map_scene.paint(&ui.painter_at(rect), rect),
        Ground::Still(still) => {
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            painter.image(still.id(), rect, uv, Color32::WHITE);
        }
        Ground::Video => {}
    }
    let picture = view.picture(fit);
    let on_map = |part: Rect| {
        let share = |at: Pos2| (at - picture.min) / picture.size().max(Vec2::splat(1.0));
        Rect::from_min_max(rect.min + share(part.min) * size, rect.min + share(part.max) * size)
    };
    for part in edit.drawn.values().filter_map(|drawn| drawn.rect) {
        painter.rect_filled(on_map(part).intersect(rect), 1, white(0.45));
    }
    painter.rect_stroke(
        rect,
        tokens::RADIUS_SMALL,
        Stroke::new(1.0, white(0.3)),
        StrokeKind::Outside,
    );
    let seen = view.seen(fit);
    let shown = Rect::from_min_max(
        rect.min + seen.min.to_vec2() * size,
        rect.min + seen.max.to_vec2() * size,
    );
    painter.rect_stroke(
        shown.intersect(rect),
        2,
        Stroke::new(1.5, Color32::WHITE),
        StrokeKind::Inside,
    );
}

/// The name tag above a selected part or picked piece: `words` on the inverse fill, above `over`
/// on `picture`, under it where the picture's top is too near.
pub(crate) fn tag(ui: &Ui, over: Rect, words: &str, picture: Rect) {
    let palette = theme::palette(ui.ctx());
    let font = FontId::new(11.0, fonts::family(TextWeight::Medium));
    let galley = text::line(ui, words, font, palette.on_inverse, f32::INFINITY);
    let size = vec2(galley.size().x + 14.0, 20.0);
    let above = over.top() - tokens::SPACE_S - size.y;
    let top = if above < picture.top() { over.bottom() + tokens::SPACE_S } else { above };
    let rect = Rect::from_min_size(pos2(over.left(), top), size);
    ui.painter().rect_filled(rect, 5, palette.inverse);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, palette.on_inverse);
}

/// The danger or plain words at the foot of the canvas (a refused drop, `crate::arrange`).
pub(crate) fn message(ui: &Ui, room: Rect, words: &str, ink: Color32) {
    let galley = text::line(ui, words, chip_font(), ink, room.width() - 4.0 * INSET);
    let size = vec2(galley.size().x + 2.0 * CHIP_PAD, CHIP);
    let rect = Rect::from_min_size(
        pos2(room.center().x - size.x / 2.0, room.bottom() - INSET - size.y),
        size,
    );
    plate(ui, rect);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
}
