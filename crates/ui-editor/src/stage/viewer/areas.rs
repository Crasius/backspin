//! The player as areas add-ons stand in (`ui_view::areas`): the whole of it, and in it its picture,
//! its timeline, its controls, the clip's details and the buttons below them.
//!
//! - **Untouched, it is drawn as it always was**: the areas somebody stands in are looked up once a
//!   frame, and every other one is drawn at once.
//! - **What stands around or beside the timeline, the controls and the buttons** makes room for
//!   itself: the parts are measured with it before anything is drawn, and the picture gives it up,
//!   down to its least size; what is higher then scrolls in its part. Room is made only for what is
//!   there now ([`areas::resolve`]).
//! - **A player of an add-on** has one card in the place of both ([`Places::one_card`]). The scrim,
//!   the arrows to the clips beside this one and the row below the card stay the app's: there are
//!   always a way out and the actions of a cut. A view around the player stands on such a card too,
//!   where it leaves the player less room.
//! - **The areas inside** are the same wherever a view puts them. While a layer of the picture is
//!   chosen, its settings stand where the details do.
//! - What the app lays over the picture (what a copy says, the toasts) follows it to where it is
//!   drawn; a player without a picture has it on its card.
//! - A drag on the timeline that is not there any more, or stands elsewhere, ends as Escape ends it.

use std::cell::Cell;
use std::rc::Rc;

use egui::{Rect, Stroke, Ui, vec2};
use ui_theme::theme;
use ui_theme::theme::tokens::{self, viewer};
use ui_view::areas::{self, Held, SeenIn, Spot, Stood, Surface};
use ui_view::places::Taken;
use ui_view::{Added, Painter};
use ui_widgets::controls::filmstrip::Look;

use super::super::adds::PLAYER;
use super::super::layout::{self, Lanes, More, Places, Timeline};
use super::super::mode::Shows;
use super::super::parts::{self, SIDE_PAD};
use super::super::{Stage, adds, lanes, overlay, strip, video};
use super::{around, cut, panel};
use crate::logic::words::Step;

const PICTURE: &str = "backspin/player/picture";
const TIMELINE: &str = "backspin/player/timeline";
const CONTROLS: &str = "backspin/player/controls";
const DETAILS: &str = "backspin/player/details";
const ACTIONS: &str = "backspin/player/actions";
const ALL: [&str; 6] = [PLAYER, PICTURE, TIMELINE, CONTROLS, DETAILS, ACTIONS];

/// How high the details stand among other parts of a view (our own): their head and some rows.
const DETAILS_HEIGHT: f32 = 360.0;
/// The least of their card the details keep, whatever stands with the buttons below them.
const DETAILS_LEAST: f32 = 200.0;
/// The room between what stands beside the details and the line under it.
const UNDER_DETAILS: f32 = tokens::SPACE_M;
/// The buttons below the details start and end so far from the card's edge, its line included.
const FOOT_PAD: f32 = SIDE_PAD - tokens::SPACE_S + 1.0;

/// Draws the Viewer laid out in `places`; where its parts are now.
pub(in crate::stage) fn show(
    ui: &mut Ui,
    stage: &mut Stage<'_>,
    places: &Places,
    lanes: Lanes,
) -> Places {
    // A player without a picture shows none.
    stage.session.shows = Shows::Nothing;
    let taken = stage.painter.as_ref().map(|own| own.places.taken(PLAYER)).unwrap_or_default();
    let (drawn, game) = (Drawn::default(), &stage.here.game);
    let own = Own { places, lanes, taken: &taken, game, is_replaced: false, drawn: &drawn };
    let room = places.one_card().player().shrink(viewer::CARD_PAD);
    let stood = own.stood(ui, stage, PLAYER, room.width());
    let is_replaced = stood.is_replaced;
    let mut places = if is_replaced {
        places.one_card()
    } else {
        let scrim = places.around.scrim;
        own.settled(ui, stage, places, |more| Places::overlay(scrim, lanes, more))
    };
    around::scrim(ui, stage, places.around.scrim);
    let whole = places.player();
    let own = Own { places: &places, is_replaced, ..own };
    if stood.is_any() {
        let ground = around::Ground::new(ui, whole);
        around::chevron(ui, stage, places.around.previous, Step::Previous);
        let room = if is_replaced { whole.shrink(viewer::CARD_PAD) } else { whole };
        own.area(ui, stage, PLAYER, room);
        if is_replaced {
            around::chevron(ui, stage, places.around.next, Step::Next);
            ground.paint(ui, whole);
        } else if !drawn.player.get().is_some_and(|own| is_same(own, whole)) {
            let window = places.around.scrim.shrink(tokens::SPACE_XS);
            ground.paint(ui, whole.expand(tokens::SPACE_M).intersect(window));
        }
    } else {
        areas::scoped(ui, PLAYER, |ui| own.player(ui, stage, whole));
    }
    cut::actions(ui, stage, places.around.hint);
    if drawn.picture.get().is_none() {
        stage.player.update();
    }
    drawn.found(&mut places);
    stage.details.has_room = drawn.details.get();
    places
}

