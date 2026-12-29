//! A layer of an add-on that is smaller than the picture, as the user handles it: moved and sized
//! like the mouse pad and the keyboard ([`crate::part`]), without the add-on hearing of it. Its
//! place is the caller's to keep.

use bsp_i18n::t;
use bsp_model::clip::overlay::Place;
use egui::{Id, Rect, Response, Ui};

use crate::Grip;
use crate::part::{self, Handled, Hold, Names, Turn};
use crate::rules::Extent;

/// What the hold on one layer keeps between frames.
#[derive(Debug, Default)]
pub struct Layer {
    /// A drag, and where the layer stood before it.
    drag: Option<(Grip, Place)>,
    rest: Option<f64>,
}

impl Layer {
    /// The pointer and the keys on the layer `title` of `extent`, which stands at `place` on
    /// `picture`: where it stands after them.
    pub fn handle(
        &mut self,
        ui: &mut Ui,
        (id, title): (Id, &str),
        (place, extent): (Place, Extent),
        picture: Rect,
        now: f64,
    ) -> (Place, Response) {
        let (name, handle_name) = (t!("part.layer", title), t!("part.size_layer", title));
        let names = Names { id, handle: id.with("size"), name: &name, handle_name: &handle_name };
        let hold = Hold {
            grip: self.drag.map(|(grip, _)| grip),
            rest: &mut self.rest,
            is_selected: false,
            now,
            other: None,
        };
        let Handled { place: after, response, turn } =
            part::handled(ui, &names, hold, (place, extent), picture, |_, _, _| {});
        match turn {
            Turn::Stays => {}
            Turn::Began(grip) => self.drag = Some((grip, place)),
            Turn::Ended => self.drag = None,
            Turn::GivenUp => return (self.give_up().unwrap_or(place), response),
        }
        (after, response)
    }

    /// Ends a drag that is on its way: where the layer goes back to.
    pub fn give_up(&mut self) -> Option<Place> {
        self.drag.take().map(|(_, before)| before)
    }
}
