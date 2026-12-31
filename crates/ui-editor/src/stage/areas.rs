//! A page of the stage as areas add-ons stand in (`ui_view::areas`): what the Viewer
//! ([`super::viewer::areas`]), Trim ([`super::trim::areas`]) and full screen
//! ([`super::full::areas`]) have in common.
//!
//! - **Untouched, a page is drawn as it always was**: the areas somebody stands in are looked up once
//!   a frame ([`Taken`]), and every other one is drawn at once.
//! - **First it is laid out, then come the keys, then it is drawn** ([`Laid`]): what add-ons have in
//!   it answers to the keys that are pressed in the frame that shows it, and nothing else does.
//! - **What stands around or beside a part of a fixed height** makes room for itself: the part is
//!   measured with it before anything is drawn ([`Page::more`]). Room is made only for what is there
//!   now ([`areas::resolve`]).
//! - What the app lays over the picture (what a copy says, the toasts) follows it to where it is
//!   drawn ([`Drawn`]).

use std::cell::Cell;
use std::rc::Rc;

use egui::{Rect, Ui, vec2};
use ui_theme::theme::tokens;
use ui_view::areas::{self, Held, SeenIn, Spot, Stood, Surface, Walk};
use ui_view::places::Taken;
use ui_view::{Added, Painter};

use super::layout::{More, Places, Timeline};
use super::parts::SIDE_PAD;
use super::{Stage, overlay};

/// A page as it is laid out in this frame, before anything of it is drawn.
#[derive(Clone, Copy)]
pub(super) struct Laid {
    pub places: Places,
    /// Who stands in the whole of it.
    pub stood: Stood,
    /// How wide the parts add-ons have in the clip's details are, where those are there with them: a
    /// player of an add-on can leave them out, or put those among others.
    pub details: Option<f32>,
}

/// Who stands in the areas of a page in this frame, for the clip's game.
#[derive(Clone, Copy)]
pub(super) struct Who<'f> {
    pub taken: &'f Taken,
    pub game: &'f str,
}

/// Who stands in `page` and in the areas in it.
pub(super) fn taken(stage: &Stage<'_>, page: &str) -> Taken {
    stage.painter.as_ref().map(|own| own.places.taken(page)).unwrap_or_default()
}

/// How the app draws the areas of a page itself.
pub(super) trait Page: Copy {
    fn who(&self) -> Who<'_>;

