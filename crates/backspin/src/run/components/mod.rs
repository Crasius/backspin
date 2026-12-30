//! The components in a view.
//!
//! - **In a view a component is a description** ([`Described`]): what its author wrote, with the room
//!   it was made in and those it was made for. It is drawn, finds what it remembers and starts its
//!   `run` where the view is sent to the app ([`stand`]). So one in a folder that is closed does
//!   nothing, one that was made for a dialog begins with it, and a [`Memo`](crate::Memo) holds no more
//!   than the description.
//! - **What it remembers goes from the one before to the one after.** That is found by its type and
//!   the line that made it, or by its id; what is not made again is gone, and its `run` ends. Several
//!   of one line are told apart by their order, which their author hears of if there is anything to
//!   mix up. The app gets the same name, so what is typed in it stays with it too.
//! - **Each place a description stands in has one of its own** ([`AnyComponent::begin`]).
//! - **One that is all a place of the add-on shows is the add-on's**: when the view is gone its `run`
//!   ends, and what it remembers is put away until the place shows the same thing again. At most one
//!   is put away for each place, the last.

mod names;

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::ops::Bound;
use std::path::Path;
use std::rc::Rc;

use backspin_contract::place::Subject;

use super::subject::{is_about_the_same, only_which};
use super::{Owners, cancel, drawing, is_at_work, owned, owners, spawn, warn_once, with};
use crate::component::{Component, Made, Place};
use crate::view::View;
pub(super) use names::Names;
pub(crate) use names::{begin_row, end_row, name_here, scoped};
use names::{go_back, go_into, name_of, number_of};

/// A component as somebody put it into a view (module doc).
#[derive(Clone)]
pub(crate) struct Described {
    component: Rc<dyn AnyComponent>,
    /// The room it was made in, and for whom.
    room: String,
    around: Option<Owners>,
    /// It is all its place shows, and so the add-on's.
    is_whole: bool,
}

impl Described {
    pub(crate) fn new<C: Made>(component: C, is_whole: bool) -> Self {
        let (room, around) = (name_here(""), owners());
        Self { component: Rc::new(component), room, around, is_whole }
    }

    /// `NoteRow=7`: what tells it from others of its kind; nothing where its author gave it no id.
    pub(crate) fn key(&self) -> Option<String> {
        let id = self.component.place().id.as_ref()?;
        Some(format!("{}={id}", self.component.name()))
    }

    /// `NoteRow::new(..)`, for a message to its author.
    pub(crate) fn said(&self) -> String {
        said(&*self.component)
    }

    /// Its name in the view.
    fn name(&self) -> String {
        let (own, name) = (&self.component, self.component.name());
        let name = match self.key() {
            Some(key) => key,
            None if self.is_whole => name.to_owned(),
            None => format!("{name}{}", number_of(own.place().line)),
        };
        name_of(&self.room, &name)
    }
}

/// A component with its type put away.
trait AnyComponent: Any {
    fn name(&self) -> &'static str;
    fn kind(&self) -> TypeId;
    fn place(&self) -> &Place;
    fn has_state(&self) -> bool;
    /// What it remembers, without its inputs.
    fn remembered(&self) -> Rc<dyn Any>;
    /// What it worked out goes; it is worked out again when it is asked for.
    fn forget_memos(&self);
    /// One to show: this one itself where nobody else holds it, else another with the same inputs. It
    /// goes on with what one of its kind `remembered`.
    fn begin(self: Rc<Self>, remembered: Option<&dyn Any>) -> Rc<dyn AnyComponent>;
    fn draw(&self) -> View;
    fn start(self: Rc<Self>) -> Option<u64>;
    fn this(self: Rc<Self>) -> Rc<dyn Any>;
}

