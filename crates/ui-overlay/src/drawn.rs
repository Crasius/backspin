//! A layer on the picture: the drawing its add-on made of the frame on screen, and where the layer
//! stands; how the user moves and sizes it is every layer's ([`part`]).
//!
//! - **What is asked for** (`Drawn::ask`): the frames around the moment (`crate::frames`), in the
//!   user's look, for the pixels the layer has here, with the pieces it shows and what they read.
//!   Under reduced motion the add-on draws one that stands still.
//! - **What is drawn.** The add-on's shapes as they are (`ui_view::drawing::Laid`), clipped to the
//!   picture. While the newest answer is on its way the last drawing stands, at the size the layer
//!   has now, so a drag, a slider and a scrub show at once.
//! - **A size that changes** from frame to frame, a corner's drag or the canvas's zoom, asks for one
//!   moment at a time and not for stretches nobody would see.
//! - **No data, no layer.** An add-on that finds nothing to draw in a clip sends an empty drawing;
//!   the layer is not there then, for the pointer too. A layer of pieces the user hid all of is.
//! - **Over a clip that plays** the layer goes on without the page, where the caller has a way for it
//!   ([`Plays`], `crate::roll`).
//! - **Cost.** The shapes are laid out only when what they are made from changes (`Key`), and the
//!   question is written again only then.

use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::drawing::Drawing;
use backspin_contract::input::About as Input;
use backspin_contract::layer::{Drawn as Asked, Placed};
use backspin_contract::link::About;
use backspin_contract::place::Content;
use backspin_contract::{Blob, encode};
use bsp_model::clip::overlay::LayerLook;
use egui::{Rect, Response, Ui, UiBuilder};
use ui_theme::theme::{self, motion};
use ui_view::drawing::{Ink, Laid};
use ui_view::{Pictures, Places};

use crate::arrange::Board;
use crate::frames::{Moment, Stretch};
use crate::layers::LayerOf;
use crate::part;
use crate::pieces::{Layout, PieceKey, Shows, arrange};
use crate::roll::{Come, Plays, Roll};
use crate::rules::{self, Extent};
use crate::{Ctx, Part, Target};

/// The picture height a look's pixel sizes are stated for.
pub(crate) const LOOK_HEIGHT: f32 = 1080.0;

/// How strong the selected layer is drawn while it does not show, so that its options can be set (ours).
const FAINT: f32 = 0.35;

/// The places that show a layer at one time, each with a view of its own.
const VIDEO: u8 = 0;
pub(crate) const PICTURE: u8 = 1;
pub(crate) const PREVIEWS: [u8; 2] = [2, 3];

/// The clip the layers are drawn over: what its input holds and what of it is on the screen.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub clip: ClipId,
    pub input: &'a Input,
    pub moment: Moment,
    pub places: &'a Places,
}

/// What the question to the add-on was written from.
#[derive(Clone, PartialEq)]
struct Asks {
    clip: ClipId,
    look: LayerLook,
    /// The layer's width and height and the look's pixel, in pixels of the screen.
    size: [u32; 3],
    is_still: bool,
}

/// What the shapes on screen were laid out from (module doc, Cost).
struct Key {
    /// The drawing: the answer it came in and which of its frames it is.
    drawing: (Arc<Content>, usize),
    rect: Rect,
    per_point: u32,
    /// The palette the words were laid out under: a theme switch loads the fonts again, and
    /// a galley laid out before reads from the old atlas.
    is_dark: bool,
}

impl Key {
    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.drawing.0, &other.drawing.0)
            && (self.drawing.1, self.rect, self.per_point, self.is_dark)
                == (other.drawing.1, other.rect, other.per_point, other.is_dark)
    }
}

