//! The views on the screen: what each shows, how it is drawn, and which handler a click is for.

use std::any::Any;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use backspin_contract::limits::ANSWERS;
use backspin_contract::message::{FromAddon, ViewId};
use backspin_contract::place::{Stands, Subject};
use backspin_contract::point::Within;
use backspin_contract::view::{HandAt, Phase, Value};
use backspin_contract::{Blob, encode};

use super::held::{self, Local};
use super::{Draw, Program, passed_over, points, spawn, subject, with, working_at};
use crate::action::Handler;

/// A view on the screen.
pub(super) struct Live {
    /// Which contribution.
    pub(super) name: String,
    /// The method that draws it, for a message to the author; empty where there is none.
    pub(super) method: String,
    /// The area it stands around or instead of, whose parts it can put into its view.
    pub(super) area: Option<(String, Stands)>,
    /// The point it gives to, and what about; none for a view.
    pub(super) gives: Option<Within>,
    pub(super) draw: Draw,
    pub(super) owner: Rc<dyn Any>,
    pub(super) subject: Rc<Subject>,
    pub(super) revision: u64,
    /// The handlers of the last [`ANSWERS`] answers, newest first: a click may still be about one
    /// before.
    pub(super) handlers: VecDeque<(u64, Vec<Handler>)>,
    /// What was sent last, so an unchanged view is not sent again.
    pub(super) last: Vec<u8>,
    /// The rows a list was asked for, by its key.
    pub(super) rows: BTreeMap<String, (u32, u32)>,
    /// What the components in it remember, by its name.
    pub(super) locals: BTreeMap<String, Local>,
    /// Who heard the start of what the user's hand is doing hears its end, whatever is shown then.
    pub(super) grips: BTreeMap<u32, Handler>,
}

pub(super) fn show(
    program: &Rc<dyn Program>,
    view: ViewId,
    contribution: String,
    subject: Subject,
) {
    if subject == Subject::Newer {
        passed_over(&contribution);
    }
    let sheet = with(|own| own.sheets.borrow().get(&contribution).cloned());
    let (draw, owner) = match sheet {
        Some(sheet) => (Rc::clone(&sheet.draw), Rc::clone(&sheet.owner)),
        None => match program.draw(&contribution) {
            Some(draw) => (draw, program.owner()),
            None => {
                return crate::warn(format!(
                    "The app asked for `{contribution}`, which is not in `setup`"
                ));
            }
        },
    };
    let about = if let Subject::Own(about) = &subject { about.clone() } else { Blob::default() };
    let live = Live {
        method: program.method(&contribution).unwrap_or_default(),
        area: program.area(&contribution),
        gives: program.gives_to(&contribution).map(|point| Within { point, about }),
        name: contribution,
        draw,
        owner,
        subject: Rc::new(subject),
        revision: 0,
        handlers: VecDeque::new(),
        last: Vec::new(),
        rows: BTreeMap::new(),
        locals: BTreeMap::new(),
        grips: BTreeMap::new(),
    };
    with(|own| {
        let mut views = own.views.borrow_mut();
        let mut live = live;
        if let Some(was) = views.remove(&view) {
            // The same view with another subject goes on counting, so an old click cannot hit it.
            // One on what only changed meanwhile means what it did.
            live.revision = was.revision;
            if was.name == live.name && subject::is_about_the_same(&was.subject, &live.subject) {
                live.handlers = was.handlers;
            }
            live.rows = was.rows;
            live.locals = was.locals;
            live.grips = was.grips;
        }
        views.insert(view, live);
        own.stale.borrow_mut().insert(view);
    });
}

/// The place is gone. Whoever heard the start of a drag in it hears that nothing comes of it, and
/// with the last view of a contribution the user has left it.
pub(super) fn hide(program: &Rc<dyn Program>, view: ViewId) {
    let gone = with(|own| {
        own.ahead.borrow_mut().remove(&view);
        own.views.borrow_mut().remove(&view)
    });
    let Some(Live { grips, owner, name, .. }) = gone else { return };
    points::begins(view);
    points::ends();
    for (grip, handler) in grips {
        let hand = HandAt { grip, phase: Phase::Cancel, ..HandAt::default() };
        let task = working_at(&name, || handler(&owner, Value::Hand(hand)));
        spawn(name.clone(), task);
    }
    let is_left = with(|own| own.views.borrow().values().all(|own| own.name != name));
    if let Some(handler) = program.closes(&name).filter(|_| is_left) {
        let task = working_at(&name, || handler(&owner, Value::None));
        spawn(name, task);
    }
}