impl<C: Made> AnyComponent for C {
    fn name(&self) -> &'static str {
        short_name::<C>()
    }

    fn kind(&self) -> TypeId {
        TypeId::of::<C>()
    }

    fn place(&self) -> &Place {
        Made::place(self)
    }

    fn has_state(&self) -> bool {
        TypeId::of::<C::States>() != TypeId::of::<()>()
    }

    fn remembered(&self) -> Rc<dyn Any> {
        Rc::new(self.states())
    }

    fn forget_memos(&self) {
        Made::forget_memos(self);
    }

    fn begin(self: Rc<Self>, remembered: Option<&dyn Any>) -> Rc<dyn AnyComponent> {
        let mut own = Rc::try_unwrap(self).unwrap_or_else(|shared| shared.another());
        if let Some(states) = remembered.and_then(|own| own.downcast_ref()) {
            own.go_on_with(states);
        }
        Rc::new(own)
    }

    fn draw(&self) -> View {
        self.view()
    }

    fn start(self: Rc<Self>) -> Option<u64> {
        appear(&self)
    }

    fn this(self: Rc<Self>) -> Rc<dyn Any> {
        self
    }
}

/// Starts what `this` does while it is shown.
pub(crate) fn appear<C: Component>(this: &Rc<C>) -> Option<u64> {
    let this = Rc::clone(this);
    spawn(short_name::<C>(), Some(Box::pin(async move { this.run().await })))
}

/// A component as it stood when its view was drawn last.
#[derive(Clone)]
pub(super) struct Instance {
    component: Rc<dyn AnyComponent>,
    /// What it was made of, where others hold that too: shown again it is this one.
    made_of: Option<Rc<dyn AnyComponent>>,
    /// The view still asked for it.
    is_asked: bool,
    /// It is all its place shows, and so the add-on's.
    is_kept: bool,
    run: Option<u64>,
}

/// What the component of a place that is not open remembers.
pub(super) struct PutAway {
    name: String,
    remembered: Rc<dyn Any>,
    /// What it was shown about.
    about: Rc<Subject>,
}

/// A component that was drawn, while what it is made of is sent.
pub(crate) struct Standing {
    name: String,
    /// The room names stood in before.
    room: String,
    /// It was not there when the view was drawn last: for whom it starts.
    new: Option<(Rc<dyn AnyComponent>, Owners)>,
    /// Others have its name too; whether there is anything to mix up already.
    twice: Option<(Rc<dyn AnyComponent>, bool)>,
}

/// Draws a component where its view is sent. Until [`stood`] names stand in its room.
pub(crate) fn stand(described: Described) -> (Standing, View) {
    let mut name = described.name();
    let Described { component, around, is_whole, .. } = described;
    let mut before = instance(&name);
    let is_again = before.as_ref().is_some_and(|own| own.is_asked);
    if is_again {
        let count = with(|own| own.names.borrow_mut().again(&name));
        name = format!("{name}.{count}");
        before = instance(&name);
    }
    let made_of = (Rc::strong_count(&component) > 1).then(|| Rc::clone(&component));
    let runs_on = before.as_ref().and_then(|own| own.run).is_some_and(is_at_work);
    let (component, run, is_new) = match before {
        // Of the same description it has the same inputs: it is that very one.
        Some(before) if is_same(before.made_of.as_ref(), made_of.as_ref()) => {
            (before.component, before.run, false)
        }
        Some(before) if before.component.kind() == component.kind() => {
            (component.begin(Some(&*before.component.remembered())), before.run, false)
        }
        // One of another type with the same name and id stood there.
        Some(before) => {
            before.run.into_iter().for_each(cancel);
            (component.begin(None), None, true)
        }
        None => {
            let remembered = if is_whole { take_back(&name) } else { None };
            (component.begin(remembered.as_deref()), None, true)
        }
    };
    let shown = Rc::clone(&component);
    keep(&name, Instance { component: shown, made_of, is_asked: true, is_kept: is_whole, run });
    let twice = is_again.then(|| (Rc::clone(&component), runs_on || component.has_state()));
    let owners = Owners::of(Rc::clone(&component).this(), around);
    let room = go_into(&name);
    let view = owned(Some(owners.clone()), || component.draw());
    let new = (is_new && drawing().is_some()).then_some((component, owners));
    (Standing { name, room, new, twice }, view)
}

/// All of a component is sent. What it does begins if it was not there before and `is_shown`. Says its
/// whole name in the view.
pub(crate) fn stood(standing: Standing, is_shown: bool) -> String {
    let Standing { name, room, new, twice } = standing;
    go_back(room);
    if let Some((component, owners)) = new.filter(|_| is_shown) {
        let run = owned(Some(owners), || component.start());
        change(&name, |own| own.run = run);
    }
    let is_mixed_up = |(_, is_known): &(_, bool)| *is_known || has_others(&name);
    if let Some((component, _)) = twice.filter(is_mixed_up) {
        stands_twice(&*component);
    }
    name
}

