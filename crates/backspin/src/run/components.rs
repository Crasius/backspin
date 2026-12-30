//! The components in a view, and whose handler runs.
//!
//! - **A component is made anew whenever its view is drawn** ([`stand`]). What it remembers goes
//!   from the one before to the one after, which is found by its type and the line that made it, or
//!   by its id; what is not made again is gone, and its `run` ends. Several of one line are told
//!   apart by their order, which their author hears of if there is anything to mix up.
//! - **One that is all a place of the add-on shows is the add-on's** ([`stand_in_place`]): when the
//!   view is gone its `run` ends, and it is put away until the place shows the same thing again. At
//!   most one is put away for each place, the last.
//! - **A handler remembers whose view it was made in** ([`Owners`]). It runs on the nearest struct
//!   it fits, from the component outwards, also after it waited.

use std::any::Any;
use std::collections::BTreeMap;
use std::panic::Location;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use backspin_contract::place::Subject;

use super::subject::is_about_the_same;
use super::{cancel, drawing, is_at_work, name_here, scoped, spawn, warn_once, with};
use crate::action::Task;
use crate::component::{Component, Made, Place};
use crate::error::Result;
use crate::view::View;

/// The struct whose view is being drawn or whose handler runs, and those around it. Nobody stands
/// for the add-on itself, which every handler finds.
#[derive(Clone)]
pub(crate) struct Owners(Rc<Owner>);

struct Owner {
    this: Rc<dyn Any>,
    around: Option<Owners>,
}

impl Owners {
    /// Nobody but `this`.
    pub(crate) fn only(this: Rc<dyn Any>) -> Self {
        Self(Rc::new(Owner { this, around: None }))
    }
}

/// Those for whom something is made right now.
pub(crate) fn owners() -> Option<Owners> {
    with(|own| own.owners.borrow().clone())
}

/// Runs `work` for `owners`.
pub(crate) fn owned<R>(owners: Option<Owners>, work: impl FnOnce() -> R) -> R {
    let before = with(|own| own.owners.replace(owners));
    let result = work();
    with(|own| own.owners.replace(before));
    result
}

/// The nearest `T` of those for whom something runs.
pub(crate) fn nearest<T: 'static>() -> Option<Rc<T>> {
    let all = owners();
    let mut each = std::iter::successors(all.as_ref(), |Owners(owner)| owner.around.as_ref());
    each.find_map(|Owners(owner)| Rc::clone(&owner.this).downcast().ok())
}

/// Work that goes on for its own `owners`, whoever polls it.
pub(crate) struct Owned {
    pub(crate) owners: Option<Owners>,
    pub(crate) task: Task,
}

impl Future for Owned {
    type Output = Result;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Result> {
        let Self { owners, task } = self.get_mut();
        owned(owners.clone(), || task.as_mut().poll(context))
    }
}

/// A component as it stood when its view was drawn last.
pub(super) struct Instance {
    this: Rc<dyn Any>,
    /// The view still asked for it.
    is_asked: bool,
    /// It is all its place shows, and so the add-on's.
    is_kept: bool,
    run: Option<u64>,
}

/// The component of a place that is not open.
pub(super) struct PutAway {
    this: Rc<dyn Any>,
    /// What it was shown about.
    subject: Rc<Subject>,
}

/// What the runtime knows of the components of the view that is being drawn, and where in the code
/// components are made.
#[derive(Default)]
pub(super) struct Lines {
    /// A number for each line, in their order.
    known: BTreeMap<Location<'static>, usize>,
    /// How many more of the same there were.
    again: BTreeMap<String, usize>,
}

/// Puts a component into the view that is being drawn. Outside of one nothing remembers it.
pub(crate) fn stand<C: Made>(component: C) -> View {
    let place = component.place().clone();
    let name = short_name::<C>();
    let mut key = with(|own| {
        let mut lines = own.lines.borrow_mut();
        let next = lines.known.len();
        match &place.id {
            Some(id) => format!("{name}={id}"),
            None => format!("{name}{}", lines.known.entry(*place.line).or_insert(next)),
        }
    });
    let mut whole = name_here(&key);
    let mut found = take(&whole);
    let is_again = matches!(found, Taken::Again(_));
    if let Taken::Again(count) = found {
        key = format!("{key}.{count}");
        whole = name_here(&key);
        found = take(&whole);
    }
    let runs_on = matches!(&found, Taken::Before(_, Some(run)) if is_at_work(*run));
    let view = put(component, &key, found, false);
    if is_again && (C::REMEMBERS || runs_on || has_others(&whole)) {
        stands_twice(name, &place);
    }
    view
}

/// Whether there are components in the one that is called `name` in the view.
fn has_others(name: &str) -> bool {
    let inside = format!("{name}/");
    let found = with(|own| {
        let views = own.views.borrow();
        let all = &views.get(&drawing()?)?.instances;
        Some(all.keys().any(|other| other.starts_with(&inside)))
    });
    found.unwrap_or_default()
}

/// Puts the component that is all a place of the add-on shows into its view: the one that was put
/// away when the place was open last, if it was about the same.
pub(crate) fn stand_in_place<C: Made>(component: C) -> View {
    let key = short_name::<C>();
    let found = match take(&name_here(key)) {
        Taken::New => take_back(),
        found => found,
    };
    put(component, key, found, true)
}