/// The keys of what add-ons have around and instead of the player's areas.
pub(in crate::stage) fn take_keys(ui: &Ui, painter: &mut Painter<'_>, here: &adds::Here) {
    areas::keys(ui, painter, PLAYER, &here.about);
}

/// Does `then` with the stage's painter, which it has back afterwards; `None` while the app has no
/// add-ons.
fn lent<R>(
    stage: &mut Stage<'_>,
    then: impl FnOnce(&mut Stage<'_>, &mut Painter<'_>, Spot<'_>) -> R,
) -> Option<R> {
    let mut painter = stage.painter.take()?;
    let here = stage.here;
    let spot = Spot { area: PLAYER, about: &here.about, game: Some(&here.game) };
    let done = then(stage, &mut painter, spot);
    stage.painter = Some(painter);
    Some(done)
}

/// Whether two rooms are the same to the eye.
fn is_same(one: Rect, other: Rect) -> bool {
    let near = |one: egui::Pos2, other: egui::Pos2| (one - other).abs().max_elem() < 0.5;
    near(one.min, other.min) && near(one.max, other.max)
}

/// Where the app's own parts were drawn in this frame.
#[derive(Default)]
struct Drawn {
    player: Cell<Option<Rect>>,
    picture: Cell<Option<Rect>>,
    timeline: Cell<Option<Timeline>>,
    controls: Cell<Option<Rect>>,
    details: Cell<bool>,
}

impl Drawn {
    /// Says in `places` where they are.
    fn found(&self, places: &mut Places) {
        places.picture = self.picture.get().unwrap_or(places.around.card);
        places.toasts = places.picture;
        places.controls = self.controls.get().unwrap_or(Rect::NOTHING);
        let timeline = self.timeline.get();
        places.strip = timeline.map_or(Rect::NOTHING, |own| own.strip);
        places.lane = timeline.map_or(Rect::NOTHING, |own| own.lane);
        places.added = timeline.map_or(Rect::NOTHING, |own| own.added);
    }
}

/// The app's own way of drawing the player's areas.
#[derive(Clone, Copy)]
struct Own<'f> {
    places: &'f Places,
    /// All lanes there are for the timeline.
    lanes: Lanes,
    /// Who stands in the areas, and the clip's game.
    taken: &'f Taken,
    game: &'f str,
    /// The player is an add-on's.
    is_replaced: bool,
    drawn: &'f Drawn,
}

/// The same with the stage, for the areas.
struct Player<'s, 'a, 'f> {
    stage: &'s mut Stage<'a>,
    own: Own<'f>,
}

impl Surface for Player<'_, '_, '_> {
    fn high(&mut self, _: &Ui, _: &mut Painter<'_>, area: &str, width: f32) -> f32 {
        self.own.high(area, width)
    }

    fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, area: &str, rect: Rect) {
        self.own.draw(ui, &mut self.stage.lent(painter), area, rect);
    }

    fn knows(&self, area: &str) -> bool {
        ALL.contains(&area)
    }

    fn held(&self, area: &str) -> Vec<Held> {
        let here = self.stage.here;
        let held = |added: &Rc<Added>, seen_in| {
            let (added, about) = (Rc::clone(added), here.about.clone());
            Held { added, about, seen_in }
        };
        match area {
            PICTURE => {
                let on = overlay::on_picture(self.stage);
                on.iter().map(|own| held(own, SeenIn::Apps)).collect()
            }
            TIMELINE => {
                let told = self.stage.session.told.iter().map(|own| &own.added);
                let all = told.chain(here.lanes.iter().map(|own| &own.added));
                all.map(|own| held(own, SeenIn::Apps)).collect()
            }
            DETAILS => {
                let all = here.panels.iter().chain(&here.details);
                all.map(|own| held(&own.added, SeenIn::Itself)).collect()
            }
            _ => Vec::new(),
        }
    }
}

