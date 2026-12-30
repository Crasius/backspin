//! Trim as areas add-ons stand in ([`super::super::areas`]): the page below its head, and in it the
//! picture, the timeline, the controls and the details.
//!
//! - **The head stays the app's**, so there is always a way back.
//! - **What stands around or beside the timeline and the controls** makes room for itself: the room
//!   a tall window has left over, then the picture's.
//! - **A page of an add-on** stands on the page's ground without a panel, and so does each of its
//!   parts it puts somewhere.
//! - A page without a picture has what the app lays over that in all of its room.

use egui::{Rect, Ui, vec2};
use ui_theme::theme::tokens;
use ui_view::areas::Stood;
use ui_widgets::controls::filmstrip::Look;

use super::super::adds::TRIM;
use super::super::areas::{self as pages, Drawn, Laid, Page, Who, is_same};
use super::super::layout::{self, Lanes, More, Places, Timeline};
use super::super::mode::Shows;
use super::super::parts::{self, SIDE_PAD};
use super::super::{Stage, head, lanes, overlay, strip, video};

const PICTURE: &str = "backspin/trim/picture";
const TIMELINE: &str = "backspin/trim/timeline";
const CONTROLS: &str = "backspin/trim/controls";
const DETAILS: &str = "backspin/trim/details";
/// The parts of a fixed height, for which the picture makes room.
const ROWS: [&str; 2] = [TIMELINE, CONTROLS];

/// How high the details stand among other parts of a view (our own): their three sections.
const DETAILS_HEIGHT: f32 = 400.0;
/// The room between what stands beside the details and the edge of their panel.
const UNDER_DETAILS: f32 = tokens::SPACE_M;

/// Trim in `places`, with room for what add-ons have in it now. What the user pressed one of its
/// keys for is done then.
pub(in crate::stage) fn lay_out(
    ui: &Ui,
    stage: &mut Stage<'_>,
    places: &Places,
    lanes: Lanes,
) -> Laid {
    let (drawn, taken) = (Drawn::default(), pages::taken(stage, TRIM));
    let who = Who { taken: &taken, game: &stage.here.game };
    let own = Own { places, lanes, who, stood: Stood::default(), drawn: &drawn };
    let page = places.page();
    let stood = own.stood(ui, stage, TRIM, page.width());
    let mut laid = Laid { places: *places, stood, details: None };
    if !stood.is_replaced {
        let more = |more| Places { head: places.head, ..Places::page_in(page, lanes, more) };
        laid.places = own.settled(ui, stage, (ROWS, places), more);
    }
    let own = Own { places: &laid.places, stood, ..own };
    own.keys(ui, stage, TRIM, page.width());
    laid
}

/// Draws Trim as it is `laid` out; where its parts are now.
pub(in crate::stage) fn show(
    ui: &mut Ui,
    stage: &mut Stage<'_>,
    laid: &Laid,
    lanes: Lanes,
) -> Places {
    // A page without a picture shows none.
    stage.session.shows = Shows::Nothing;
    let (drawn, taken) = (Drawn::default(), pages::taken(stage, TRIM));
    let who = Who { taken: &taken, game: &stage.here.game };
    let mut places = laid.places;
    let own = Own { places: &laid.places, lanes, who, stood: laid.stood, drawn: &drawn };
    head::trim(ui, stage, places.head);
    let page = places.page();
    own.area(ui, stage, TRIM, page);
    drawn.found(&mut places, page);
    places
}

/// The app's own way of drawing Trim's areas.
#[derive(Clone, Copy)]
struct Own<'f> {
    places: &'f Places,
    /// All lanes there are for the timeline.
    lanes: Lanes,
    who: Who<'f>,
    /// Who stands in the page itself.
    stood: Stood,
    drawn: &'f Drawn,
}

