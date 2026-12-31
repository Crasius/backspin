//! What turns under every add-on: takes a message, runs what it means, draws again what read a
//! changed value, and hands back everything that came of it.
//!
//! An add-on is one thread, and everything its author calls finds the [`Runtime`] that is current
//! there. In the module that is always the same one. A test can have several add-ons: each has a
//! runtime of its own, which is current while that add-on works ([`enter`]).

mod ask;
mod components;
mod held;
mod notes;
mod owners;
mod points;
pub(crate) mod program;
mod reads;
mod subject;
mod tasks;
#[cfg(test)]
mod tests;
mod views;
mod words;

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::{Arc, PoisonError};

use backspin_contract::clip::{Clip, Span};
use backspin_contract::message::{Changed, FromAddon, Level, Ticket, ToAddon, ViewId};
use backspin_contract::op::{Answer, Fault, FaultKind, Op, Question};
use backspin_contract::place::{Content, Stands, Subject};
use backspin_contract::{Blob, CONTRACT, name_of, try_encode};
use serde::Serialize;

use crate::action::{Handler, Task};
use crate::error::{Error, Result};
use crate::event::{Event, MenuAsked, SettingsChanged};
use crate::interface::Asked;
use crate::sheet::OpenSheet;
use crate::view::Draft;
use crate::words::Learned;
pub use ask::Ask;
pub(crate) use ask::{call, work, work_only};
pub(crate) use components::{
    Described, Standing, Step, appear, begin_anew, go_to_row, in_step, leave_row, name_here,
    remembers, scoped, stand, stood,
};
pub(crate) use held::{
    List, close_sheet, injected, keep_instance, live, local, only_reads, open_sheet,
};
pub(crate) use notes::{log, misused, misused_outside, out_of_place, say_once, warn_once};
pub(crate) use owners::{Owned, Owners, ends_with_owner, home, nearest, owned, owners};
pub(crate) use points::gifts;
#[cfg(test)]
use reads::readers;
pub(crate) use reads::{Source, changed, reads};
pub(crate) use subject::is_about_the_same;
use tasks::is_at_work;
use tasks::{Awake, Job, Waiting, done, poll, progress};
pub(crate) use tasks::{cancel, spawn, watch};
use views::{Live, act, draw, hide, show};
#[cfg(test)]
use views::{longest_name, ranges};
pub(crate) use views::{redraw_lines, stands_beside};
pub(crate) use words::words;

/// Draws a place for its subject; the handlers of what it drew go into the list.
pub(crate) type Draw = Rc<dyn Fn(&Subject, &mut Vec<Handler>) -> Content>;

/// The add-on with its type put away.
pub(crate) trait Program {
    fn setup(&self) -> backspin_contract::package::Setup;
    /// Its method as the author wrote it, `Glow::details`; empty for a closure.
    fn method(&self, contribution: &str) -> Option<String>;
    /// The area it stands around or instead of, and which of the two.
    fn area(&self, contribution: &str) -> Option<(String, Stands)>;
    /// The point it gives to, by its name.
    fn gives_to(&self, contribution: &str) -> Option<String>;
    /// Whether `setup` opens the region of this full name.
    fn opens(&self, region: &str) -> bool;
    /// Whether `setup` says it needs the add-on `id` or goes well with it.
    fn names(&self, id: &str) -> bool;
    fn draw(&self, contribution: &str) -> Option<Draw>;
    /// Whether these are entries of a clip's menu that depend on the clip.
    fn is_menu(&self, contribution: &str) -> bool;
    fn run(&self, contribution: &str, subject: Subject) -> Option<Task>;
    /// What happens when no view of it is left.
    fn closes(&self, contribution: &str) -> Option<Handler>;
    fn event(&self, topic: &str, data: &Blob) -> Vec<Task>;
    fn call(&self, asked: Asked) -> Option<Calling>;
}

/// A call of another add-on that is being answered.
pub(crate) type Calling = Pin<Box<dyn Future<Output = Result<Blob>>>>;

/// Where an answer to a [`Question`] comes from: the host, or a test.
pub(crate) type Host = Rc<dyn Fn(Question) -> Answer>;

