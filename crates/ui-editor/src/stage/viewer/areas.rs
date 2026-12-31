//! The player as areas add-ons stand in ([`super::super::areas`]): the whole of it, and in it its
//! picture, its timeline, its controls, the clip's details and the buttons below them.
//!
//! - **What stands around or beside the timeline, the controls and the buttons** makes room for
//!   itself, and the picture gives it up, down to its least size; what is higher then scrolls in its
//!   part.
//! - **A player of an add-on** has one card in the place of both ([`Places::one_card`]). The scrim,
//!   the arrows to the clips beside this one and the row below the card stay the app's: there are
//!   always a way out and the actions of a cut. A view around the player stands on such a card too,
//!   where it leaves the player less room.
//! - **The areas inside** are the same wherever a view puts them. While a layer of the picture is
//!   chosen, its settings stand where the details do.
//! - A player without a picture has what the app lays over that on its card.
//! - A drag on the timeline that is not there any more, or stands elsewhere, ends as Escape ends it.

use egui::{Rect, Stroke, Ui, vec2};
use ui_theme::theme;
use ui_theme::theme::tokens::{self, viewer};
use ui_view::areas::{self, Held, SeenIn, Stood};
use ui_widgets::controls::filmstrip::Look;

use super::super::adds::{DETAILS, PLAYER};
use super::super::areas::{self as pages, Drawn, Laid, Page, Who, is_same};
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
/// The parts of a fixed height, for which the picture makes room.
const ROWS: [&str; 2] = [TIMELINE, CONTROLS];

/// How high the details stand among other parts of a view (our own): their head and some rows.
const DETAILS_HEIGHT: f32 = 360.0;
/// The least of their card the details keep, whatever stands with the buttons below them.
const DETAILS_LEAST: f32 = 200.0;
/// The room between what stands beside the details and the line under it.
const UNDER_DETAILS: f32 = tokens::SPACE_M;
/// The buttons below the details start and end so far from the card's edge, its line included.
const FOOT_PAD: f32 = SIDE_PAD - tokens::SPACE_S + 1.0;

/// The Viewer in `places`, with nobody in it.
pub(in crate::stage) fn plain(places: &Places) -> Laid {
    let details = Some(places.aside.width() - 2.0 * SIDE_PAD);
    Laid { places: *places, stood: Stood::default(), details }
}

/// The room of the player; the card of an add-on's has an edge around it.
fn room(laid: &Laid) -> Rect {
    let whole = laid.places.player();
    if laid.stood.is_replaced { whole.shrink(viewer::CARD_PAD) } else { whole }
}

/// The Viewer with room for what add-ons have in it now. What the user pressed one of its keys for
/// is done then.
pub(in crate::stage) fn lay_out(
    ui: &Ui,
    stage: &mut Stage<'_>,
    places: &Places,
    lanes: Lanes,
) -> Laid {
    let (drawn, taken) = (Drawn::default(), pages::taken(stage, PLAYER));
    let who = Who { taken: &taken, game: &stage.here.game };
    let own = Own { places, lanes, who, stood: Stood::default(), drawn: &drawn };
    let mut laid = plain(&places.one_card());
    laid.stood = own.stood(ui, stage, PLAYER, room(&laid).width());
    if !laid.stood.is_replaced {
        let scrim = places.around.scrim;
        let more = |more| Places::overlay(scrim, lanes, more, places.around.panel);
        laid.places = own.settled(ui, stage, (ROWS, places), more);
        let stood = own.stood(ui, stage, PLAYER, room(&laid).width());
        laid.stood = Stood { is_replaced: false, ..stood };
    }
    let own = Own { places: &laid.places, stood: laid.stood, ..own };
    own.keys(ui, stage, PLAYER, room(&laid).width());
    Laid { details: drawn.details.get(), ..laid }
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
    let (drawn, taken) = (Drawn::default(), pages::taken(stage, PLAYER));
    let who = Who { taken: &taken, game: &stage.here.game };
    let (mut places, stood) = (laid.places, laid.stood);
    let own = Own { places: &laid.places, lanes, who, stood, drawn: &drawn };
    around::scrim(ui, stage, places.around.scrim);
    let whole = places.player();
    if stood.is_any() {
        let ground = around::ground(ui, whole);
        around::arrow(ui, stage, places.around.previous, Step::Previous);
        own.area(ui, stage, PLAYER, room(laid));
        if stood.is_replaced {
            around::arrow(ui, stage, places.around.next, Step::Next);
            ground.paint(ui, whole);
        } else if !drawn.whole.get().is_some_and(|own| is_same(own, whole)) {
            let window = places.around.scrim.shrink(tokens::SPACE_XS);
            ground.paint(ui, whole.expand(tokens::SPACE_M).intersect(window));
        }
    } else {
        areas::scoped(ui, PLAYER, whole, |ui| own.player(ui, stage, whole));
    }
    cut::actions(ui, stage, places.around.hint);
    let card = places.around.card;
    drawn.found(&mut places, card);
    places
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
    /// Who stands in the areas.
    who: Who<'f>,
    /// Who stands in the player itself.
    stood: Stood,
    drawn: &'f Drawn,
}