/// A layer as drawn in one place, and where it stood on the last frame.
#[derive(Default)]
pub struct Drawn {
    asks: Option<(Asks, Blob)>,
    /// The drawing on the screen, with the clip it is of.
    last: Option<(ClipId, Arc<Content>, usize)>,
    /// Its drawings over a clip that plays.
    roll: Roll,
    key: Option<Key>,
    laid: Laid,
    /// What the pieces were arranged from.
    arranged: Option<LayerLook>,
    shows: Shows,
    pub(crate) layout: Layout,
    pub rect: Option<Rect>,
    /// How often its shapes were laid out.
    pub builds: u64,
    /// The drawing on screen is the one of the moment.
    pub is_traced: bool,
}

/// What a layer is painted from.
#[derive(Clone, Copy)]
pub(crate) struct Scene<'a> {
    pub source: Source<'a>,
    pub layer: &'a LayerOf,
    pub look: &'a LayerLook,
    pub board: Option<&'a Board>,
    pub plays: Option<&'a Plays>,
    /// Which place of the app it is in.
    pub surface: u8,
    /// A pixel of the look in points.
    pub scale: f32,
}

impl Drawn {
    /// The box of `layer` in `look`: its pieces arranged, unless they are the ones arranged.
    pub(crate) fn arranged(&mut self, layer: &LayerOf, look: &LayerLook) -> Extent {
        let Some(pieces) = layer.pieces() else { return layer.square() };
        let is_same = self.arranged.as_ref().is_some_and(|own| {
            (&own.set, &own.pieces, &own.places) == (&look.set, &look.pieces, &look.places)
        });
        if !is_same {
            self.arranged = Some(look.clone());
            self.shows = Shows::of(pieces, look);
            self.layout = arrange(pieces, self.shows.shown(), &self.shows.places);
        }
        layer.board(self.layout.width, self.layout.height)
    }

    /// The drawing on the screen, unless the add-on found nothing to draw.
    fn drawing(&self) -> Option<&Drawing> {
        let (_, content, at) = self.last.as_ref()?;
        let Content::Frames(frames) = &**content else { return None };
        frames.get(*at).filter(|drawing| !drawing.shapes.is_empty())
    }

    /// Whether the layer is there on `clip` (module doc, No data, no layer).
    fn is_there(&self, layer: &LayerOf, source: Source<'_>) -> bool {
        let is_hidden = layer.pieces().is_some() && self.layout.pieces.is_empty();
        let has_input = source.input.has_keys || source.input.has_mouse;
        self.last.as_ref().is_some_and(|last| last.0 == source.clip)
            && (self.drawing().is_some() || (is_hidden && has_input))
    }

    /// Takes what shows by now of a layer that went on without the page (`crate::roll`).
    fn catch_up(&mut self, source: Source<'_>) {
        let last = self.last.as_mut().filter(|last| last.0 == source.clip);
        if let Some((last, (content, at))) = last.zip(self.roll.now(&source.moment)) {
            (last.1, last.2) = (content, at);
        }
    }