fn is_same(before: Option<&Rc<dyn AnyComponent>>, now: Option<&Rc<dyn AnyComponent>>) -> bool {
    matches!((before, now), (Some(before), Some(now)) 
        if std::ptr::addr_eq(Rc::as_ptr(before), Rc::as_ptr(now)))
}

/// The one of this name in the view that is being drawn. Outside of one nothing is remembered.
fn instance(name: &str) -> Option<Instance> {
    with(|own| own.views.borrow().get(&drawing()?)?.instances.get(name).cloned())
}

fn keep(name: &str, instance: Instance) {
    let before = with(|own| {
        let mut views = own.views.borrow_mut();
        views.get_mut(&drawing()?)?.instances.insert(name.to_owned(), instance)
    });
    // What it holds may do something when it goes, so nothing is borrowed here.
    drop(before);
}

fn change(name: &str, change: impl FnOnce(&mut Instance)) {
    with(|own| {
        let mut views = own.views.borrow_mut();
        drawing().and_then(|view| views.get_mut(&view)?.instances.get_mut(name)).map(change)
    });
}

/// Whether there are components in the one that is called `name` in the view.
fn has_others(name: &str) -> bool {
    let inside = format!("{name}/");
    let found = with(|own| {
        let views = own.views.borrow();
        let all = &views.get(&drawing()?)?.instances;
        let after = (Bound::Excluded(&*inside), Bound::Unbounded);
        let (next, _) = all.range::<str, _>(after).next()?;
        Some(next.starts_with(&inside))
    });
    found.unwrap_or_default()
}

/// What was put away for the place that is being drawn, if it was the same one about the same thing.
fn take_back(name: &str) -> Option<Rc<dyn Any>> {
    with(|own| {
        let views = own.views.borrow();
        let live = views.get(&drawing()?)?;
        let mut all = own.put_away.borrow_mut();
        let is_it =
            |away: &PutAway| away.name == name && is_about_the_same(&away.about, &live.subject);
        all.get(&live.name).filter(|away| is_it(away))?;
        all.remove(&live.name).map(|away| away.remembered)
    })
}

/// The view of `place` about `subject` is gone. What the add-on keeps of it does nothing until it is
/// shown again.
pub(super) fn put_away(
    place: &str,
    subject: &Rc<Subject>,
    instances: &mut BTreeMap<String, Instance>,
) {
    for (name, Instance { component, run, .. }) in instances.extract_if(.., |_, own| own.is_kept) {
        run.into_iter().for_each(cancel);
        if component.has_state() {
            component.forget_memos();
            let (remembered, about) = (component.remembered(), only_which(subject));
            let away = PutAway { name, remembered, about };
            let before = with(|own| own.put_away.borrow_mut().insert(place.to_owned(), away));
            // What it holds may do something when it goes, so nothing is borrowed here.
            drop(before);
        }
    }
}

fn said(component: &dyn AnyComponent) -> String {
    format!("{}::new(..)", component.name())
}

fn stands_twice(component: &dyn AnyComponent) {
    let Place { line, id } = component.place();
    // `.map(NoteRow::new)`: the line is one of the standard library, which helps nobody.
    let made = if Path::new(line.file()).ends_with("ops/function.rs") {
        format!("handed over as `{}::new`", component.name())
    } else {
        line.to_string()
    };
    let text = match id {
        Some(id) => format!("stands twice in a view with the id `{id}` ({made})"),
        None => format!("stands more than once in a view ({made})"),
    };
    warn_once(
        &said(component),
        &format!("{text}, so only their order tells them apart: use `each(..)` or `.id(..)`"),
    );
}

/// The view begins to be drawn: nobody has asked for its components yet.
pub(super) fn begin_components(instances: &mut BTreeMap<String, Instance>) {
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
    for Instance { run, component, .. } in gone {
        run.into_iter().for_each(cancel);
        drop(component);
    }
}

/// `NoteRow` of `coach::notes::NoteRow<T>`.
fn short_name<C>() -> &'static str {
    let name = std::any::type_name::<C>();
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name)
}
