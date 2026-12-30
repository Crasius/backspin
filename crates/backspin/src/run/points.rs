//! The points the add-on reads: what each has now, and which views read it.
//!
//! A reading is open while a view on the screen reads it: the first that does has the host ask, and
//! with the last one it ends. A view that is drawn says anew what it reads ([`begins`], [`ends`]), and
//! what it reads no more ends before the host hears of what is new: it keeps so many open at once.
//! What it had no room for all the same is asked again once something of this add-on ended.

use std::any::Any;
use std::collections::BTreeSet;
use std::rc::Rc;

use backspin_contract::message::{FromAddon, Level, Ticket, ViewId};
use backspin_contract::op::{Fault, FaultKind, Op};
use backspin_contract::point::{Gift, Point, Within};
use backspin_contract::{Blob, answer};

use super::{drawing, next, redraw, say, say_once, with};

/// One point, about one thing.
pub(super) struct Reading {
    point: Point,
    about: Blob,
    /// What its views give with it, so that the host sees a circle.
    within: Option<Within>,
    stands: Stands,
    readers: BTreeSet<ViewId>,
    gifts: Vec<Gift>,
    /// The same in the point's own type, once a view asked.
    read: Option<Rc<dyn Any>>,
}

/// What the host knows of a reading.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    New,
    /// It is open there, by this ticket.
    Open(Ticket),
    /// The host had no room for it.
    Waits,
    /// The host refused it, and would again.
    Refused,
}

impl Reading {
    /// Has the host open it.
    fn opens(&mut self) -> FromAddon {
        let ticket = Ticket(next());
        self.stands = Stands::Open(ticket);
        let (point, about) = (self.point.clone(), self.about.clone());
        let op = Op::Point { point, about, within: self.within.clone() };
        FromAddon::Do { ticket, op }
    }
}

/// What there is at `point` about this, as `read` makes it of the gifts.
#[track_caller]
pub(crate) fn gifts<V: 'static>(
    point: Point,
    about: Blob,
    read: impl FnOnce(&[Gift]) -> V,
) -> Option<Rc<V>> {
    let view = drawing();
    let gives =
        view.map(|view| with(|own| own.views.borrow().get(&view).map(|own| own.gives.clone())));
    if matches!(gives, Some(None)) {
        // What a memo worked out stays, and so would the question to the other add-ons.
        let says = "is read in a view, never in a `Memo`: it remembers its values itself";
        say_once(Level::Error, &point.name, says);
        return None;
    }
    let gives = gives.flatten();
    let found = with(|own| {
        let mut readings = own.readings.borrow_mut();
        let is_it = |own: &Reading| {
            own.point == point
                && own.about == about
                && gives.as_ref().is_none_or(|gives| own.within == *gives)
        };
        let at = match (readings.iter().position(is_it), gives) {
            (Some(at), _) => at,
            // Said to the host with the rest of the view ([`ends`]).
            (None, Some(within)) => {
                let (readers, gifts) = (BTreeSet::new(), Vec::new());
                let stands = Stands::New;
                let new = Reading { point, about, within, stands, readers, gifts, read: None };
                readings.push(new);
                readings.len() - 1
            }
            (None, None) => return None,
        };
        let reading = readings.get_mut(at)?;
        reading.readers.extend(view);
        Some((reading.gifts.clone(), reading.read.clone(), at))
    });
    let (now, known, at) = found?;
    if let Some(known) = known.and_then(|own| own.downcast().ok()) {
        return Some(known);
    }
    // Not while they are borrowed: reading one can say that it is broken.
    let value = Rc::new(read(&now));
    with(|own| {
        if let Some(own) = own.readings.borrow_mut().get_mut(at) {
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

/// What nobody reads any more ends, then the host hears of what is new.
pub(super) fn ends() {
    let (gone, new) = with(|own| {
        let mut readings = own.readings.borrow_mut();
        let gone = readings.extract_if(.., |own| own.readers.is_empty());
        let gone = gone.filter_map(|own| match own.stands {
            Stands::Open(ticket) => Some(FromAddon::Cancel(ticket)),
            _ => None,
        });
        let gone: Vec<_> = gone.collect();
        let new = readings.iter_mut().filter(|own| own.stands == Stands::New);
        (gone, new.map(Reading::opens).collect::<Vec<_>>())
    });
    let has_room = !gone.is_empty();
    gone.into_iter().chain(new).for_each(say);
    if has_room {
        asks_again();
    }
}

/// Something of this add-on ended at the host: what waited for room is asked again.
pub(super) fn asks_again() {
    let again: Vec<_> = with(|own| {
        let mut readings = own.readings.borrow_mut();
        let waits = readings.iter_mut().filter(|own| own.stands == Stands::Waits);
        waits.map(Reading::opens).collect()
    });
    again.into_iter().for_each(say);
}

/// Whether `ticket` is a reading's, which hears what there is now.
pub(super) fn hears(ticket: Ticket, data: &Blob) -> bool {
    let readers = with(|own| {
        let mut readings = own.readings.borrow_mut();
        let own = readings.iter_mut().find(|own| own.stands == Stands::Open(ticket))?;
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

/// Whether `ticket` is a reading's, which the host refused; it stays without an answer, one there was no
/// room for until there is.
pub(super) fn is_refused(ticket: Ticket, fault: &Fault) -> bool {
    let is_full = fault.kind == FaultKind::Busy;
    let name = with(|own| {
        let mut readings = own.readings.borrow_mut();
        let own = readings.iter_mut().find(|own| own.stands == Stands::Open(ticket))?;
        own.stands = if is_full { Stands::Waits } else { Stands::Refused };
        Some(own.point.name.clone())
    });
    let Some(name) = name else { return false };
    let (level, says) =
        if is_full { (Level::Warning, "waits for room") } else { (Level::Error, "is not read") };
    say_once(level, &name, &format!("{says}: {}", fault.text));
    true
}