thread_local! {
    static CURRENT: RefCell<Rc<Runtime>> = RefCell::default();
}

/// The language the user reads.
#[derive(Clone, Copy, Default)]
enum InUse {
    #[default]
    Unasked,
    /// `None` is English, which every message brings along.
    Is(Option<&'static Learned>),
}

#[derive(Default)]
pub(crate) struct Runtime {
    /// The add-on's id.
    id: RefCell<String>,
    host: RefCell<Option<Host>>,
    program: RefCell<Option<Rc<dyn Program>>>,
    out: RefCell<Vec<FromAddon>>,
    /// What `out` has the host keep, by name: whoever reads it in this turn gets it from here.
    unsent: RefCell<BTreeMap<String, Blob>>,
    tickets: Cell<u64>,
    waiting: RefCell<BTreeMap<Ticket, Rc<RefCell<Waiting>>>>,
    /// What was asked for without waiting, until it is done: its failure is said all the same.
    ordered: RefCell<BTreeMap<Ticket, String>>,
    tasks: RefCell<BTreeMap<u64, Job>>,
    /// The task that runs right now.
    polling: Cell<Option<u64>>,
    /// What runs right now, by the name of the contribution or the sheet it belongs to.
    at_work: RefCell<String>,
    /// The time in a clip that came with what is handled right now.
    time: Cell<Option<Span>>,
    /// The task behind a line of the activity list, which the user can stop there.
    watched: RefCell<BTreeMap<Ticket, u64>>,
    awake: Arc<Awake>,
    views: RefCell<BTreeMap<ViewId, Live>>,
    /// Clips that came ahead of the view they are for.
    ahead: RefCell<BTreeMap<ViewId, Vec<Clip>>>,
    drawing: Cell<Option<ViewId>>,
    /// The values in the app that the view being drawn has named, and the room its names stand in.
    lives: RefCell<Vec<Rc<RefCell<Draft>>>>,
    names: RefCell<components::Names>,
    /// What went while a view is being drawn, until that is done.
    gone: RefCell<Vec<components::Gone>>,
    /// The component a place shows, by the place's name, while it is not open.
    put_away: RefCell<BTreeMap<String, components::PutAway>>,
    /// Whose handler runs or whose view is drawn, besides the add-on itself.
    owners: RefCell<Option<Owners>>,
    stale: RefCell<BTreeSet<ViewId>>,
    reads: RefCell<reads::Reads>,
    readings: RefCell<Vec<points::Reading>>,
    words: Cell<InUse>,
    /// Every language it was asked in, so a switch back finds the same one.
    learned: RefCell<Vec<&'static Learned>>,
    instances: RefCell<BTreeMap<TypeId, Rc<dyn Any>>>,
    sheets: RefCell<BTreeMap<String, Rc<OpenSheet>>>,
    /// What was warned of, so a wall of clips says it once; at most `MOST_WARNED`.
    warned: RefCell<BTreeSet<String>>,
    /// What was worked out and still holds, by the name it read things under.
    memos: RefCell<BTreeMap<ViewId, Weak<dyn Forgets>>>,
}

/// Something that was worked out of values and is worked out again when one of them changes.
pub(crate) trait Forgets {
    fn forget(&self);
}

fn with<R>(use_it: impl FnOnce(&Runtime) -> R) -> R {
    let own = CURRENT.with_borrow(Rc::clone);
    use_it(&own)
}

/// Makes a runtime the current one until the guard is dropped.
pub(crate) fn enter(own: &Rc<Runtime>) -> Entered {
    Entered(CURRENT.replace(Rc::clone(own)))
}

/// The current runtime, for what outlives a call into the add-on.
pub(crate) fn current() -> Weak<Runtime> {
    CURRENT.with_borrow(Rc::downgrade)
}

/// See [`enter`]; it holds the runtime that was current before.
#[must_use = "the runtime is left when it is dropped"]
pub(crate) struct Entered(Rc<Runtime>);

impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.replace(Rc::clone(&self.0));
    }
}

/// Makes a new runtime the current one from here on.
pub(crate) fn fresh() -> Rc<Runtime> {
    let own = Rc::new(Runtime::default());
    CURRENT.replace(Rc::clone(&own));
    own
}