    /// Asks the add-on for `scene` at `rect` and takes what has come (module doc).
    pub(crate) fn ask(&mut self, ui: &Ui, scene: Scene<'_>, rect: Rect) {
        let Scene { source, layer, look, board, plays, surface, scale } = scene;
        self.catch_up(source);
        let per_point = ui.ctx().pixels_per_point();
        let [width, height, pixel] =
            [rect.width(), rect.height(), scale].map(|points| rounded(points * per_point));
        let size = [width, height, pixel].map(f32::to_bits);
        let is_still = !motion::is_on(ui.ctx());
        let is_same = self.asks.as_ref().is_some_and(|(asks, _)| {
            (asks.clip, asks.size, asks.is_still) == (source.clip, size, is_still)
                && is_drawn_alike(&asks.look, look)
        });
        if !is_same {
            let drawn = asked(
                (layer, look, board),
                (&self.shows, &self.layout),
                (surface, [width, height], pixel, is_still),
            );
            let asks = Asks { clip: source.clip, look: look.clone(), size, is_still };
            self.asks = Some((asks, Blob(encode(&drawn))));
        }
        let Some((_, drawn)) = &self.asks else { return };
        let (mut now, mut come): (_, Vec<Come>) = (None, Vec::new());
        let mut show = |stretch: &Stretch| {
            let about = About::Frames {
                clip: source.clip,
                from: stretch.from,
                step_us: source.moment.steps.us(),
                count: stretch.count,
                surface,
                drawn: drawn.clone(),
            };
            let content = source.places.show(&layer.added, about);
            let Some(content) = content else { return };
            if stretch.count > 1 {
                come.push((stretch.first, Arc::clone(&content)));
            }
            if let Some(at) = stretch.shown {
                now = Some((source.clip, content, at));
            }
        };
        if is_same {
            source.moment.stretches().iter().for_each(&mut show);
        } else {
            source.moment.alone().iter().for_each(&mut show);
        }
        if plays.is_some() {
            self.roll.take(come, &source.moment);
        } else {
            self.roll.rest();
        }
        self.is_traced = now.is_some();
        if let Some(now) = now {
            self.last = Some(now);
        } else if self.last.as_ref().is_some_and(|last| last.0 != source.clip) {
            self.last = None;
        }
    }

    /// Paints what the add-on drew for `scene` at `rect`, clipped to `clip`.
    pub(crate) fn paint(
        &mut self,
        ui: &Ui,
        scene: Scene<'_>,
        (rect, clip): (Rect, Rect),
        pictures: &mut dyn Pictures,
    ) {
        self.ask(ui, scene, rect);
        if !self.goes_on(ui, scene, (rect, clip)) {
            self.show(ui, scene.layer, (rect, clip), pictures);
        }
    }

    /// Paints it so that it goes on without the page, if it can (`crate::roll`).
    fn goes_on(&mut self, ui: &Ui, scene: Scene<'_>, (rect, clip): (Rect, Rect)) -> bool {
        let Some(plays) = scene.plays else { return false };
        let painter = ui.painter_at(clip);
        let last = self.last.as_ref().map(|(_, content, at)| (Arc::clone(content), *at));
        if !self.roll.stand(&painter, (rect, scene.source.moment), last) {
            return false;
        }
        self.rect = Some(rect);
        plays(&painter, painter.clip_rect(), self.roll.part(ui.ctx()));
        true
    }

    pub(crate) fn roll(&self) -> &Roll {
        &self.roll
    }

    fn show(
        &mut self,
        ui: &Ui,
        layer: &LayerOf,
        (rect, clip): (Rect, Rect),
        pictures: &mut dyn Pictures,
    ) {
        self.rect = Some(rect);
        let Some((_, content, at)) = self.last.clone() else { return };
        let Content::Frames(frames) = &*content else { return };
        let Some(drawing) = frames.get(at) else { return };
        let palette = theme::on_picture(ui.ctx());
        let mut ink = Ink::new(&palette, &layer.added.addon, pictures);
        let painter = ui.painter_at(clip);
        let key = Key {
            drawing: (Arc::clone(&content), at),
            rect,
            per_point: ui.ctx().pixels_per_point().to_bits(),
            is_dark: ui.visuals().dark_mode,
        };
        if !self.key.as_ref().is_some_and(|own| own.is(&key)) {
            self.key = Some(key);
            self.builds += 1;
            self.laid = Laid::new(&painter, rect, drawing, &ink);
        }
        self.laid.paint(&painter, (rect, drawing), &mut ink);
    }