impl Own<'_> {
    fn is_taken(self, area: &str) -> bool {
        self.taken.has(area, Some(self.game))
    }

    /// Who stands in `area` in this frame.
    fn stood(self, ui: &Ui, stage: &mut Stage<'_>, area: &str, width: f32) -> Stood {
        if !self.is_taken(area) {
            return Stood::default();
        }
        let stood = lent(stage, |stage, painter, spot| {
            let player = &mut Player { stage, own: self };
            areas::resolve(ui, painter, player, spot.at(area), width)
        });
        stood.unwrap_or_default()
    }

    /// Draws `area` with everybody who stands in it.
    fn area(self, ui: &mut Ui, stage: &mut Stage<'_>, area: &str, rect: Rect) {
        if !self.is_taken(area) {
            return areas::scoped(ui, area, |ui| self.draw(ui, stage, area, rect));
        }
        lent(stage, |stage, painter, spot| {
            areas::show(ui, painter, &mut Player { stage, own: self }, spot.at(area), rect);
        });
    }

    /// How much higher `area` is than the app's own, with everybody who stands in it.
    fn more(self, ui: &Ui, stage: &mut Stage<'_>, area: &str, width: f32) -> f32 {
        if !self.is_taken(area) {
            return 0.0;
        }
        let high = lent(stage, |stage, painter, spot| {
            areas::high(ui, painter, &mut Player { stage, own: self }, spot.at(area), width)
        });
        high.map_or(0.0, |high| high - self.high(area, width))
    }

    /// How high the app's own `area` likes to be.
    fn high(self, area: &str, width: f32) -> f32 {
        match area {
            TIMELINE => self.lanes.timeline(),
            CONTROLS => layout::CONTROLS,
            DETAILS => DETAILS_HEIGHT,
            ACTIONS => panel::foot_height(width + 2.0 * FOOT_PAD),
            PICTURE => width * 9.0 / 16.0,
            PLAYER => width * 9.0 / 16.0 + self.lanes.timeline() + layout::CONTROLS,
            _ => 0.0,
        }
    }

    /// Draws the app's own `area`.
    fn draw(self, ui: &mut Ui, stage: &mut Stage<'_>, area: &str, rect: Rect) {
        match area {
            PICTURE => {
                self.drawn.picture.set(Some(rect));
                around::frame(ui, rect);
                video::show(ui, stage, rect.shrink(1.0), video::Frame::Panel);
                parts::round_picture(ui, rect);
            }
            TIMELINE => {
                let own = Timeline::of(rect, self.lanes);
                self.drawn.timeline.set(Some(own));
                cut::times(ui, stage, own.times);
                strip::show(ui, stage, own.strip, Look::Panel);
                overlay::lane::show(ui, stage, own.lane);
                lanes::show(ui, stage, own.added);
            }
            CONTROLS => {
                self.drawn.controls.set(Some(rect));
                super::controls(ui, stage, rect);
            }
            // In the app's own card they reach to its edges.
            DETAILS if !self.is_replaced => {
                self.drawn.details.set(true);
                panel::show(ui, stage, rect.expand2(vec2(SIDE_PAD, 0.0)), super::aside);
            }
            // Among other parts they begin where those do; their scroll bar has its room at the end.
            DETAILS => {
                self.drawn.details.set(true);
                let clip = ui.clip_rect().intersect(rect.expand2(vec2(tokens::SPACE_S, 0.0)));
                let rect = rect.with_min_x(rect.left() - SIDE_PAD);
                ui_widgets::within(ui, rect, |ui| {
                    ui.set_clip_rect(clip);
                    panel::show(ui, stage, rect, super::aside);
                });
            }
            ACTIONS => panel::foot_row(ui, stage, rect),
            PLAYER => self.player(ui, stage, rect),
            // Not one of the player's: nothing.
            _ => {}
        }
    }

    /// Draws the two cards into `rect`.
    fn player(self, ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
        self.drawn.player.set(Some(rect));
        let places = if is_same(rect, self.places.player()) {
            *self.places
        } else {
            let cards = |more| self.places.cards_in(rect, self.lanes, more);
            self.settled(ui, stage, &cards(More::default()), cards)
        };
        around::cards(ui, &places);
        if !self.is_taken(PLAYER) {
            around::chevron(ui, stage, places.around.previous, Step::Previous);
        }
        self.area(ui, stage, PICTURE, places.picture);
        self.area(ui, stage, TIMELINE, places.timeline);
        self.area(ui, stage, CONTROLS, places.controls);
        if !self.is_replaced {
            around::chevron(ui, stage, places.around.next, Step::Next);
        }
        self.aside(ui, stage, places.aside);
    }

    /// The second card in `rect`: the details over the buttons, or the settings of the chosen
    /// layer in all of it.
    fn aside(self, ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
        let details = rect.shrink2(vec2(if self.is_replaced { 0.0 } else { SIDE_PAD }, 0.0));
        if overlay::selected(stage).is_some() {
            return self.area(ui, stage, DETAILS, details);
        }
        let mut foot = rect.shrink2(vec2(FOOT_PAD, 1.0));
        let shorter = rect.right() - SIDE_PAD - 1.0;
        if self.stood(ui, stage, ACTIONS, shorter - foot.left()).is_any() {
            // What stands behind the buttons ends where the lines above do.
            foot.max.x = shorter;
        }
        let own = self.high(ACTIONS, foot.width());
        let more = self.more(ui, stage, ACTIONS, foot.width());
        // The details keep some room of their own.
        let high = (own + more).min((rect.height() - DETAILS_LEAST).max(own));
        let foot = foot.with_min_y(foot.bottom() - high);
        let is_under = self.stood(ui, stage, DETAILS, details.width()).is_any();
        let under = if is_under { UNDER_DETAILS } else { 0.0 };
        self.area(ui, stage, DETAILS, details.with_max_y(foot.top() - under));
        let line = Stroke::new(1.0, theme::palette(ui.ctx()).line);
        let across = rect.shrink(SIDE_PAD + 1.0).x_range();
        ui.painter().hline(across, foot.top() + 0.5, line);
        self.area(ui, stage, ACTIONS, foot);
    }

    /// The player's parts, laid out with room for what stands in them. What makes them higher makes
    /// the picture narrower, and a view may be higher again where it is narrower: so twice.
    fn settled(
        self,
        ui: &Ui,
        stage: &mut Stage<'_>,
        first: &Places,
        layout: impl Fn(More) -> Places,
    ) -> Places {
        let mut places = *first;
        if self.is_taken(TIMELINE) || self.is_taken(CONTROLS) {
            for _ in 0..2 {
                let timeline = self.more(ui, stage, TIMELINE, places.timeline.width());
                let controls = self.more(ui, stage, CONTROLS, places.controls.width());
                places = layout(More { timeline, controls });
            }
        }
        places
    }
}

impl Stage<'_> {
    /// The same with `painter`, for what a view of an add-on holds.
    fn lent<'s>(&'s mut self, painter: &'s mut Painter<'_>) -> Stage<'s> {
        Stage {
            session: &mut *self.session,
            player: &mut *self.player,
            strips: &mut *self.strips,
            firsts: &mut *self.firsts,
            intents: &mut *self.intents,
            sliders: &mut *self.sliders,
            tick: self.tick,
            mode: self.mode,
            strip_height: self.strip_height,
            is_saving: self.is_saving,
            export_blocker: self.export_blocker,
            overlay_export: self.overlay_export,
            presets: self.presets,
            list: &mut *self.list,
            list_blocker: self.list_blocker,
            switches: self.switches,
            is_fullscreen: self.is_fullscreen,
            full: &mut *self.full,
            overlay_defaults: &mut *self.overlay_defaults,
            recorded_keys: self.recorded_keys,
            buffered: self.buffered.clone(),
            on_copy: self.on_copy,
            here: self.here,
            panel: &mut *self.panel,
            details: &mut *self.details,
            layers: self.layers,
            painter: Some(painter.borrowed()),
        }
    }
}