fn put<C: Made>(mut component: C, key: &str, found: Taken, is_kept: bool) -> View {
    let whole = name_here(key);
    let (before, run, is_shown) = match found {
        Taken::Before(this, run) => (this.downcast::<C>().ok(), run, true),
        Taken::PutAway(this) => (this.downcast().ok(), None, false),
        Taken::New | Taken::Again(_) => (None, None, false),
    };
    let goes_on = before.is_some() && is_shown;
    match &before {
        Some(before) => component.remember(before),
        // Another type with the same name and id stood there.
        None => run.into_iter().for_each(cancel),
    }
    let this = Rc::new(component);
    let owners = Owners(Rc::new(Owner { this: Rc::clone(&this) as _, around: owners() }));
    let view = owned(Some(owners.clone()), || scoped(key, || this.view()));
    let run =
        if goes_on || drawing().is_none() { run } else { owned(Some(owners), || appear(&this)) };
    keep(whole, Instance { this, is_asked: true, is_kept, run });
    view
}

/// Starts what `this` does while it is shown.
pub(crate) fn appear<C: Component>(this: &Rc<C>) -> Option<u64> {
    let this = Rc::clone(this);
    spawn(short_name::<C>(), Some(Box::pin(async move { this.run().await })))
}

/// What there is under a name.
enum Taken {
    New,
    Before(Rc<dyn Any>, Option<u64>),
    PutAway(Rc<dyn Any>),
    /// It stands in this drawing already, with so many more.
    Again(usize),
}

fn take(name: &str) -> Taken {
    let Some(view) = drawing() else { return Taken::New };
    with(|own| {
        let views = own.views.borrow();
        let Some(before) = views.get(&view).and_then(|live| live.instances.get(name)) else {
            return Taken::New;
        };
        if !before.is_asked {
            return Taken::Before(Rc::clone(&before.this), before.run);
        }
        let mut lines = own.lines.borrow_mut();
        let count = lines.again.entry(name.to_owned()).or_insert(1);
        *count += 1;
        Taken::Again(*count)
    })
}

/// What was put away for the place that is being drawn, if it was about the same.
fn take_back() -> Taken {
    let found = with(|own| {
        let views = own.views.borrow();
        let live = views.get(&drawing()?)?;
        let mut all = own.put_away.borrow_mut();
        all.get(&live.name).filter(|away| is_about_the_same(&away.subject, &live.subject))?;
        all.remove(&live.name)
    });
    found.map_or(Taken::New, |away| Taken::PutAway(away.this))
}

/// The view of `place` about `subject` is gone. What the add-on keeps of it does nothing until it
/// is shown again.
pub(super) fn put_away(
    place: &str,
    subject: &Rc<Subject>,
    instances: &mut BTreeMap<String, Instance>,
) {
    for (_, Instance { this, run, .. }) in instances.extract_if(.., |_, own| own.is_kept) {
        run.into_iter().for_each(cancel);
        let away = PutAway { this, subject: Rc::clone(subject) };
        let before = with(|own| own.put_away.borrow_mut().insert(place.to_owned(), away));
        // What it holds may do something when it goes, so nothing is borrowed here.
        drop(before);
    }
}

fn keep(name: String, instance: Instance) {
    let before = with(|own| {
        let mut views = own.views.borrow_mut();
        views.get_mut(&drawing()?)?.instances.insert(name, instance)
    });
    // What it holds may do something when it goes, so nothing is borrowed here.
    drop(before);
}

fn stands_twice(name: &str, place: &Place) {
    let Place { line, id } = place;
    let what = format!("{name}::new(..)");
    // `.map(NoteRow::new)`: the line is one of the standard library, which helps nobody.
    let made = if Path::new(line.file()).ends_with("ops/function.rs") {
        format!("handed over as `{name}::new`")
    } else {
        line.to_string()
    };
    let text = match id {
        Some(id) => format!("stands twice in a view with the id `{id}` ({made})"),
        None => format!("stands more than once in a view ({made})"),
    };
    warn_once(
        &what,
        &format!("{text}, so only their order tells them apart: use `each(..)` or `.id(..)`"),
    );
}

/// The view begins to be drawn: nobody has asked for its components yet.
pub(super) fn begin_components(instances: &mut BTreeMap<String, Instance>) {
    with(|own| own.lines.borrow_mut().again.clear());
    for instance in instances.values_mut() {
        instance.is_asked = false;
    }
}

/// Those nobody asked for any more.
pub(super) fn not_asked(instances: &mut BTreeMap<String, Instance>) -> Vec<Instance> {
    instances.extract_if(.., |_, own| !own.is_asked).map(|(_, own)| own).collect()
}

/// They are no longer shown: what they do ends where it waits.
pub(super) fn leave(gone: impl IntoIterator<Item = Instance>) {
    for Instance { run, this, .. } in gone {
        if let Some(run) = run {
            cancel(run);
        }
        drop(this);
    }
}

/// `NoteRow` of `coach::notes::NoteRow<T>`.
fn short_name<C>() -> &'static str {
    let name = std::any::type_name::<C>();
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name)
}