    /// The layer on the last frame drawn, for the walkthroughs.
    pub fn shown(&self) -> LayerShown {
        let layout = &self.layout;
        let boxes = |rect: Rect| {
            let quarter = rect.height() / f32::from(layout.height.max(1));
            layout.pieces.iter().map(move |own| {
                let at = egui::vec2(f32::from(own.cell.x), f32::from(own.cell.y)) * quarter;
                let size = egui::vec2(f32::from(own.cell.w), f32::from(own.cell.h)) * quarter;
                (own.key, Rect::from_min_size(rect.min + at, size))
            })
        };
        LayerShown {
            rect: self.rect,
            pieces: self.rect.into_iter().flat_map(boxes).collect(),
            drawing: self.rect.and_then(|_| self.drawing().cloned()),
            triangles: self.laid.triangles,
            builds: self.builds,
            is_traced: self.is_traced,
        }
    }
}

/// What the add-on of `layer` is told to draw in `look`, with the pieces that show and what
/// `board` says they read: where, how large in pixels, a pixel of the look in them, and whether it
/// stands still.
/// `pixels` to a 64th: the same box measures a hair more or less at another place.
fn rounded(pixels: f32) -> f32 {
    (pixels * 64.0).round() / 64.0
}

/// Whether an add-on draws the same for both looks: a layer that only moved is asked for no more.
fn is_drawn_alike(own: &LayerLook, look: &LayerLook) -> bool {
    (&own.style, &own.set, &own.pieces, &own.places)
        == (&look.style, &look.set, &look.pieces, &look.places)
}

fn asked(
    (layer, look, board): (&LayerOf, &LayerLook, Option<&Board>),
    (user, layout): (&Shows, &Layout),
    (surface, size, scale, is_still): (u8, [f32; 2], f32, bool),
) -> Asked {
    let shown = user.shown();
    let label = |key: PieceKey| board.map_or("", |board| board.reads(shown, key));
    let placed = layout.pieces.iter().filter_map(|own| {
        let id = layer.pieces()?.all.get(own.key.index())?.id.clone();
        let cell = backspin_contract::layer::Cell(own.cell.x, own.cell.y, own.cell.w, own.cell.h);
        Some(Placed { id, label: label(own.key).to_owned(), cell })
    });
    Asked {
        surface,
        size,
        scale,
        values: layer.values(&look.style),
        pieces: placed.collect(),
        grid: if layer.pieces().is_some() { [layout.width, layout.height] } else { [0; 2] },
        is_still,
    }
}

/// A layer for the frames of an exported video.
#[derive(Clone, Debug, PartialEq)]
pub struct OnFrames {
    /// What its add-on is told to draw.
    pub drawn: Blob,
    /// Where it stands on a frame, in pixels.
    pub rect: Rect,
}

/// `layer` in `look` on frames of `size` pixels of the clip `clip`, whose track holds `input`: the
/// editor's rule for its place and its pieces, in the video's own pixels.
pub fn on_frames(
    layer: &LayerOf,
    look: &LayerLook,
    (clip, input): (ClipId, &Input),
    size: egui::Vec2,
) -> OnFrames {
    let mut own = Drawn::default();
    let extent = own.arranged(layer, look);
    let rect = rules::part_rect(look.place, extent, Rect::from_min_size(egui::Pos2::ZERO, size));
    let board = layer.pieces().map(|pieces| Board::new(layer, pieces, (clip, input)));
    let drawn = asked(
        (layer, look, board.as_ref()),
        (&own.shows, &own.layout),
        (VIDEO, rect.size().into(), size.y / LOOK_HEIGHT, false),
    );
    OnFrames { drawn: Blob(encode(&drawn)), rect }
}

/// A layer on the last frame drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerShown {
    /// Where it stood, when it was drawn.
    pub rect: Option<Rect>,
    /// Its shown pieces, each with its room.
    pub pieces: Vec<(PieceKey, Rect)>,
    /// What its add-on drew.
    pub drawing: Option<Drawing>,
    pub triangles: usize,
    /// How often its shapes were laid out since the editing began.
    pub builds: u64,
    /// The add-on has answered for the moment, also with nothing to draw.
    pub is_traced: bool,
}

