//! What turns under every add-on: takes a message, runs what it means, draws again what read a
//! changed value, and hands back everything that came of it.
//!
//! An add-on is one thread, and everything its author calls finds the [`Runtime`] that is current
//! there. In the module that is always the same one. A test can have several add-ons: each has a
//! runtime of its own, which is current while that add-on works ([`enter`]).

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};

use backspin_contract::answer::{self, Kind};
use backspin_contract::clip::Clip;
use backspin_contract::message::{Changed, FromAddon, Level, Ticket, ToAddon, ViewId};
use backspin_contract::op::{Answer, Fault, FaultKind, Op, Question, Words};
use backspin_contract::place::{Content, Subject};
use backspin_contract::view::Value;
use backspin_contract::{Blob, encode, name_of, try_encode};
use serde::Serialize;

use crate::action::{Handler, Task};
use crate::error::{Error, Result};
use crate::event::{Event, SettingsChanged};
use crate::interface::Asked;
use crate::jobs::Progress;
use crate::sheet::OpenSheet;
use crate::subject;
use crate::words::Learned;

/// Draws a place for its subject; the handlers of what it drew go into the list.
pub(crate) type Draw = Rc<dyn Fn(&Subject, &mut Vec<Handler>) -> Content>;

/// The add-on with its type put away.
pub(crate) trait Program {
    fn setup(&self) -> backspin_contract::package::Setup;
    fn owner(&self) -> Rc<dyn Any>;
    /// Its method as the author wrote it, `Glow::details`; empty for a closure.
    fn method(&self, contribution: &str) -> Option<String>;
    fn draw(&self, contribution: &str) -> Option<Draw>;
    fn run(&self, contribution: &str, subject: Subject) -> Option<Task>;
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
    /// The task behind a line of the activity list, which the user can stop there.
    watched: RefCell<BTreeMap<Ticket, u64>>,
    awake: Arc<Awake>,
    views: RefCell<BTreeMap<ViewId, Live>>,
    /// Clips that came ahead of the view they are for.
    ahead: RefCell<BTreeMap<ViewId, Vec<Clip>>>,
    drawing: Cell<Option<ViewId>>,
    stale: RefCell<BTreeSet<ViewId>>,
    readers: RefCell<BTreeMap<Outside, BTreeSet<ViewId>>>,
    words: Cell<InUse>,
    /// Every language it was asked in, so a switch back finds the same one.
    learned: RefCell<Vec<&'static Learned>>,
    /// The view that is known to read words, so that its next word says nothing new.
    reads_words: Cell<Option<ViewId>>,
    instances: RefCell<BTreeMap<TypeId, Rc<dyn Any>>>,
    sheets: RefCell<BTreeMap<String, Rc<OpenSheet>>>,
    /// What was warned of, so a wall of clips says it once; at most [`MOST_WARNED`].
    warned: RefCell<BTreeSet<String>>,
}

/// Something outside the add-on that a view can read.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Outside {
    Clips,
    Settings,
    Running,
    Words,
    Storage,
}

/// A view on the screen.
struct Live {
    /// Which contribution.
    name: String,
    /// The method that draws it, for a message to the author; empty where there is none.
    method: String,
    draw: Draw,
    owner: Rc<dyn Any>,
    subject: Rc<Subject>,
    revision: u64,
    /// The handlers of the last two answers: a click may still be about the one before.
    handlers: [(u64, Vec<Handler>); 2],
    /// What was sent last, so an unchanged view is not sent again.
    last: Vec<u8>,
    /// The rows a list was asked for, by its key.
    rows: BTreeMap<String, (u32, u32)>,
}

/// A task with what the user started it by, for the words of its error.
struct Job {
    what: String,
    work: Pin<Box<dyn Future<Output = Result>>>,
}

#[derive(Default)]
struct Waiting {
    result: Option<std::result::Result<Blob, Fault>>,
    progress: VecDeque<Blob>,
    waker: Option<Waker>,
}