/// Who the current runtime works for and who answers it.
pub(crate) fn begin(id: &str, host: Host) {
    with(|own| {
        id.clone_into(&mut own.id.borrow_mut());
        own.host.replace(Some(host));
    });
}

/// The add-on is ready to take messages.
pub(crate) fn work_for(program: Rc<dyn Program>) {
    with(|own| own.program.replace(Some(program)));
}

/// Drops everything the add-on holds, while its runtime is still there to be told.
pub(crate) fn end() {
    with(|own| {
        own.tasks.take();
        own.sheets.take();
        own.views.take();
        own.readings.take();
        own.program.take();
        own.instances.take();
    });
}

pub(crate) fn id() -> String {
    with(|own| own.id.borrow().clone())
}

/// Takes a message and everything it leads to.
pub(crate) fn handle(message: ToAddon) -> Vec<FromAddon> {
    let Some(program) = with(|own| own.program.borrow().clone()) else { return Vec::new() };
    match message {
        ToAddon::Setup => {
            say(FromAddon::Setup { contract: CONTRACT, setup: Box::new(program.setup()) });
        }
        ToAddon::Ahead { view, clips } => with(|own| {
            own.ahead.borrow_mut().entry(view).or_default().extend(clips);
        }),
        ToAddon::Show { view, contribution, mut subject } => {
            if let Some(ahead) = with(|own| own.ahead.borrow_mut().remove(&view)) {
                subject::join(ahead, &mut subject);
            }
            let is_menu = program.is_menu(&contribution);
            show(&program, view, contribution, subject);
            if is_menu {
                tell_own(&program, MenuAsked);
            }
        }
        ToAddon::Update { view, clips, gone } => with(|own| {
            if let Some(live) = own.views.borrow_mut().get_mut(&view) {
                subject::update(Rc::make_mut(&mut live.subject), clips, &gone);
                own.stale.borrow_mut().insert(view);
            }
        }),
        ToAddon::Hide(view) => hide(&program, view),
        ToAddon::Act { view, revision, action, value } => act(view, revision, action, value),
        ToAddon::Run { contribution, subject } => {
            let task = program.run(&contribution, subject);
            spawn(contribution, task);
        }
        ToAddon::Done { ticket, result } => done(ticket, result),
        ToAddon::Progress { ticket, data } => progress(ticket, data),
        ToAddon::Event { topic, data } => {
            for task in program.event(&topic, &data) {
                spawn(topic.as_str(), Some(task));
            }
        }
        ToAddon::Call { call, interface, method, args, shape } => {
            serve(&program, call, Asked { interface, method, args, shape });
        }
        ToAddon::Changed(changed) => {
            outside_changed(&changed);
            if changed == Changed::Settings {
                tell_own(&program, SettingsChanged);
            }
        }
        ToAddon::Newer => passed_over("a message"),
    }
    end_turn()
}

/// Does what is left to do in this turn; what came of it goes to the host.
fn end_turn() -> Vec<FromAddon> {
    settle();
    with(|own| {
        own.unsent.take();
        own.out.take()
    })
}

/// Says that the app, which is newer than this add-on, spoke of something the add-on cannot know.
fn passed_over(what: &str) {
    let text = "of a newer Backspin was passed over: build the add-on again to know it";
    say_once(Level::Info, what, text);
}

/// Tells the add-on something of its own.
pub(crate) fn tell_own<E: Event>(program: &Rc<dyn Program>, event: E) {
    for task in program.event(E::TOPIC, &event.write()) {
        spawn(E::TOPIC, Some(task));
    }
}

/// Runs `work` as a part of the contribution or the sheet `name`.
pub(crate) fn working_at<R>(name: &str, work: impl FnOnce() -> R) -> R {
    let before = with(|own| own.at_work.replace(name.to_owned()));
    let result = work();
    with(|own| own.at_work.replace(before));
    result
}

/// Runs `work` for something that brought `time` with it.
pub(crate) fn with_time<R>(time: Option<Span>, work: impl FnOnce() -> R) -> R {
    let before = with(|own| own.time.replace(time));
    let result = work();
    with(|own| own.time.set(before));
    result
}

