//! The components in a view.
//!
//! - **In a view a component is a description** ([`Described`]): what its author wrote, with where it
//!   was made and those it was made for. It is drawn, finds what it remembers and starts its
//!   `run` where the view is sent to the app ([`stand`]). So one in a folder that is closed does
//!   nothing, one that was made for a dialog begins with it, and a [`Memo`](crate::Memo) holds no more
//!   than the description.
//! - **What it remembers goes from the one before to the one after.** That is found by where it is
//!   shown, its type and its id or the line that made it (`names`); what is not made again is gone.
//!   Several of one line are told apart by their order, which their author hears of if there is anything
//!   to mix up. The app gets the same name, so what is typed in it stays with it too.
//! - **Each place a description stands in has one of its own**, whoever else has a copy of the
//!   description ([`AnyComponent::begin`]).
//! - **One that is gone is gone as a whole** ([`Gone`]): its `run` ends, and so does what it worked out,
//!   which can hold the component itself. Handlers that are on their way still find it. All that goes
//!   while a view is drawn does so once that is done ([`let_go`]), for a view only reads, and what an
//!   author keeps may write when it goes.
//! - **One that is all a place of the add-on shows is the add-on's**: when the view is gone its `run`
//!   ends, and what it remembers is put away for the next one that opens there. If that is another one
//!   it is forgotten. At most one is put away for each place, the last.

mod names;

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Bound;
use std::path::Path;
use std::rc::Rc;

use backspin_contract::place::Subject;

use super::owners::EndsWith;
use super::subject::{is_about_the_same, only_which};
use super::{Owners, cancel, drawing, is_at_work, owned, owners, spawn, warn_once, with};
use crate::component::{Component, Made, Place};
use crate::view::View;
use names::{Here, Name, Origin, go_back, go_into, name_of, number_of, origin, word};
pub(super) use names::{Names, by_nobody};
pub(crate) use names::{Step, go_to_row, in_step, leave_row, name_here, scoped};

/// A component as somebody put it into a view (module doc).
#[derive(Clone)]
pub(crate) struct Described {
    component: Rc<dyn AnyComponent>,
    /// Where it was made, and for whom.
    origin: Origin,
    around: Option<Owners>,
    /// It is all its place shows, and so the add-on's.
    is_whole: bool,
}

impl Described {
    pub(crate) fn new<C: Made>(component: C, is_whole: bool) -> Self {
        let (origin, around) = (origin(), owners());
        Self { component: Rc::new(component), origin, around, is_whole }
    }

    /// Whether its author said which one it is.
    pub(crate) fn has_id(&self) -> bool {
        self.component.place().id.is_some()
    }

    /// `NoteRow::new(..)`, for a message to its author.
    pub(crate) fn said(&self) -> String {
        said(&*self.component)
    }

    /// Its name in the view.
    fn name(&self) -> Name {
        let (place, name) = (self.component.place(), self.component.name());
        let name = match &place.id {
            Some(id) => format!("{name}={}", word(id)),
            None if self.is_whole => name.to_owned(),
            None => format!("{name}#{}", number_of(place.line)),
        };
        name_of(&self.origin, &name)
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
    /// The same to put away.
    fn to_put_away(&self) -> Rc<dyn Any>;
    /// One to show, with these inputs. It goes on with what one of its kind `remembered`, or it begins
    /// anew: a copy its author made of it has the states of the first one until then.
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
        C::REMEMBERS
    }

    fn remembered(&self) -> Rc<dyn Any> {
        self.states()
    }

    fn to_put_away(&self) -> Rc<dyn Any> {
        self.states_to_put_away()
    }

    fn begin(self: Rc<Self>, remembered: Option<&dyn Any>) -> Rc<dyn AnyComponent> {
        let mut own = Rc::try_unwrap(self).unwrap_or_else(|shared| shared.another());
        match remembered {
            Some(states) => own.go_on_with(states),
            None => own.begin_anew(),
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
    /// What it started besides, to end with it.
    ends: EndsWith,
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
    name: Name,
    /// Where names stood before.
    before: Here,
    /// It was not there when the view was drawn last: for whom it starts.
    new: Option<(Rc<dyn AnyComponent>, Owners)>,
    /// Others have its name too; whether there is anything to mix up already.
    twice: Option<(Rc<dyn AnyComponent>, bool)>,
}

impl Standing {
    /// Which component it is among those that the one around it shows.
    pub(crate) fn step(&self) -> &str {
        self.name.step()
    }
}

/// Draws a component where its view is sent. Until [`stood`] names stand in its room.
pub(crate) fn stand(described: Described) -> (Standing, View) {
    let mut name = described.name();
    let Described { component, around, is_whole, .. } = described;
    let mut before = instance(&name.whole);
    let is_again = before.as_ref().is_some_and(|own| own.is_asked);
    if is_again {
        let count = with(|own| own.names.borrow_mut().again(&name.whole));
        name.whole = format!("{}/*{count}", name.whole);
        before = instance(&name.whole);
    }
    let made_of = (Rc::strong_count(&component) > 1).then(|| Rc::clone(&component));
    let runs_on = before.as_ref().and_then(|own| own.run).is_some_and(is_at_work);
    let ends = before.as_ref().map(|own| own.ends.clone());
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
            goes([Gone::Component(before)]);
            (component.begin(None), None, true)
        }
        None => {
            let remembered = if is_whole { take_back(&name.whole) } else { None };
            (component.begin(remembered.as_deref()), None, true)
        }
    };
    let ends = ends.filter(|_| !is_new).unwrap_or_default();
    let (shown, ending) = (Rc::clone(&component), ends.clone());
    let own = Instance {
        component: shown,
        made_of,
        is_asked: true,
        is_kept: is_whole,
        run,
        ends: ending,
    };
    keep(&name.whole, own);
    let twice = is_again.then(|| (Rc::clone(&component), runs_on || component.has_state()));
    let owners = Owners::among(Rc::clone(&component).this(), around, ends);
    let before = go_into(&name);
    let view = owned(Some(owners.clone()), || component.draw());
    let new = (is_new && drawing().is_some()).then_some((component, owners));
    (Standing { name, before, new, twice }, view)
}