/// The layer `part` on `picture`, handled by the user when `is_live` (module doc; [`part`]); its
/// response then. Inside the pieces the canvas draws it itself (`crate::canvas`).
pub fn show<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    part: Part,
    picture: Rect,
    is_live: bool,
) -> Option<Response> {
    let extent = arrange_shown(ctx, part);
    let (layers, source) = (ctx.layers, ctx.source?);
    let layer = layers.get(part)?;
    let place = layer.look(ctx.target.overlay()).place;
    // One that is not there is asked for again: the clip's input may have come.
    let rect = rules::part_rect(place, extent, picture);
    let drawn = ctx.edit.drawn(part);
    drawn.catch_up(source);
    if !drawn.is_there(layer, source) && !ask_shown(ui, ctx, layer, (rect, picture)) {
        return None;
    }
    if !is_live {
        paint(ui, ctx, layer, (rect, picture));
        return None;
    }
    let hand = (part::Hand::Layer(layer), extent);
    let is_on = layer.is_on(ctx.target.overlay());
    Some(part::interact(ui, ctx, hand, (place, picture), |ui, ctx, rect| {
        if is_on {
            paint(ui, ctx, layer, (rect, picture));
            return;
        }
        let mut faint = ui.new_child(UiBuilder::new());
        faint.set_opacity(FAINT);
        paint(&faint, ctx, layer, (rect, picture));
    }))
}

/// Arranges what `part` shows and forgets where it stood; its box.
pub(crate) fn arrange_shown<T: Target>(ctx: &mut Ctx<'_, T>, part: Part) -> Extent {
    let layers = ctx.layers;
    let drawn = ctx.edit.drawn(part);
    drawn.rect = None;
    let look = |layer: &LayerOf| {
        let look = layer.look(ctx.target.overlay());
        drawn.arranged(layer, look)
    };
    layers.get(part).map_or(Extent::of([1.0; 2], 1), look)
}

/// Draws `layer` at `rect` on `picture`; whether it is there (module doc, No data, no layer).
pub(crate) fn paint_shown<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    layer: &LayerOf,
    at: (Rect, Rect),
) -> bool {
    let is_there = ask_shown(ui, ctx, layer, at);
    if is_there {
        paint(ui, ctx, layer, at);
    }
    is_there
}

/// Asks for `layer` at `rect` on `picture`; whether it is there.
fn ask_shown<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    layer: &LayerOf,
    (rect, picture): (Rect, Rect),
) -> bool {
    let Some(source) = ctx.source else { return false };
    with(ctx, layer, picture, |drawn, scene, _| {
        drawn.ask(ui, scene, rect);
        drawn.is_there(layer, source)
    })
    .unwrap_or(false)
}

/// Draws `layer` at `rect` on `picture`.
fn paint<T: Target>(ui: &Ui, ctx: &mut Ctx<'_, T>, layer: &LayerOf, at: (Rect, Rect)) {
    let picture = at.1;
    with(ctx, layer, picture, |drawn, scene, pictures| drawn.paint(ui, scene, at, pictures));
}

/// Hands `act` the layer as drawn on `picture` and what it is painted from; nothing while the clip's
/// input is not read.
fn with<T: Target, R>(
    ctx: &mut Ctx<'_, T>,
    layer: &LayerOf,
    picture: Rect,
    act: impl FnOnce(&mut Drawn, Scene<'_>, &mut dyn Pictures) -> R,
) -> Option<R> {
    let source = ctx.source?;
    let look = layer.look(ctx.target.overlay());
    let board = ctx.edit.texts.board(layer, source).map(|board| &*board);
    let scale = picture.height() / LOOK_HEIGHT;
    let plays = ctx.plays.as_ref();
    let scene = Scene { source, layer, look, board, plays, surface: PICTURE, scale };
    Some(act(ctx.edit.drawn.entry(layer.part).or_default(), scene, ctx.pictures))
}

#[cfg(test)]
#[path = "drawn_tests.rs"]
mod tests;
