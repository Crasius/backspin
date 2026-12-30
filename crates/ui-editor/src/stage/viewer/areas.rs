//! The player as areas add-ons stand in (`ui_view::areas`): the whole of it, and in it its picture,
//! its timeline, its controls, the clip's details and the buttons below them.
//!
//! - **Untouched, it is drawn as it always was**: the areas somebody stands in are looked up once a
//!   frame, and every other one is drawn at once.
//! - **First it is laid out, then come the keys, then it is drawn** ([`Laid`]): what add-ons have in
//!   it answers to the keys that are pressed in the frame that shows it, and nothing else does.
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
use ui_view::areas::{self, Held, SeenIn, Spot, Stood, Surface, Walk};
use ui_view::places::Taken;
use ui_view::{Added, Painter};
use ui_widgets::controls::filmstrip::Look;

use super::super::adds::{DETAILS, PLAYER};
use super::super::layout::{self, Lanes, More, Places, Timeline};
use super::super::mode::Shows;
use super::super::parts::{self, SIDE_PAD};
use super::super::{Stage, lanes, overlay, strip, video};
use super::{around, cut, panel};
use crate::logic::words::Step;

const PICTURE: &str = "backspin/player/picture";
const TIMELINE: &str = "backspin/player/timeline";
const CONTROLS: &str = "backspin/player/controls";
const ACTIONS: &str = "backspin/player/actions";

/// How high the details stand among other parts of a view (our own): their head and some rows.
const DETAILS_HEIGHT: f32 = 360.0;
/// The least of their card the details keep, whatever stands with the buttons below them.
const DETAILS_LEAST: f32 = 200.0;
/// The room between what stands beside the details and the line under it.
const UNDER_DETAILS: f32 = tokens::SPACE_M;
/// The buttons below the details start and end so far from the card's edge, its line included.
const FOOT_PAD: f32 = SIDE_PAD - tokens::SPACE_S + 1.0;

/// The Viewer as it is laid out in this frame, before anything of it is drawn.
#[derive(Clone, Copy)]
pub(in crate::stage) struct Laid {
    places: Places,
    /// Who stands in the player.
    stood: Stood,
    /// How wide the parts in the clip's details are, where those are there with them: a player of an
    /// add-on can leave them out, or put those among others.
    pub details: Option<f32>,
}

impl Laid {
    /// In `places`, with nobody in the player.
    pub fn plain(places: Places) -> Self {
        let details = Some(places.aside.width() - 2.0 * SIDE_PAD);
        Self { places, stood: Stood::default(), details }
    }

    /// With room for what add-ons have in the player now. What the user pressed one of its keys for
    /// is done then.
    pub fn of(ui: &Ui, stage: &mut Stage<'_>, places: &Places, lanes: Lanes) -> Self {
        let (drawn, taken) = (Drawn::default(), taken(stage));
        let game = &stage.here.game;
        let stood = Stood::default();
        let own = Own { places, lanes, taken: &taken, game, stood, drawn: &drawn };
        let mut laid = Self::plain(places.one_card());
        laid.stood = own.stood(ui, stage, PLAYER, laid.room().width());
        if !laid.stood.is_replaced {
            let scrim = places.around.scrim;
            let more = |more| Places::overlay(scrim, lanes, more);
            laid.places = own.settled(ui, stage, places, more);
            let stood = own.stood(ui, stage, PLAYER, laid.room().width());
            laid.stood = Stood { is_replaced: false, ..stood };
        }
        let own = Own { places: &laid.places, stood: laid.stood, ..own };
        lent(stage, |stage, painter, spot| {
            areas::keys(ui, painter, &mut Player { stage, own }, spot, laid.room().width());
        });
        Self { details: drawn.details.get(), ..laid }
    }

    /// The room of the player; the card of an add-on's has an edge around it.
    fn room(&self) -> Rect {
        let whole = self.places.player();
        if self.stood.is_replaced { whole.shrink(viewer::CARD_PAD) } else { whole }
    }
}

/// Who stands in the player's areas.
fn taken(stage: &Stage<'_>) -> Taken {
    stage.painter.as_ref().map(|own| own.places.taken(PLAYER)).unwrap_or_default()
}