/// The tasks that can go on. A waker must be `Send`, although nothing here leaves the thread.
#[derive(Default)]
struct Awake(Mutex<BTreeSet<u64>>);

struct Wakes(u64, Arc<Awake>);

impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.1.0.lock().unwrap_or_else(PoisonError::into_inner).insert(self.0);
    }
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
        ToAddon::Setup => say(FromAddon::Setup(Box::new(program.setup()))),
        ToAddon::Ahead { view, clips } => with(|own| {
            own.ahead.borrow_mut().entry(view).or_default().extend(clips);
        }),
        ToAddon::Show { view, contribution, mut subject } => {
            if let Some(ahead) = with(|own| own.ahead.borrow_mut().remove(&view)) {
                subject::join(ahead, &mut subject);
            }
            show(&program, view, contribution, subject);
        }
        ToAddon::Update { view, clips, gone } => with(|own| {
            if let Some(live) = own.views.borrow_mut().get_mut(&view) {
                subject::update(Rc::make_mut(&mut live.subject), clips, &gone);
                own.stale.borrow_mut().insert(view);
            }
        }),
        ToAddon::Hide(view) => with(|own| {
            own.views.borrow_mut().remove(&view);
            own.ahead.borrow_mut().remove(&view);
        }),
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

fn show(program: &Rc<dyn Program>, view: ViewId, contribution: String, subject: Subject) {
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
    let live = Live {
        method: program.method(&contribution).unwrap_or_default(),
        name: contribution,
        draw,
        owner,
        subject: Rc::new(subject),
        revision: 0,
        handlers: Default::default(),
        last: Vec::new(),
        rows: BTreeMap::new(),
    };
    with(|own| {
        // The same view with another subject goes on counting, so an old click cannot hit it.
        let mut views = own.views.borrow_mut();
        let revision = views.get(&view).map_or(0, |live| live.revision);
        let rows = views.remove(&view).map(|live| live.rows).unwrap_or_default();
        views.insert(view, Live { revision, rows, ..live });
        own.stale.borrow_mut().insert(view);
    });
}

fn act(view: ViewId, revision: u64, action: u32, value: Value) {
    let found = with(|own| {
        let views = own.views.borrow();
        let live = views.get(&view)?;
        let (_, handlers) = live.handlers.iter().find(|(own, _)| *own == revision)?;
        let handler = Rc::clone(handlers.get(action as usize)?);
        Some((handler, Rc::clone(&live.owner), live.name.clone()))
    });
    // A click on something that was drawn over twice since: what it meant is gone.
    let Some((handler, owner, name)) = found else { return };
    let task = working_at(&name, || handler(&owner, value));
    spawn(name, task);
}

