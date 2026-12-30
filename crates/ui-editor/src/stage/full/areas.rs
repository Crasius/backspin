//! Full screen as areas add-ons stand in ([`super::super::areas`]): the title row, the control row
//! and what stands there at the end of a clip.
//!
//! - **The rows are never replaced**: the way out is in both. What stands around or beside one makes
//!   it higher, into the picture ([`Rows`]).
//! - **They keep their add-ons while they are hidden**: what stands in them is asked for in every
//!   frame, so nothing moves when the pointer brings them back. The end is asked for from the start,
//!   so a clip that ends shows an add-on's end at once.
//! - **An end of an add-on's own has no countdown**: nothing would tell the user that the next clip
//!   is about to open. The strip and the replay button in the row below it stay.
//! - **On the picture everything is dark**: what add-ons have there wears the dark theme in the
//!   light one too, as the app's own chrome does.

use std::sync::Arc;

use egui::{Rect, Ui, pos2, vec2};
use ui_theme::theme::look::{self, Look};
use ui_theme::theme::tokens::full as sizes;
use ui_view::areas::Stood;
use ui_view::places::Taken;

use super::super::Stage;
use super::super::areas::{self as pages, Laid, Page, Who};
use super::super::layout::{Places, Rows};
use super::{dock, overlays, title};

pub(in crate::stage) const FULL: &str = "backspin/full-screen";
pub(super) const CONTROLS: &str = "backspin/full-screen/controls";
pub(super) const TITLE: &str = "backspin/full-screen/title";
const END: &str = "backspin/full-screen/end";

/// How wide the end is: the replay button and the next clip's card beside it.
const END_WIDTH: f32 = sizes::REPLAY + sizes::END_GAP + sizes::NEXT_CARD;

/// Full screen in `places`, with room for what add-ons have in its rows. What the user pressed one
/// of its keys for is done then.
pub(in crate::stage) fn lay_out(ui: &Ui, stage: &mut Stage<'_>, places: &Places) -> Laid {
    let taken = pages::taken(stage, FULL);
    let own = Own::of(stage, &taken);
    let row = |stage: &mut Stage<'_>, area, own_row: Rect| {
        own_row.height() + own.more(ui, stage, area, own_row.width())
    };
    let title = row(stage, TITLE, places.head);
    let controls = row(stage, CONTROLS, places.controls);
    let places = Places::full_screen(places.picture, Rows { title, controls });
    let end = own.stood(ui, stage, END, end_width(&places));
    own.keys(ui, stage, TITLE, places.head.width());
    own.keys(ui, stage, CONTROLS, places.controls.width());
    if stage.full.end.is_some() {
        own.keys(ui, stage, END, end_width(&places));
        if end.is_replaced {
            stage.full.stop();
        }
    }
    Laid { places, stood: Stood::default(), details: None }
}

/// Draws `area` into `rect` with everybody who stands in it.
pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, area: &str, rect: Rect) {
    let taken = pages::taken(stage, FULL);
    let own = Own::of(stage, &taken);
    if !own.is_taken(area) {
        return own.area(ui, stage, area, rect);
    }
    let look = look::now(ui.ctx());
    let own = Own { look: Some(&look), ..own };
    let on_picture = Arc::new(look.on_picture());
    look::scoped(ui, &on_picture, |ui| own.area(ui, stage, area, rect));
}

/// Draws the end of the clip over its picture.
pub(super) fn end(ui: &mut Ui, stage: &mut Stage<'_>, places: &Places) {
    let picture = places.picture;
    let room = Rect::from_min_max(
        pos2(picture.left(), picture.top() + sizes::END_TOP),
        pos2(picture.right(), picture.bottom() - sizes::END_BOTTOM),
    );
    let taken = pages::taken(stage, FULL);
    let own = Own::of(stage, &taken);
    let rect = if own.is_taken(END) {
        let width = end_width(places);
        let high = own.high(ui, stage, END, width) + own.more(ui, stage, END, width);
        Rect::from_center_size(room.center(), vec2(width, high.min(room.height())))
    } else {
        room
    };
    show(ui, stage, END, rect);
}

fn end_width(places: &Places) -> f32 {
    END_WIDTH.min(places.head.width())
}

/// The app's own way of drawing the areas of full screen.
#[derive(Clone, Copy)]
struct Own<'f> {
    who: Who<'f>,
    /// How the app looks, which its own parts keep among those of add-ons.
    look: Option<&'f Arc<Look>>,
}

impl<'f> Own<'f> {
    fn of<'a: 'f>(stage: &Stage<'a>, taken: &'f Taken) -> Self {
        Self { who: Who { taken, game: &stage.here.game }, look: None }
    }
}

impl Page for Own<'_> {
    fn who(&self) -> Who<'_> {
        self.who
    }

    fn high(self, ui: &Ui, stage: &Stage<'_>, area: &str, _: f32) -> f32 {
        match area {
            CONTROLS => sizes::CONTROLS,
            TITLE => sizes::TITLE_HEIGHT,
            END => overlays::end_height(ui, stage),
            _ => 0.0,
        }
    }

    fn draw(self, ui: &mut Ui, stage: &mut Stage<'_>, area: &str, rect: Rect) {
        let mut own = |ui: &mut Ui| match area {
            CONTROLS => dock::controls(ui, stage, rect),
            TITLE => title::show(ui, stage, rect),
            END => overlays::end_card(ui, stage, rect),
            _ => {}
        };
        match self.look {
            Some(look) => look::scoped(ui, look, own),
            None => own(ui),
        }
    }
}