/// The time that came with what is handled right now, as the user saw it.
pub(crate) fn time_sent() -> Option<Span> {
    with(|own| own.time.get())
}

/// What is at work right now, by the name of its contribution or its sheet.
pub(crate) fn at_work() -> String {
    with(|own| own.at_work.borrow().clone())
}

/// Draws what is stale and runs what is awake until nothing is left to do.
fn settle() {
    loop {
        let task =
            with(|own| own.awake.0.lock().unwrap_or_else(PoisonError::into_inner).pop_first());
        if let Some(task) = task {
            poll(task);
            continue;
        }
        let Some(view) = with(|own| own.stale.borrow_mut().pop_first()) else { break };
        draw(view);
    }
}

/// Says that something did not work, to the user in a line and to the log in full.
pub(crate) fn failed(what: impl Into<String>, error: &Error) {
    // What the user declined is no failure.
    if error.kind() != Some(FaultKind::Declined) {
        let (text, detail) = (error.text().to_owned(), error.detail());
        say(FromAddon::Failed { what: what.into(), text, detail });
    }
}

fn serve(program: &Rc<dyn Program>, call: u64, asked: Asked) {
    let (interface, method) = (asked.interface.clone(), asked.method.clone());
    let Some(calling) = program.call(asked) else {
        let text = format!("`{interface}` has no `{method}` here");
        let fault = Fault { kind: FaultKind::Missing, text };
        return say(FromAddon::Returned { call, result: Err(fault) });
    };
    let work = Box::pin(async move {
        let result = calling.await.map_err(Error::fault);
        say(FromAddon::Returned { call, result });
        Ok(())
    });
    spawn(format!("{interface}.{method}"), Some(work));
}

fn outside_changed(changed: &Changed) {
    if let Changed::Clips(clips) = changed {
        crate::input::forget();
        crate::services::every::changed(clips);
    }
    if *changed == Changed::Language {
        with(|own| own.words.set(InUse::Unasked));
    }
    let source = match changed {
        Changed::Clips(_) => Source::Clips,
        Changed::Settings => Source::Settings,
        Changed::Running => Source::Running,
        Changed::Language => Source::Words,
        Changed::Storage => Source::Storage,
        Changed::Day => Source::Day,
        Changed::Guests => Source::Guests,
        Changed::Addons => Source::Addons,
        // Only this add-on writes what it saved, and it tells its readers itself.
        Changed::Saved(_) => return,
        Changed::Newer => return passed_over("a change"),
    };
    reads::changed(&source);
}

/// The view that is being drawn right now.
pub(crate) fn drawing() -> Option<ViewId> {
    with(|own| own.drawing.get())
}

/// Has these views drawn again. What was worked out is forgotten, and its readers go on.
pub(crate) fn redraw(views: impl IntoIterator<Item = ViewId>) {
    let drawing = drawing();
    for view in views {
        let memo = with(|own| own.memos.borrow_mut().remove(&view));
        if let Some(memo) = memo {
            reads::forget(view);
            if let Some(memo) = memo.upgrade() {
                memo.forget();
            }
        } else if Some(view) != drawing {
            with(|own| own.stale.borrow_mut().insert(view));
        }
    }
}

/// Runs `work`, whose reads count as those of `memo` under the name `id`; a new one without.
pub(crate) fn work_out<T>(
    id: Option<ViewId>,
    memo: Weak<dyn Forgets>,
    work: impl FnOnce() -> T,
) -> (ViewId, T) {
    // The app counts its views from the other end.
    let id = id.unwrap_or_else(|| ViewId(u64::MAX - next()));
    let before = with(|own| {
        own.memos.borrow_mut().insert(id, memo);
        own.drawing.replace(Some(id))
    });
    let read_before = reads::begin();
    let result = components::by_nobody(work);
    reads::end(id, read_before);
    with(|own| own.drawing.set(before));
    (id, result)
}

/// Adds a message to what comes back from this turn.
pub(crate) fn say(message: FromAddon) {
    with(|own| own.out.borrow_mut().push(message));
}