impl Page for Own<'_> {
    fn who(&self) -> Who<'_> {
        self.who
    }

    fn high(self, _: &Ui, _: &Stage<'_>, area: &str, width: f32) -> f32 {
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

    fn draw(self, ui: &mut Ui, stage: &mut Stage<'_>, area: &str, rect: Rect) {
        match area {
            PICTURE => {
                self.drawn.picture.set(Some(rect));
                around::picture(ui, rect);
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
            DETAILS => pages::among_others(ui, rect, |ui, rect| {
                panel::show(ui, stage, rect, super::aside);
            }),
            // In the app's own card they begin where the lines above do.
            ACTIONS if !self.stood.is_replaced => {
                panel::foot_row(ui, stage, rect.with_min_x(rect.left() + tokens::SPACE_S));
            }
            ACTIONS => panel::foot_row(ui, stage, rect),
            PLAYER => self.player(ui, stage, rect),
            _ => {}
        }
    }

    /// The areas in the player are no lower than usual.
    fn inside(
        self,
        ui: &Ui,
        stage: &mut Stage<'_>,
        (area, width): (&str, f32),
    ) -> Vec<(&'static str, f32)> {
        match area {
            PLAYER => self.parts(ui, stage, width),
            DETAILS => {
                if !stage.painter.as_ref().is_some_and(|own| own.has_moved(DETAILS)) {
                    self.drawn.details.set(Some(width));
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn held(self, stage: &Stage<'_>, area: &str) -> Vec<Held> {
        if area != DETAILS {
            return pages::held(stage, area);
        }
        let all = stage.here.panels.iter().chain(&stage.here.details);
        all.map(|own| pages::held_by(stage, &own.added, SeenIn::Itself)).collect()
    }
}

impl Own<'_> {
    /// The two cards in `rect`.
    fn cards(self, ui: &Ui, stage: &mut Stage<'_>, rect: Rect) -> Places {
        if is_same(rect, self.places.player()) {
            return *self.places;
        }
        let cards = |more| self.places.cards_in(rect, self.lanes, more);
        self.settled(ui, stage, (ROWS, &cards(More::default())), cards)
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
        self.drawn.whole.set(Some(rect));
        let places = self.cards(ui, stage, rect);
        around::cards(ui, &places);
        if !self.stood.is_any() {
            around::arrow(ui, stage, places.around.previous, Step::Previous);
        }
        self.area(ui, stage, PICTURE, places.picture);
        self.area(ui, stage, TIMELINE, places.timeline);
        self.area(ui, stage, CONTROLS, places.controls);
        if !self.stood.is_replaced {
            around::arrow(ui, stage, places.around.next, Step::Next);
        }
        let own = self.aside(ui, stage, places.aside);
        self.area(ui, stage, DETAILS, own.details);
        if let Some(foot) = own.foot {
            let line = Stroke::new(1.0, theme::palette(ui.ctx()).line);
            let across = places.aside.shrink(SIDE_PAD + 1.0).x_range();
            ui.painter().hline(across, foot.top() + 0.5, line);
            self.area(ui, stage, ACTIONS, foot);
        }
        if !self.stood.is_replaced {
            around::panel_line(ui, stage, &places);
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
        let own = self.high(ui, stage, ACTIONS, foot.width());
        let more = self.more(ui, stage, ACTIONS, foot.width());
        // The details keep some room of their own.
        let high = (own + more).min((rect.height() - DETAILS_LEAST).max(own));
        let foot = foot.with_min_y(foot.bottom() - high);
        let is_under = self.stood(ui, stage, DETAILS, details.width()).is_any();
        let under = if is_under { UNDER_DETAILS } else { 0.0 };
        Aside { details: details.with_max_y(foot.top() - under), foot: Some(foot) }
    }
}
