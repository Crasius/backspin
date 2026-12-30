//! The points the add-on reads: what each has now, and which views read it.
//!
//! A reading is open while a view on the screen reads it: the first that does has the host ask, and
//! with the last one it ends. A view that is drawn says anew what it reads ([`begins`], [`ends`]).

use std::any::Any;
use std::collections::BTreeSet;
use std::rc::Rc;

use backspin_contract::message::{FromAddon, Level, Ticket, ViewId};
use backspin_contract::op::{Fault, Op};
use backspin_contract::point::{Gift, Point};
use backspin_contract::{Blob, answer};

use super::{drawing, next, redraw, say, say_once, with};

/// One point, about one thing.
pub(super) struct Reading {
    point: Point,
    about: Blob,
    /// The point its views give to, so that the host sees a circle.
    within: String,
    ticket: Ticket,
    readers: BTreeSet<ViewId>,
    gifts: Vec<Gift>,
    /// The same in the point's own type, once a view asked.
    read: Option<Rc<dyn Any>>,
}

/// What there is at `point` about this, as `read` makes it of the gifts.
#[track_caller]
pub(crate) fn gifts<V: 'static>(
    point: Point,
    about: Blob,
    read: impl FnOnce(&[Gift]) -> V,
) -> Option<Rc<V>> {
    let view = drawing();
    let within =
        view.map(|view| with(|own| own.views.borrow().get(&view).map(|own| own.gives_to.clone())));
    if within == Some(None) {
        // What a memo worked out stays, and so would the question to the other add-ons.
        let says = "is read in a view, never in a `Memo`: it remembers its values itself";
        say_once(Level::Error, &point.name, says);
        return None;
    }
    let within = within.flatten();
    let found = with(|own| {
        let mut readings = own.readings.borrow_mut();
        let is_it = |own: &Reading| {
            own.point == point
                && own.about == about
                && within.as_ref().is_none_or(|w| own.within == *w)
        };
        let at = readings.iter().position(is_it);
        let (at, asks) = match (at, view, within) {
            (Some(at), ..) => (at, None),
            (None, Some(_), Some(within)) => {
                let ticket = Ticket(next());
                let op = Op::Point {
                    point: point.clone(),
                    about: about.clone(),
                    within: within.clone(),
                };
                let (readers, gifts) = (BTreeSet::new(), Vec::new());
                readings.push(Reading { point, about, within, ticket, readers, gifts, read: None });
                (readings.len() - 1, Some(FromAddon::Do { ticket, op }))
            }
            _ => return None,
        };
        let reading = readings.get_mut(at)?;
        reading.readers.extend(view);
        Some((reading.gifts.clone(), reading.read.clone(), reading.ticket, asks))
    });
    let (given, known, ticket, asks) = found?;
    if let Some(asks) = asks {
        say(asks);
    }
    if let Some(known) = known.and_then(|own| own.downcast().ok()) {
        return Some(known);
    }
    // Not while they are borrowed: reading one can say that it is broken.
    let value = Rc::new(read(&given));
    with(|own| {
        let mut readings = own.readings.borrow_mut();
        if let Some(own) = readings.iter_mut().find(|own| own.ticket == ticket) {
            own.read = Some(Rc::clone(&value) as Rc<dyn Any>);
        }
    });
    Some(value)
}

/// `view` is drawn anew, or is gone: it reads nothing until it says so.
pub(super) fn begins(view: ViewId) {
    with(|own| {
        for own in own.readings.borrow_mut().iter_mut() {
            own.readers.remove(&view);
        }
    });
}

/// What nobody reads any more ends.
pub(super) fn ends() {
    let gone: Vec<Ticket> = with(|own| {
        let mut readings = own.readings.borrow_mut();
        let gone = readings.extract_if(.., |own| own.readers.is_empty());
        gone.map(|own| own.ticket).collect()
    });
    for ticket in gone {
        say(FromAddon::Cancel(ticket));
    }
}

/// Whether `ticket` is a reading's, which hears what there is now.
pub(super) fn hears(ticket: Ticket, data: &Blob) -> bool {
    let readers = with(|own| {
        let mut readings = own.readings.borrow_mut();
        let own = readings.iter_mut().find(|own| own.ticket == ticket)?;
        // It is the host's own; one that does not read says nothing new.
        if let Ok(gifts) = answer::GIFTS.read(data) {
            own.gifts = gifts;
            own.read = None;
        }
        Some(own.readers.clone())
    });
    let is_its = readers.is_some();
    redraw(readers.into_iter().flatten());
    is_its
}

/// Whether `ticket` is a reading's, which the host refused; it stays without an answer.
pub(super) fn is_refused(ticket: Ticket, fault: &Fault) -> bool {
    let name = with(|own| {
        let readings = own.readings.borrow();
        readings.iter().find(|own| own.ticket == ticket).map(|own| own.point.name.clone())
    });
    let Some(name) = name else { return false };
    say_once(Level::Error, &name, &format!("is not read: {}", fault.text));
    true
}