/// What was worked out under the name `id` is gone.
pub(crate) fn forget_memo(id: ViewId) {
    // It can go with its thread, when there is no runtime any more.
    let _gone = CURRENT.try_with(|own| {
        if let Ok(own) = own.try_borrow() {
            own.memos.borrow_mut().remove(&id);
            own.reads.borrow_mut().forget(id);
        }
    });
}

/// Asks for a fact; a view that asks is drawn again when the fact changes.
pub(crate) fn ask(question: Question) -> Answer {
    let source = match &question {
        Question::Clip(_) | Question::Clips(_) | Question::OnWall { .. } | Question::Described => {
            Some(Source::Clips)
        }
        Question::Settings { .. } | Question::HasSecret(_) => Some(Source::Settings),
        Question::Running => Some(Source::Running),
        Question::Words => Some(Source::Words),
        Question::Storage => Some(Source::Storage),
        Question::Now => Some(Source::Day),
        Question::Guests(_) => Some(Source::Guests),
        Question::Has(_) => Some(Source::Addons),
        // What was recorded changes only with its clip, and the view is about that.
        Question::Offset(_)
        | Question::Saved(_)
        | Question::Plays { .. }
        | Question::AboutInput(_)
        | Question::Input { .. } => None,
    };
    if let Some(source) = source {
        reads(source);
    }
    if let Question::Saved(name) = &question
        && let Some(value) = with(|own| own.unsent.borrow().get(name).cloned())
    {
        return Answer::Saved(Some(value).filter(|value| !value.0.is_empty()));
    }
    let host = with(|own| own.host.borrow().clone());
    match host {
        Some(host) => host(question),
        None => question.unanswered(),
    }
}

/// Goes on with what was started from outside a message: a test.
pub(crate) fn go_on() -> Vec<FromAddon> {
    end_turn()
}

/// The area the view that is being drawn stands around or instead of.
pub(crate) fn stands_in() -> Option<String> {
    area().map(|(area, _)| area)
}

/// The one it stands instead of.
pub(crate) fn replaces() -> Option<String> {
    area().filter(|(_, stands)| *stands == Stands::Instead).map(|(area, _)| area)
}

fn area() -> Option<(String, Stands)> {
    with(|own| own.views.borrow().get(&own.drawing.get()?)?.area.clone())
}

/// Whether the add-on opens the region of this full name to others.
pub(crate) fn opens(region: &str) -> bool {
    with(|own| own.program.borrow().as_ref().is_some_and(|own| own.opens(region)))
}

/// Whether the add-on says it needs the add-on `id` or goes well with it.
pub(crate) fn names(id: &str) -> bool {
    with(|own| own.program.borrow().as_ref().is_some_and(|own| own.names(id)))
}

/// A number no other ticket, task or sheet of this add-on has.
pub(crate) fn next() -> u64 {
    with(|own| {
        own.tickets.set(own.tickets.get() + 1);
        own.tickets.get()
    })
}

/// `value` as bytes to keep or to send. When its type refuses that, the failure is said and
/// nothing goes out, so an empty value never stands for one that could not be written.
pub(crate) fn written<T: Serialize + ?Sized>(what: &str, value: &T) -> Option<Blob> {
    match try_encode(value) {
        Ok(bytes) => Some(Blob(bytes)),
        Err(error) => {
            failed(what, &Error::from(error).context(format!("`{what}` could not be saved")));
            None
        }
    }
}

/// Has the app do something nobody waits for.
pub(crate) fn order(op: Op) {
    if !is_refused(&op) {
        order_even_now(op);
    }
}

/// Has the app keep a value of the add-on; an empty one takes it away.
pub(crate) fn save(name: String, value: Blob) {
    with(|own| own.unsent.borrow_mut().insert(name.clone(), value.clone()));
    order_even_now(Op::Save { name, value });
}

/// [`order`] of the SDK itself, also while a view is being drawn.
pub(crate) fn order_even_now(op: Op) {
    let ticket = Ticket(next());
    with(|own| own.ordered.borrow_mut().insert(ticket, name_of(&op)));
    say(FromAddon::Do { ticket, op });
}

fn is_refused(op: &Op) -> bool {
    drawing().is_some() && only_reads(&format!("asked for `{}`", name_of(op)))
}
