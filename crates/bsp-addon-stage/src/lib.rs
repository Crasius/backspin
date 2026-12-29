//! Add-ons at work inside a test of the app: the add-on itself, compiled into the test, behind the
//! same [`Places`] the app has.
//!
//! ```ignore
//! let stage = Stage::new(scratch.paths(), now).with::<organise::TheAddon>("organise", "Collections and tags");
//! let places = stage.places();
//! ```
//!
//! - **No thread and no pipe.** A message is worked off where it is sent and its answer waits for
//!   the next frame ([`Stage::is_waiting`]), so a test sees the same thing every time and waits for
//!   nothing.
//! - **The files are the host's own work** (`bsp_host::testing`): clips are read and changed as in
//!   the host, what the add-on keeps lies where it does there, and what the user had before is
//!   taken over.
//! - **What only the app can do** (a question, a line, a sheet) goes to the app as in the host.
//! - What takes a network, a video or a recorder is refused: those have tests of their own.

#![forbid(unsafe_code)]
#![expect(clippy::panic, reason = "an add-on that logs an error ends the test with its words")]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use backspin::Addon;
use backspin::test::Bare;
use backspin_contract::clip::{ClipId, Time};
use backspin_contract::link::{About, AddonState, Condition, FromHost, ToHost};
use backspin_contract::message::{Changed, FromAddon, Level, Ticket, ToAddon, ViewId};
use backspin_contract::op::{Answer, ClipOp, Fault, FaultKind, Op, Question, Words};
use backspin_contract::package::Package;
use backspin_contract::place::{Content, Subject};
use backspin_contract::view::Icon;
use backspin_contract::{Blob, decode, encode};
use bsp_host::testing::{Clips, Kept};
use bsp_store::AppPaths;
use ui_view::{Link, Places};

/// The host's side of the app's line; clones are the same one.
#[derive(Clone)]
pub struct Stage(Rc<Inner>);

struct Inner {
    paths: AppPaths,
    clips: RefCell<Clips>,
    now: Cell<Time>,
    /// `en` until the app says another one.
    language: RefCell<String>,
    addons: RefCell<Vec<Rc<Own>>>,
    views: RefCell<BTreeMap<ViewId, Open>>,
    /// The questions the app has, and who waits for the answer.
    asked: RefCell<BTreeMap<u64, Waits>>,
    asks: Cell<u64>,
    to_app: RefCell<VecDeque<FromHost>>,
}

struct Own {
    state: RefCell<AddonState>,
    bare: Bare,
    kept: Rc<Kept>,
}

struct Open {
    addon: String,
    contribution: String,
    about: About,
    /// What it was shown with last.
    subject: Option<Subject>,
}

struct Waits {
    addon: String,
    ticket: Ticket,
    /// The sheet it opened, by its id.
    sheet: Option<String>,
    is_question: bool,
}

/// Keeps nothing from an earlier run, as an app that starts for the first time.
struct NothingKept;

impl ui_view::Kept for NothingKept {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn keep(&self, _: &str, _: &[u8]) {}
}

impl Stage {
    /// A host of the library in `paths` at the time `now`.
    pub fn new(paths: AppPaths, now: Time) -> Self {
        Self(Rc::new(Inner {
            clips: RefCell::new(Clips::read(paths.clone())),
            paths,
            now: Cell::new(now),
            language: RefCell::new("en".to_owned()),
            addons: RefCell::default(),
            views: RefCell::default(),
            asked: RefCell::default(),
            asks: Cell::new(0),
            to_app: RefCell::default(),
        }))
    }

    /// With the add-on `T`, switched on, as its package names it.
    #[must_use]
    pub fn with<T: Addon>(self, id: &str, name: &str, icon: &str) -> Self {
        let said_in = |language: &str| {
            let words = Words { language: language.to_owned(), ..Words::default() };
            let words = (language != "en").then(|| Box::new(words));
            Package {
                id: id.to_owned(),
                name: name.to_owned(),
                contract: backspin_contract::CONTRACT,
                icon: Some(Icon(icon.to_owned().into())),
                has_code: true,
                setup: Bare::setup::<T>(move |question| match question {
                    Question::Words => Answer::Words(words.clone()),
                    question => question.unanswered(),
                }),
                ..Package::default()
            }
        };
        let mut package = said_in("en");
        for language in ["de", "es"] {
            package.learns(language, said_in(language)).expect("one `setup` in every language");
        }
        let kept = Rc::new(Kept::open(&self.0.paths, &package));
        let (inner, own) = (Rc::downgrade(&self.0), Rc::clone(&kept));
        let bare = Bare::start::<T>(id, move |question| {
            let stage = inner.upgrade().map(Stage);
            let answer = stage.as_ref().and_then(|stage| stage.answer(&question, &own));
            answer.unwrap_or_else(|| question.unanswered())
        });
        let condition = Condition::Working;
        let state =
            AddonState { package, is_on: true, is_ours: true, condition, ..AddonState::default() };
        let own = Own { state: RefCell::new(state), bare, kept };
        self.0.addons.borrow_mut().push(Rc::new(own));
        self.list();
        self
    }