/// All of a component is sent. What it does begins if it was not there before and `is_shown`.
pub(crate) fn stood(standing: Standing, is_shown: bool) {
    let Standing { name: Name { whole: name, .. }, before, new, twice } = standing;
    go_back(before);
    if let Some((component, owners)) = new.filter(|_| is_shown) {
        let run = owned(Some(owners), || component.start());
        change(&name, |own| own.run = run);
    }
    let is_mixed_up = |(_, is_known): &(_, bool)| *is_known || has_others(&name);
    if let Some((component, _)) = twice.filter(is_mixed_up) {
        stands_twice(&*component);
    }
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
    goes(before.map(Gone::Drawing));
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
/// If not, the user has seen another one there since, and it is forgotten.
fn take_back(name: &str) -> Option<Rc<dyn Any>> {
    let away = with(|own| {
        let views = own.views.borrow();
        let live = views.get(&drawing()?)?;
        let away = own.put_away.borrow_mut().remove(&live.name)?;
        let is_it = away.name == name && is_about_the_same(&away.about, &live.subject);
        Some((away, is_it))
    });
    let (away, is_it) = away?;
    if is_it {
        return Some(away.remembered);
    }
    goes([Gone::Kept(Box::new(away))]);
    None
}

/// The view of `place` about `subject` is gone. What the add-on keeps of it does nothing until it is
/// shown again.
pub(super) fn put_away(
    place: &str,
    subject: &Rc<Subject>,
    instances: &mut BTreeMap<String, Instance>,
) {
    for (name, own) in instances.extract_if(.., |_, own| own.is_kept) {
        let remembered = own.component.has_state().then(|| own.component.to_put_away());
        goes([Gone::Component(own)]);
        if let Some(remembered) = remembered {
            let away = PutAway { name, remembered, about: only_which(subject) };
            let before = with(|own| own.put_away.borrow_mut().insert(place.to_owned(), away));
            goes(before.map(|before| Gone::Kept(Box::new(before))));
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
pub(super) fn not_asked(instances: &mut BTreeMap<String, Instance>) -> Vec<Gone> {
    instances.extract_if(.., |_, own| !own.is_asked).map(|(_, own)| Gone::Component(own)).collect()
}

/// What a view had and has no more.
pub(super) enum Gone {
    /// A component. What it does stops where it waits, and its memos keep nothing any more.
    Component(Instance),
    /// How one stood before it was drawn again. That one is still there.
    Drawing(Instance),
    /// Something else that an author's value is in.
    Kept(Box<dyn Any>),
}

/// These are gone: at once, or when the view that is being drawn is done.
pub(super) fn goes(gone: impl IntoIterator<Item = Gone>) {
    with(|own| own.gone.borrow_mut().extend(gone));
    if drawing().is_none() {
        let_go();
    }
}

/// Ends and drops what is gone. That may do something, so nothing is borrowed here and no view is being
/// drawn.
pub(super) fn let_go() {
    loop {
        let gone = with(|own| own.gone.take());
        if gone.is_empty() {
            return;
        }
        for own in gone {
            match own {
                Gone::Component(Instance { run, component, ends, .. }) => {
                    run.into_iter().for_each(cancel);
                    ends.end();
                    retire_memos(&*component.this());
                }
                Gone::Drawing(before) => drop(before),
                Gone::Kept(value) => drop(value),
            }
        }
    }
}

/// What can be done with a component that remembers something, for whoever has one with its type put
/// away.
#[derive(Clone, Copy)]
struct Remembers {
    begin_anew: fn(&mut dyn Any),
    retire_memos: fn(&dyn Any),
}

thread_local! {
    /// The components that have a [`State`](crate::State) or a [`Memo`](crate::Memo), by their types.
    /// **Bound**: one for each such type of the add-on.
    static REMEMBERS: RefCell<BTreeMap<TypeId, Remembers>> = const { RefCell::new(BTreeMap::new()) };
}

/// A `C` was made, which remembers something.
pub(crate) fn remembers<C: Made>() {
    let own = || Remembers {
        begin_anew: |this| {
            if let Some(this) = this.downcast_mut::<C>() {
                this.begin_anew();
            }
        },
        retire_memos: |this| {
            if let Some(this) = this.downcast_ref::<C>() {
                this.retire_memos();
            }
        },
    };
    REMEMBERS.with_borrow_mut(|all| {
        all.entry(TypeId::of::<C>()).or_insert_with(own);
    });
}

fn known(this: &dyn Any) -> Option<Remembers> {
    REMEMBERS.with_borrow(|all| all.get(&this.type_id()).copied())
}

/// `this` opens in a place of its own: what it remembers is not what the one it was copied from does.
pub(crate) fn begin_anew(this: &mut dyn Any) {
    if let Some(own) = known(this) {
        (own.begin_anew)(this);
    }
}

/// `this` is gone, so its memos keep nothing any more. What is in one can hold the views `this` made, and
/// with them `this` itself, which would then stay for good.
pub(super) fn retire_memos(this: &dyn Any) {
    if let Some(own) = known(this) {
        (own.retire_memos)(this);
    }
}

/// `NoteRow` of `coach::notes::NoteRow<T>`.
fn short_name<C>() -> &'static str {
    let name = std::any::type_name::<C>();
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name)
}