/// Runs `work` as a part of the contribution or the sheet `name`.
fn working_at<R>(name: &str, work: impl FnOnce() -> R) -> R {
    let before = with(|own| own.at_work.replace(name.to_owned()));
    let result = work();
    with(|own| own.at_work.replace(before));
    result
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

fn poll(id: u64) {
    let Some(mut job) = with(|own| own.tasks.borrow_mut().remove(&id)) else { return };
    let waker = Waker::from(Arc::new(Wakes(id, with(|own| Arc::clone(&own.awake)))));
    with(|own| own.polling.set(Some(id)));
    let polled = working_at(&job.what, || job.work.as_mut().poll(&mut Context::from_waker(&waker)));
    with(|own| own.polling.set(None));
    match polled {
        Poll::Pending => with(|own| {
            own.tasks.borrow_mut().insert(id, job);
        }),
        Poll::Ready(Ok(())) => {}
        Poll::Ready(Err(error)) => failed(job.what, &error),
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

/// Runs a task to its first wait, and on from there when it is woken.
pub(crate) fn spawn(what: impl Into<String>, task: Option<Task>) -> Option<u64> {
    let work = task?;
    let id = next();
    with(|own| {
        own.tasks.borrow_mut().insert(id, Job { what: what.into(), work });
        own.awake.0.lock().unwrap_or_else(PoisonError::into_inner).insert(id);
    });
    Some(id)
}

/// Ends a task where it waits; what it holds is dropped.
pub(crate) fn cancel(id: u64) {
    let job = with(|own| own.tasks.borrow_mut().remove(&id));
    drop(job);
}

fn draw(view: ViewId) {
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
    let content = draw(&subject, &mut handlers);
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
        live.handlers.swap(0, 1);
        live.handlers[0] = (live.revision, handlers);
        let revision = live.revision;
        own.out.borrow_mut().push(FromAddon::Shown { view, revision, content });
    });
}

/// The task that runs right now ends when the user stops the job `ticket`.
pub(crate) fn watch(ticket: Ticket) {
    with(|own| {
        if let Some(task) = own.polling.get() {
            own.watched.borrow_mut().insert(ticket, task);
        }
    });
}

fn done(ticket: Ticket, result: std::result::Result<Blob, Fault>) {
    let task = with(|own| own.watched.borrow_mut().remove(&ticket));
    let is_stopped = matches!(&result, Err(fault) if fault.kind == FaultKind::Declined);
    ended(ticket, result);
    if let Some(task) = task.filter(|_| is_stopped) {
        cancel(task);
    }
}

fn ended(ticket: Ticket, result: std::result::Result<Blob, Fault>) {
    let Some(waiting) = with(|own| own.waiting.borrow().get(&ticket).cloned()) else {
        let what = with(|own| own.ordered.borrow_mut().remove(&ticket));
        if let (Some(what), Err(fault)) = (what, result) {
            failed(what, &Error::from(fault));
        }
        return;
    };
    let mut waiting = waiting.borrow_mut();
    waiting.result = Some(result);
    if let Some(waker) = waiting.waker.take() {
        waker.wake();
    }
}

fn progress(ticket: Ticket, data: Blob) {
    let Some(waiting) = with(|own| own.waiting.borrow().get(&ticket).cloned()) else { return };
    let mut waiting = waiting.borrow_mut();
    waiting.progress.push_back(data);
    if let Some(waker) = waiting.waker.take() {
        waker.wake();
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
    if matches!(changed, Changed::Clips(_)) {
        crate::input::forget();
    }
    if *changed == Changed::Language {
        with(|own| {
            own.words.set(InUse::Unasked);
            own.reads_words.set(None);
        });
    }
    let outside = match changed {
        Changed::Clips(_) => Outside::Clips,
        Changed::Settings => Outside::Settings,
        Changed::Running => Outside::Running,
        Changed::Language => Outside::Words,
        Changed::Storage => Outside::Storage,
        // Only this add-on writes what it saved, and it tells its readers itself.
        Changed::Saved(_) => return,
        Changed::Newer => return passed_over("a change"),
    };
    let readers = with(|own| own.readers.borrow_mut().remove(&outside)).unwrap_or_default();
    redraw(readers);
}

/// The view that is being drawn right now.
pub(crate) fn drawing() -> Option<ViewId> {
    with(|own| own.drawing.get())
}

/// Has these views drawn again.
pub(crate) fn redraw(views: impl IntoIterator<Item = ViewId>) {
    let drawing = drawing();
    with(|own| {
        own.stale.borrow_mut().extend(views.into_iter().filter(|view| Some(*view) != drawing));
    });
}

/// Adds a message to what comes back from this turn.
pub(crate) fn say(message: FromAddon) {
    with(|own| own.out.borrow_mut().push(message));
}

/// Asks for a fact; a view that asks is drawn again when the fact changes.
pub(crate) fn ask(question: Question) -> Answer {
    let outside = match &question {
        Question::Clip(_) | Question::Clips(_) => Some(Outside::Clips),
        Question::Settings { .. } | Question::HasSecret(_) => Some(Outside::Settings),
        Question::Running => Some(Outside::Running),
        Question::Words => Some(Outside::Words),
        Question::Storage => Some(Outside::Storage),
        // What was recorded changes only with its clip, and the view is about that.
        Question::Now
        | Question::Offset(_)
        | Question::Saved(_)
        | Question::AboutInput(_)
        | Question::Input { .. } => None,
    };
    if let (Some(view), Some(outside)) = (drawing(), outside) {
        with(|own| own.readers.borrow_mut().entry(outside).or_default().insert(view));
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

/// The words of the user's language, or `None` in English; a view that says one is drawn again
/// when the language changes.
pub(crate) fn words() -> Option<&'static Learned> {
    with(|own| {
        if let Some(view) = own.drawing.get()
            && own.reads_words.replace(Some(view)) != Some(view)
        {
            own.readers.borrow_mut().entry(Outside::Words).or_default().insert(view);
        }
    });
    if let InUse::Is(words) = with(|own| own.words.get()) {
        return words;
    }
    let words = match ask(Question::Words) {
        Answer::Words(Some(words)) => Some(learned(*words)),
        _ => None,
    };
    with(|own| own.words.set(InUse::Is(words)));
    words
}

fn learned(words: Words) -> &'static Learned {
    with(|own| {
        let mut learned = own.learned.borrow_mut();
        let same = learned.iter().find(|own| own.words.language == words.language);
        same.copied().unwrap_or_else(|| {
            let new: &'static Learned = Box::leak(Box::new(Learned::new(words)));
            learned.push(new);
            new
        })
    })
}

/// Goes on with what was started from outside a message: a test.
pub(crate) fn go_on() -> Vec<FromAddon> {
    end_turn()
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

/// Whether a view is being drawn, which may only read; then `what` it did instead is said to the
/// developer and must not happen.
pub(crate) fn only_reads(what: &str) -> bool {
    let Some(view) = drawing() else { return false };
    let name = with(|own| {
        let views = own.views.borrow();
        let live = views.get(&view)?;
        Some(if live.method.is_empty() { &live.name } else { &live.method }.clone())
    });
    let name = name.unwrap_or_default();
    log(
        Level::Error,
        format!("`{name}` {what} while it was being drawn. A view only reads: do it in a handler."),
    );
    true
}

/// The rows a list is asked for; the first ones until the app said.
pub(crate) fn rows_of(key: &str) -> (u32, u32) {
    const FIRST: (u32, u32) = (0, 40);
    let Some(view) = drawing() else { return FIRST };
    with(|own| own.views.borrow().get(&view)?.rows.get(key).copied()).unwrap_or(FIRST)
}

/// A handler that takes the rows the app wants of the list `key`.
pub(crate) fn rows_handler(key: String) -> Handler {
    let view = drawing();
    Rc::new(move |_, value| {
        if let (Some(view), Value::Range { first, count }) = (view, value) {
            with(|own| {
                if let Some(live) = own.views.borrow_mut().get_mut(&view) {
                    live.rows.insert(key.clone(), (first, count));
                }
            });
            redraw([view]);
        }
        None
    })
}

/// The add-on's one instance of `T`, if it was made.
pub(crate) fn injected<T: 'static>() -> Option<Rc<T>> {
    let own = with(|own| own.instances.borrow().get(&TypeId::of::<T>()).cloned())?;
    own.downcast().ok()
}

pub(crate) fn keep_instance<T: 'static>(instance: Rc<T>) {
    with(|own| own.instances.borrow_mut().insert(TypeId::of::<T>(), instance));
}

pub(crate) fn open_sheet(id: String, sheet: Rc<OpenSheet>) {
    with(|own| own.sheets.borrow_mut().insert(id, sheet));
}

pub(crate) fn close_sheet(id: &str) {
    let sheet = with(|own| own.sheets.borrow_mut().remove(id));
    drop(sheet);
}

/// An operation the app works on. Awaiting it gives its result, dropping it cancels it.
pub struct Ask<R> {
    ticket: Ticket,
    /// Whose ticket it is: another add-on can be the current one when this is dropped, and the
    /// runtime can be gone.
    runtime: Weak<Runtime>,
    waiting: Rc<RefCell<Waiting>>,
    read: Read<R>,
}

/// What makes a result of its bytes.
type Read<R> = Box<dyn Fn(Blob) -> Result<R>>;

impl<R> Ask<R> {
    /// The next word on how it goes, before its result.
    pub(crate) async fn progress<P>(&mut self, kind: Kind<P>) -> Option<P> {
        let blob = std::future::poll_fn(|cx| {
            let mut waiting = self.waiting.borrow_mut();
            if let Some(data) = waiting.progress.pop_front() {
                return Poll::Ready(Some(data));
            }
            if waiting.result.is_some() {
                return Poll::Ready(None);
            }
            waiting.waker = Some(cx.waker().clone());
            Poll::Pending
        });
        kind.read(&blob.await?).ok()
    }

    /// Waits for the result and shows how far it is until then.
    pub(crate) async fn with_progress(mut self, shown: Option<Progress>) -> Result<R> {
        if let Some(shown) = shown {
            while let Some(part) = self.progress(answer::PART).await {
                shown.part(part);
            }
        }
        self.await
    }

    pub(crate) fn ticket(&self) -> Ticket {
        self.ticket
    }
}

impl<R> Future for Ask<R> {
    type Output = Result<R>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut waiting = self.waiting.borrow_mut();
        let Some(result) = waiting.result.take() else {
            waiting.waker = Some(cx.waker().clone());
            return Poll::Pending;
        };
        // Dropping it now cancels nothing.
        waiting.result = Some(Ok(Blob::default()));
        Poll::Ready(result.map_err(Error::from).and_then(|blob| (self.read)(blob)))
    }
}