    /// The places of an app at the other end.
    pub fn places(&self) -> Places {
        Places::new(Box::new(self.clone()), Box::new(NothingKept))
    }

    /// Whether an answer waits for the next frame.
    pub fn is_waiting(&self) -> bool {
        !self.0.to_app.borrow().is_empty()
    }

    pub fn set_now(&self, now: Time) {
        self.0.now.set(now);
    }

    /// What the add-on `id` saved as `name`.
    pub fn saved(&self, id: &str, name: &str) -> Option<Blob> {
        let own = self.addon(id)?;
        match own.kept.answer(&Question::Saved(name.to_owned()), &self.0.clips.borrow()) {
            Some(Answer::Saved(value)) => value,
            _ => None,
        }
    }

    fn answer(&self, question: &Question, kept: &Kept) -> Option<Answer> {
        match question {
            Question::Now => Some(Answer::Now(self.0.now.get())),
            // The messages themselves are read from the add-on's folder.
            Question::Words => {
                let language = self.0.language.borrow().clone();
                let words = Words { language, ..Words::default() };
                Some(Answer::Words((words.language != "en").then(|| Box::new(words))))
            }
            question => kept.answer(question, &self.0.clips.borrow()),
        }
    }

    fn addon(&self, id: &str) -> Option<Rc<Own>> {
        let addons = self.0.addons.borrow();
        addons.iter().find(|own| own.state.borrow().package.id == id).cloned()
    }

    fn say(&self, message: FromHost) {
        self.0.to_app.borrow_mut().push_back(message);
    }

    fn list(&self) {
        let language = self.0.language.borrow();
        let spoken = |own: &Rc<Own>| {
            let own = own.state.borrow();
            AddonState { package: own.package.in_language(&language), ..own.clone() }
        };
        let addons = self.0.addons.borrow().iter().map(spoken).collect();
        self.say(FromHost::Addons(addons));
    }

    /// Tells an add-on something, and does what it says to that.
    fn tell(&self, id: &str, message: ToAddon) {
        let Some(own) = self.addon(id) else { return };
        // What it asks to be done is done after all it said, as in the host, where that takes a
        // while: a view drawn before a change never comes after the one drawn for it.
        let (asked, said): (Vec<_>, Vec<_>) = own
            .bare
            .handle(message)
            .into_iter()
            .partition(|said| matches!(said, FromAddon::Do { .. }));
        for said in said.into_iter().chain(asked) {
            match said {
                FromAddon::Shown { view, revision, content } => {
                    self.say(FromHost::Shown { view, revision, content });
                }
                FromAddon::Do { ticket, op } => self.work(id, &own, ticket, op),
                FromAddon::Failed { what, text, detail } => {
                    self.say(FromHost::Failed { addon: id.to_owned(), what, text, detail });
                }
                FromAddon::Log { level: Level::Error, text } => panic!("{id} says: {text}"),
                FromAddon::Cancel(ticket) => self.cancel(id, ticket),
                FromAddon::Setup(_)
                | FromAddon::Log { .. }
                | FromAddon::Publish { .. }
                | FromAddon::Returned { .. } => {}
            }
        }
    }

    fn work(&self, id: &str, own: &Own, ticket: Ticket, op: Op) {
        let written = |result: std::io::Result<()>| {
            let fault = |error: std::io::Error| refused(FaultKind::Failed, error.to_string());
            result.map(|()| Blob::default()).map_err(fault)
        };
        let result = match op {
            Op::Save { name, value } => written(own.kept.save(&name, &value)),
            Op::SaveSettings { game, value } => {
                written(own.kept.change_settings(game.as_deref(), &value))
            }
            Op::Clips(op) if !matches!(op, ClipOp::Delete(_) | ClipOp::SetPicture { .. }) => {
                let (changed, result) = self.0.clips.borrow_mut().change(id, &op);
                if !changed.is_empty() {
                    self.say(FromHost::ClipsChanged(changed.clone()));
                    self.clips_changed(&changed);
                }
                result.map(|()| Blob::default())
            }
            Op::Tell { .. }
            | Op::Confirm { .. }
            | Op::Open(_)
            | Op::Copy(_)
            | Op::Sheet { .. }
            | Op::CloseSheet { .. }
            | Op::Clips(ClipOp::Delete(_)) => return self.ask(id, ticket, op),
            op => Err(refused(FaultKind::Failed, format!("The stage has nobody for {op:?}"))),
        };
        self.tell(id, ToAddon::Done { ticket, result });
    }

    fn ask(&self, id: &str, ticket: Ticket, op: Op) {
        let ask = self.0.asks.get() + 1;
        self.0.asks.set(ask);
        let sheet = match &op {
            Op::Sheet { id, .. } => Some(id.clone()),
            _ => None,
        };
        let is_question = matches!(op, Op::Confirm { .. });
        let addon = id.to_owned();
        let waits = Waits { addon: addon.clone(), ticket, sheet, is_question };
        self.0.asked.borrow_mut().insert(ask, waits);
        self.say(FromHost::Ask { ask, addon, op });
    }