pub(super) fn act(view: ViewId, revision: u64, action: u32, value: Value) {
    let found = with(|own| {
        let mut views = own.views.borrow_mut();
        let live = views.get_mut(&view)?;
        let handler = gripped(live, (revision, action), &value)?;
        Some((handler, Rc::clone(&live.owner), live.name.clone()))
    });
    // A click on something that was drawn over many times since: what it meant is gone.
    let Some((handler, owner, name)) = found else { return };
    let task = working_at(&name, || handler(&owner, value));
    spawn(name, task);
}

/// The handler of an action. A hand that goes on, a drag, keeps the one it began with, whatever
/// the view shows meanwhile: whoever heard its start hears its end.
fn gripped(live: &mut Live, (revision, action): (u64, u32), value: &Value) -> Option<Handler> {
    let grip = match value {
        Value::Hand(hand) if hand.grip != 0 => Some((hand.grip, hand.phase)),
        _ => None,
    };
    // A start is a hand of its own, whatever the app counted before.
    if let Some((grip, phase)) = grip.filter(|(_, phase)| *phase != Phase::Start) {
        let is_over = matches!(phase, Phase::End | Phase::Cancel);
        let own = if is_over { live.grips.remove(&grip) } else { live.grips.get(&grip).cloned() };
        if own.is_some() {
            return own;
        }
    }
    let (_, handlers) = live.handlers.iter().find(|(own, _)| *own == revision)?;
    let handler = Rc::clone(handlers.get(action as usize)?);
    if let Some((grip, Phase::Start)) = grip {
        live.grips.insert(grip, Rc::clone(&handler));
    }
    Some(handler)
}

/// The struct the view that is being drawn belongs to.
pub(crate) fn owner_of_drawn() -> Option<Rc<dyn Any>> {
    with(|own| own.views.borrow().get(&own.drawing.get()?).map(|own| Rc::clone(&own.owner)))
}

/// The views of the contribution that is being drawn, but this one, that `are_it`.
fn others(are_it: impl Fn(&Live) -> bool) -> Vec<ViewId> {
    with(|own| {
        let (views, drawing) = (own.views.borrow(), own.drawing.get());
        let Some(name) = drawing.and_then(|own| Some(&views.get(&own)?.name)) else {
            return Vec::new();
        };
        let is_other = |(view, live): &(&ViewId, &Live)| {
            Some(**view) != drawing && live.name == *name && are_it(live)
        };
        views.iter().filter(is_other).map(|(view, _)| *view).collect()
    })
}

/// The rail that is being drawn has other lines now, maybe: whoever shows the clips of one is
/// drawn again.
pub(crate) fn redraw_lines() {
    super::redraw(others(|own| matches!(*own.subject, Subject::Shown(_))));
}

/// Whether the rail stands open beside the view of one line of it that is being drawn.
pub(crate) fn stands_beside() -> bool {
    !others(|own| *own.subject == Subject::None && own.revision > 0).is_empty()
}

pub(super) fn draw(view: ViewId) {
    let found = with(|own| {
        let views = own.views.borrow();
        let live = views.get(&view)?;
        Some((Rc::clone(&live.draw), Rc::clone(&live.subject)))
    });
    let Some((draw, subject)) = found else { return };
    let mut handlers = Vec::new();
    with(|own| {
        own.drawing.set(Some(view));
        own.reads_words.set(None);
    });
    held::begin_names(view);
    points::begins(view);
    let mut content = draw(&subject, &mut handlers);
    points::ends();
    held::end_names(view, &mut content, &mut handlers);
    with(|own| {
        own.drawing.set(None);
        let mut views = own.views.borrow_mut();
        let Some(live) = views.get_mut(&view) else { return };
        let bytes = encode(&content);
        let content = if live.revision > 0 && bytes == live.last {
            // The same picture whose handlers may mean something newer: a click from before still
            // finds the old ones.
            Blob::default()
        } else {
            live.last.clone_from(&bytes);
            Blob(bytes)
        };
        live.revision += 1;
        live.handlers.truncate(ANSWERS - 1);
        live.handlers.push_front((live.revision, handlers));
        let revision = live.revision;
        own.out.borrow_mut().push(FromAddon::Shown { view, revision, content });
    });
}