impl Page for Own<'_> {
    fn who(&self) -> Who<'_> {
        self.who
    }

    fn high(self, ui: &Ui, stage: &Stage<'_>, area: &str, width: f32) -> f32 {
        match area {
            TIMELINE => self.lanes.page_timeline(),
            CONTROLS => super::controls_high(ui, stage, width),
            DETAILS => DETAILS_HEIGHT,
            PICTURE => width * 9.0 / 16.0,
            TRIM => layout::page_height(width, self.lanes),
            _ => 0.0,
        }
    }

    fn draw(self, ui: &mut Ui, stage: &mut Stage<'_>, area: &str, rect: Rect) {
        match area {
            PICTURE => {
                self.drawn.picture.set(Some(rect));
                parts::panel(ui, rect);
                video::show(ui, stage, rect.shrink(1.0), video::Frame::Panel);
                parts::round_picture(ui, rect);
            }
            TIMELINE => {
                // The handles stand out at both ends, for which a view of an add-on has no room.
                let side = if self.stood.is_replaced { tokens::HANDLE_WIDTH } else { 0.0 };
                let own = Timeline::of_page(rect.shrink2(vec2(side, 0.0)), self.lanes);
                self.drawn.timeline.set(Some(own));
                strip::show(ui, stage, own.strip, Look::Panel);
                overlay::lane::show(ui, stage, own.lane);
                lanes::show(ui, stage, own.added);
            }
            CONTROLS => {
                self.drawn.controls.set(Some(rect));
                super::controls(ui, stage, rect);
            }
            // In the app's own panel they reach to its edges.
            DETAILS if !self.stood.is_replaced => {
                super::aside(ui, stage, rect.expand2(vec2(SIDE_PAD, 1.0)));
            }
            DETAILS => {
                pages::among_others(ui, rect, |ui, rect| super::aside(ui, stage, rect));
            }
            TRIM => self.page(ui, stage, rect),
            _ => {}
        }
    }

    /// The areas in the page are no lower than usual.
    fn inside(
        self,
        ui: &Ui,
        stage: &mut Stage<'_>,
        (area, width): (&str, f32),
    ) -> Vec<(&'static str, f32)> {
        if area != TRIM {
            return Vec::new();
        }
        let usual = self.places.page();
        let rect = Rect::from_min_size(usual.min, vec2(width, usual.height()));
        let places = self.panels(ui, stage, rect);
        let details = self.details(ui, stage, places.aside);
        let all = [
            (PICTURE, places.picture),
            (DETAILS, details),
            (TIMELINE, places.timeline),
            (CONTROLS, places.controls),
        ];
        all.into_iter().map(|(area, rect)| (area, rect.width())).collect()
    }
}

impl Own<'_> {
    /// The three panels in `rect`.
    fn panels(self, ui: &Ui, stage: &mut Stage<'_>, rect: Rect) -> Places {
        if is_same(rect, self.places.page()) {
            return *self.places;
        }
        let page = |more| Places::page_in(rect, self.lanes, more);
        self.settled(ui, stage, (ROWS, &page(More::default())), page)
    }

    /// Draws the three panels into `rect`, in reading order.
    fn page(self, ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
        let places = self.panels(ui, stage, rect);
        parts::panel(ui, places.aside);
        parts::panel(ui, places.bottom);
        self.area(ui, stage, PICTURE, places.picture);
        let details = self.details(ui, stage, places.aside);
        self.area(ui, stage, DETAILS, details);
        self.area(ui, stage, TIMELINE, places.timeline);
        self.area(ui, stage, CONTROLS, places.controls);
    }

    /// The details in their panel.
    fn details(self, ui: &Ui, stage: &mut Stage<'_>, panel: Rect) -> Rect {
        let rect = panel.shrink2(vec2(SIDE_PAD, 1.0));
        let is_under = self.stood(ui, stage, DETAILS, rect.width()).is_any();
        let under = if is_under { UNDER_DETAILS } else { 0.0 };
        rect.with_max_y(rect.bottom() - under)
    }
}