    /// How high the app's own `area` likes to be.
    fn high(self, ui: &Ui, stage: &Stage<'_>, area: &str, width: f32) -> f32;

    /// Draws the app's own `area`; nothing for one that is not the page's.
    fn draw(self, ui: &mut Ui, stage: &mut Stage<'_>, area: &str, rect: Rect);

    /// The areas in `area`, each as wide as it is where that is `width` wide.
    fn inside(
        self,
        _: &Ui,
        _: &mut Stage<'_>,
        (_area, _width): (&str, f32),
    ) -> Vec<(&'static str, f32)> {
        Vec::new()
    }

    /// What add-ons have in `area` by an older way.
    fn held(self, stage: &Stage<'_>, area: &str) -> Vec<Held> {
        held(stage, area)
    }

    fn is_taken(self, area: &str) -> bool {
        let Who { taken, game } = self.who();
        taken.has(area, Some(game))
    }

    /// Who stands in `area` in this frame.
    fn stood(self, ui: &Ui, stage: &mut Stage<'_>, area: &str, width: f32) -> Stood {
        let stood = self.is_taken(area).then(|| {
            lent(stage, area, |stage, painter, spot| {
                areas::resolve(ui, painter, &mut Shown { stage, page: self }, spot, width)
            })
        });
        stood.flatten().unwrap_or_default()
    }

    /// Draws `area` with everybody who stands in it.
    fn area(self, ui: &mut Ui, stage: &mut Stage<'_>, area: &str, rect: Rect) {
        if !self.is_taken(area) {
            return areas::scoped(ui, area, rect, |ui| self.draw(ui, stage, area, rect));
        }
        lent(stage, area, |stage, painter, spot| {
            areas::show(ui, painter, &mut Shown { stage, page: self }, spot, rect);
        });
    }

    /// How much higher `area` is than the app's own, with everybody who stands in it.
    fn more(self, ui: &Ui, stage: &mut Stage<'_>, area: &str, width: f32) -> f32 {
        let high = self.is_taken(area).then(|| {
            lent(stage, area, |stage, painter, spot| {
                areas::high(ui, painter, &mut Shown { stage, page: self }, spot, width)
            })
        });
        high.flatten().map_or(0.0, |high| high - self.high(ui, stage, area, width))
    }

    /// Does what the user pressed a key for of what add-ons have in `area`.
    fn keys(self, ui: &Ui, stage: &mut Stage<'_>, area: &str, width: f32) {
        lent(stage, area, |stage, painter, spot| {
            areas::keys(ui, painter, &mut Shown { stage, page: self }, spot, width);
        });
    }

    /// The parts of a page, laid out with room for what stands in its `timeline` and its `controls`.
    /// What makes them higher makes the picture narrower, and a view may be higher again where it is
    /// narrower: so twice.
    fn settled(
        self,
        ui: &Ui,
        stage: &mut Stage<'_>,
        ([timeline, controls], first): ([&str; 2], &Places),
        layout: impl Fn(More) -> Places,
    ) -> Places {
        let mut places = *first;
        if self.is_taken(timeline) || self.is_taken(controls) {
            for _ in 0..2 {
                let timeline = self.more(ui, stage, timeline, places.timeline.width());
                let controls = self.more(ui, stage, controls, places.controls.width());
                places = layout(More { timeline, controls });
            }
        }
        places
    }
}

/// A page with the stage, for the areas.
struct Shown<'s, 'a, P> {
    stage: &'s mut Stage<'a>,
    page: P,
}

impl<P: Page> Surface for Shown<'_, '_, P> {
    fn high(&mut self, ui: &Ui, _: &mut Painter<'_>, area: &str, width: f32) -> f32 {
        self.page.high(ui, self.stage, area, width)
    }

    fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, area: &str, rect: Rect) {
        self.page.draw(ui, &mut self.stage.lent(painter), area, rect);
    }

    fn walk(
        &mut self,
        ui: &Ui,
        painter: &mut Painter<'_>,
        (area, width): (&str, f32),
        walk: &mut Walk<'_>,
    ) {
        let here = self.stage.here;
        let spot = Spot { area, about: &here.about, game: Some(&here.game) };
        for (part, width) in self.page.inside(ui, &mut self.stage.lent(painter), (area, width)) {
            walk.area(ui, painter, self, spot.at(part), width);
        }
    }

    fn held(&self, area: &str) -> Vec<Held> {
        self.page.held(self.stage, area)
    }
}

/// What add-ons have by an older way in a page's picture and its timeline, whichever page that is.
pub(super) fn held(stage: &Stage<'_>, area: &str) -> Vec<Held> {
    let own = |added: &Rc<Added>| held_by(stage, added, SeenIn::Apps);
    match area.rsplit('/').next() {
        Some("picture") => overlay::on_picture(stage).iter().map(own).collect(),
        Some("timeline") => {
            let told = stage.session.told.iter().filter(|own| !own.marks().is_empty());
            let told = told.map(|own| &own.added);
            told.chain(stage.here.lanes.iter().map(|own| &own.added)).map(own).collect()
        }
        _ => Vec::new(),
    }
}

/// Something of `added` about the clip, which is to be seen in `seen_in`.
pub(super) fn held_by(stage: &Stage<'_>, added: &Rc<Added>, seen_in: SeenIn) -> Held {
    Held { added: Rc::clone(added), about: stage.here.about.clone(), seen_in }
}

/// Does `then` with the stage's painter, which it has back afterwards; `None` while the app has no
/// add-ons.
fn lent<R>(
    stage: &mut Stage<'_>,
    area: &str,
    then: impl FnOnce(&mut Stage<'_>, &mut Painter<'_>, Spot<'_>) -> R,
) -> Option<R> {
    let mut painter = stage.painter.take()?;
    let here = stage.here;
    let spot = Spot { area, about: &here.about, game: Some(&here.game) };
    let done = then(stage, &mut painter, spot);
    stage.painter = Some(painter);
    Some(done)
}

/// Draws the clip's details with `draw` among other parts of a view, into `rect`: they begin where
/// those do, and their scroll bar has its room at the end.
pub(super) fn among_others(ui: &mut Ui, rect: Rect, draw: impl FnOnce(&mut Ui, Rect)) {
    let clip = ui.clip_rect().intersect(rect.expand2(vec2(tokens::SPACE_S, 0.0)));
    let rect = rect.with_min_x(rect.left() - SIDE_PAD);
    ui_widgets::within(ui, rect, |ui| {
        ui.set_clip_rect(clip);
        draw(ui, rect);
    });
}

/// Whether two rooms are the same to the eye.
pub(super) fn is_same(one: Rect, other: Rect) -> bool {
    let near = |one: egui::Pos2, other: egui::Pos2| (one - other).abs().max_elem() < 0.5;
    near(one.min, other.min) && near(one.max, other.max)
}

/// Where the app's own parts are in this frame.
#[derive(Default)]
pub(super) struct Drawn {
    /// All of a player or a page.
    pub whole: Cell<Option<Rect>>,
    pub picture: Cell<Option<Rect>>,
    pub timeline: Cell<Option<Timeline>>,
    pub controls: Cell<Option<Rect>>,
    /// How wide the details are, where they are there with what add-ons have in them. The keys go
    /// before the drawing: a walk finds it out.
    pub details: Cell<Option<f32>>,
}

impl Drawn {
    /// Says in `places` where they are. What the app lays over the picture stands in `without` one
    /// where none is drawn.
    pub fn found(&self, places: &mut Places, without: Rect) {
        places.picture = self.picture.get().unwrap_or(without);
        places.toasts = places.picture;
        places.controls = self.controls.get().unwrap_or(Rect::NOTHING);
        let timeline = self.timeline.get();
        places.strip = timeline.map_or(Rect::NOTHING, |own| own.strip);
        places.lane = timeline.map_or(Rect::NOTHING, |own| own.lane);
        places.added = timeline.map_or(Rect::NOTHING, |own| own.added);
    }
}