/// Draws the Viewer as it is `laid` out; where its parts are now.
pub(in crate::stage) fn show(
    ui: &mut Ui,
    stage: &mut Stage<'_>,
    laid: &Laid,
    lanes: Lanes,
) -> Places {
    // A player without a picture shows none.
    stage.session.shows = Shows::Nothing;
    let (drawn, taken) = (Drawn::default(), taken(stage));
    let (mut places, stood, game) = (laid.places, laid.stood, &stage.here.game);
    let own = Own { places: &laid.places, lanes, taken: &taken, game, stood, drawn: &drawn };
    around::scrim(ui, stage, places.around.scrim);
    let whole = places.player();
    if stood.is_any() {
        let ground = around::Ground::new(ui, whole);
        around::chevron(ui, stage, places.around.previous, Step::Previous);
        own.area(ui, stage, PLAYER, laid.room());
        if stood.is_replaced {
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
    drawn.found(&mut places);
    places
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

/// Where the app's own parts are in this frame.
#[derive(Default)]
struct Drawn {
    player: Cell<Option<Rect>>,
    picture: Cell<Option<Rect>>,
    timeline: Cell<Option<Timeline>>,
    controls: Cell<Option<Rect>>,
    /// How wide the details are, where they are there with what add-ons have in them. The keys go
    /// before the drawing: a walk finds it out.
    details: Cell<Option<f32>>,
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

/// The parts of the second card.
struct Aside {
    details: Rect,
    /// The buttons below them.
    foot: Option<Rect>,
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
    /// Who stands in the player itself.
    stood: Stood,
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

    fn walk(
        &mut self,
        ui: &Ui,
        painter: &mut Painter<'_>,
        (area, width): (&str, f32),
        walk: &mut Walk<'_>,
    ) {
        match area {
            PLAYER => {
                let here = self.stage.here;
                let spot = Spot { area, about: &here.about, game: Some(&here.game) };
                for (part, width) in self.own.parts(ui, &mut self.stage.lent(painter), width) {
                    walk.area(ui, painter, self, spot.at(part), width);
                }
            }
            DETAILS if !painter.has_moved(DETAILS) => self.own.drawn.details.set(Some(width)),
            _ => {}
        }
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
                let told = self.stage.session.told.iter().filter(|own| !own.marks().is_empty());
                let told = told.map(|own| &own.added);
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
            DETAILS if !self.stood.is_replaced => {
                panel::show(ui, stage, rect.expand2(vec2(SIDE_PAD, 0.0)), super::aside);
            }
            // Among other parts they begin where those do; their scroll bar has its room at the end.
            DETAILS => {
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

    /// The two cards in `rect`.
    fn cards(self, ui: &Ui, stage: &mut Stage<'_>, rect: Rect) -> Places {
        if is_same(rect, self.places.player()) {
            return *self.places;
        }
        let cards = |more| self.places.cards_in(rect, self.lanes, more);
        self.settled(ui, stage, &cards(More::default()), cards)
    }

    /// The areas in the player, each as wide as it is where that is `width` wide and no lower than
    /// usual.
    fn parts(self, ui: &Ui, stage: &mut Stage<'_>, width: f32) -> Vec<(&'static str, f32)> {
        let usual = self.places.player();
        let rect = Rect::from_min_size(usual.min, vec2(width, usual.height()));
        let places = self.cards(ui, stage, rect);
        let Aside { details, foot, .. } = self.aside(ui, stage, places.aside);
        let foot = foot.map(|foot| (ACTIONS, foot));
        let all = [(PICTURE, places.picture), (TIMELINE, places.timeline)];
        let all = all.into_iter().chain([(CONTROLS, places.controls), (DETAILS, details)]);
        all.chain(foot).map(|(area, rect)| (area, rect.width())).collect()
    }

    /// Draws the two cards into `rect`.
    fn player(self, ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
        self.drawn.player.set(Some(rect));
        let places = self.cards(ui, stage, rect);
        around::cards(ui, &places);
        if !self.stood.is_any() {
            around::chevron(ui, stage, places.around.previous, Step::Previous);
        }
        self.area(ui, stage, PICTURE, places.picture);
        self.area(ui, stage, TIMELINE, places.timeline);
        self.area(ui, stage, CONTROLS, places.controls);
        if !self.stood.is_replaced {
            around::chevron(ui, stage, places.around.next, Step::Next);
        }
        let own = self.aside(ui, stage, places.aside);
        self.area(ui, stage, DETAILS, own.details);
        if let Some(foot) = own.foot {
            let line = Stroke::new(1.0, theme::palette(ui.ctx()).line);
            let across = places.aside.shrink(SIDE_PAD + 1.0).x_range();
            ui.painter().hline(across, foot.top() + 0.5, line);
            self.area(ui, stage, ACTIONS, foot);
        }
    }

    /// The second card in `rect`: the details over the buttons, or the settings of the chosen
    /// layer in all of it.
    fn aside(self, ui: &Ui, stage: &mut Stage<'_>, rect: Rect) -> Aside {
        let side = if self.stood.is_replaced { 0.0 } else { SIDE_PAD };
        let details = rect.shrink2(vec2(side, 0.0));
        if overlay::selected(stage).is_some() {
            return Aside { details, foot: None };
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
        Aside { details: details.with_max_y(foot.top() - under), foot: Some(foot) }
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