    fn cancel(&self, id: &str, ticket: Ticket) {
        let mut asked = self.0.asked.borrow_mut();
        let gone = asked.extract_if(.., |_, own| own.addon == id && own.ticket == ticket);
        for (ask, _) in gone {
            self.say(FromHost::CancelAsk(ask));
        }
    }

    fn answered(&self, ask: u64, result: Result<Blob, Fault>) {
        let Some(own) = self.0.asked.borrow_mut().remove(&ask) else { return };
        // A no is a fault, so an add-on that waits for the yes stops there by itself.
        let result = result.and_then(|said| match decode::<bool>(&said.0) {
            Ok(false) if own.is_question => Err(refused(FaultKind::Declined, "The user said no")),
            _ => Ok(said),
        });
        if let Some(sheet) = &own.sheet {
            self.0.views.borrow_mut().retain(|_, open| open.contribution != *sheet);
        }
        self.tell(&own.addon, ToAddon::Done { ticket: own.ticket, result });
    }

    fn show(&self, view: ViewId, addon: String, contribution: String, about: About) {
        let subject = self.0.clips.borrow().subject(about.clone());
        let mut views = self.0.views.borrow_mut();
        let was = views.get(&view).and_then(|open| open.subject.as_ref());
        if was.is_some() && was == subject.as_ref() {
            return;
        }
        let id = addon.clone();
        let own =
            Open { addon, contribution: contribution.clone(), about, subject: subject.clone() };
        views.insert(view, own);
        drop(views);
        if let Some(subject) = subject {
            self.tell(&id, ToAddon::Show { view, contribution, subject });
            return;
        }
        // Its clip is gone.
        let content = Blob(encode(&Content::Nothing));
        self.say(FromHost::Shown { view, revision: 0, content });
    }

    /// Every view about clips is shown again with the clips as they are now, and everybody hears
    /// of it.
    fn clips_changed(&self, clips: &[ClipId]) {
        let views: Vec<_> = {
            let views = self.0.views.borrow();
            let own = views.iter().map(|(view, open)| {
                (*view, open.addon.clone(), open.contribution.clone(), open.about.clone())
            });
            own.collect()
        };
        self.everybody_hears(&ToAddon::Changed(Changed::Clips(clips.to_vec())));
        for (view, addon, contribution, about) in views {
            // The input drawn on a frame is no part of what is said of the clip.
            if matches!(about, About::Frames { clip, .. } if clips.contains(&clip))
                && let Some(open) = self.0.views.borrow_mut().get_mut(&view)
            {
                open.subject = None;
            }
            self.show(view, addon, contribution, about);
        }
    }

    fn everybody_hears(&self, message: &ToAddon) {
        let addons = self.0.addons.borrow();
        let ids: Vec<_> = addons.iter().map(|own| own.state.borrow().package.id.clone()).collect();
        drop(addons);
        for id in ids {
            self.tell(&id, message.clone());
        }
    }
}

impl Link for Stage {
    fn send(&self, message: ToHost) {
        match message {
            ToHost::Show { view, addon, contribution, about } => {
                self.show(view, addon, contribution, about);
            }
            ToHost::Hide(view) => {
                if let Some(open) = self.0.views.borrow_mut().remove(&view) {
                    self.tell(&open.addon, ToAddon::Hide(view));
                }
            }
            ToHost::Act { view, revision, action, value } => {
                let addon = self.0.views.borrow().get(&view).map(|open| open.addon.clone());
                if let Some(addon) = addon {
                    self.tell(&addon, ToAddon::Act { view, revision, action, value });
                }
            }
            ToHost::Run { addon, contribution, about } => {
                let subject = self.0.clips.borrow().subject(about);
                if let Some(subject) = subject {
                    self.tell(&addon, ToAddon::Run { contribution, subject });
                }
            }
            ToHost::Answer { ask, result } => self.answered(ask, result),
            ToHost::ClipsChanged(clips) => {
                self.0.clips.borrow_mut().look(&clips);
                self.0.addons.borrow().iter().for_each(|own| own.kept.clips_changed());
                self.clips_changed(&clips);
            }
            ToHost::Switch { addon, is_on } => {
                if let Some(own) = self.addon(&addon) {
                    own.state.borrow_mut().is_on = is_on;
                }
                self.list();
            }
            ToHost::Language(language) => {
                self.0.language.replace(language);
                // Its titles are in it too.
                self.list();
                self.everybody_hears(&ToAddon::Changed(Changed::Language));
            }
            ToHost::Day => self.everybody_hears(&ToAddon::Changed(Changed::Day)),
            _ => {}
        }
    }

    fn receive(&self) -> Option<FromHost> {
        self.0.to_app.borrow_mut().pop_front()
    }
}

fn refused(kind: FaultKind, text: impl Into<String>) -> Fault {
    Fault { kind, text: text.into() }
}