impl<R> Drop for Ask<R> {
    fn drop(&mut self) {
        let Some(own) = self.runtime.upgrade() else { return };
        own.waiting.borrow_mut().remove(&self.ticket);
        own.watched.borrow_mut().remove(&self.ticket);
        if self.waiting.borrow().result.is_none() {
            own.out.borrow_mut().push(FromAddon::Cancel(self.ticket));
        }
    }
}

/// Has the app do something and waits for what it answers.
pub(crate) fn work<R: 'static>(op: Op, kind: Kind<R>) -> Ask<R> {
    start(op, Box::new(move |blob| Ok(kind.read(&blob)?)))
}

/// Calls another add-on. What comes back is still its bytes.
pub(crate) fn call(op: Op) -> Ask<Blob> {
    start(op, Box::new(Ok))
}

/// [`work`] whose end says nothing.
pub(crate) fn work_only(op: Op) -> Ask<()> {
    start(op, Box::new(|_| Ok(())))
}

fn start<R>(op: Op, read: Read<R>) -> Ask<R> {
    let runtime = current();
    let ticket = Ticket(next());
    let waiting = Rc::new(RefCell::new(Waiting::default()));
    if is_refused(&op) {
        let text = "A view cannot start work".to_owned();
        waiting.borrow_mut().result = Some(Err(Fault { kind: FaultKind::NotAllowed, text }));
        return Ask { ticket, runtime, waiting, read };
    }
    with(|own| own.waiting.borrow_mut().insert(ticket, Rc::clone(&waiting)));
    say(FromAddon::Do { ticket, op });
    Ask { ticket, runtime, waiting, read }
}

/// So many warnings are remembered; with one more it forgets them and says each once again.
const MOST_WARNED: usize = 256;

/// A warning about `what`, the first time only.
pub(crate) fn warn_once(what: &str, text: &str) {
    say_once(Level::Warning, what, text);
}

pub(crate) fn say_once(level: Level, what: &str, text: &str) {
    let is_new = with(|own| {
        let mut warned = own.warned.borrow_mut();
        if warned.len() >= MOST_WARNED && !warned.contains(what) {
            warned.clear();
        }
        warned.insert(what.to_owned())
    });
    if is_new {
        log(level, format!("`{what}` {text}"));
    }
}

pub(crate) fn log(level: Level, text: impl Into<String>) {
    say(FromAddon::Log { level, text: text.into() });
}
