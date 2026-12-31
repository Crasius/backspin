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
//! - **A storage** is what the test says ([`Stage::set_storage`]): what the user has done there is
//!   told to it ([`Stage::asked_storages`]) and ends when it says so ([`Stage::end_storage`]).
//!   Secrets lie in memory.
//! - **What add-ons give to each other's points** goes as in the host (`bsp_host::testing::Points`).
//! - What takes a network, a video or a recorder is refused: those have tests of their own.

#![forbid(unsafe_code)]
#![expect(clippy::panic, reason = "an add-on that logs an error ends the test with its words")]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use backspin::Addon;
use backspin::test::Bare;
use backspin_contract::clip::{ClipId, Time};
use backspin_contract::link::{About, AddonState, Condition, FromHost, ShownWall, ToHost, Whose};
use backspin_contract::message::{Changed, FromAddon, Level, Ticket, ToAddon, ViewId};
use backspin_contract::op::{Answer, ClipOp, Fault, FaultKind, Op, Question, Words};
use backspin_contract::package::{Fit, Package};
use backspin_contract::place::{Content, Place, Subject};
use backspin_contract::storage::{Plays, Storage, StorageOp, StorageState};
use backspin_contract::view::Icon;
use backspin_contract::{Blob, answer, decode, encode};
use bsp_cloud::KeyStore;
use bsp_cloud::secret::Secret;
use bsp_host::testing::{Asked, Clips, Kept, Points, Step, guests, is_for_a_point};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use ui_view::{Link, Places};

/// The host's side of the app's line; clones are the same one.
#[derive(Clone)]
pub struct Stage(Rc<Inner>);

struct Inner {
    paths: AppPaths,
    clips: RefCell<Clips>,
    /// The secrets of the user.
    keys: KeyStore,
    now: Cell<Time>,
    /// `en` until the app says another one.
    language: RefCell<String>,
    addons: RefCell<Vec<Rc<Own>>>,
    views: RefCell<BTreeMap<ViewId, Open>>,
    /// The questions the app has, and who waits for the answer.
    asked: RefCell<BTreeMap<u64, Waits>>,
    asks: Cell<u64>,
    /// How the storages go, by the add-on, and what each says of itself.
    storages: RefCell<BTreeMap<String, StorageState>>,
    declared: RefCell<BTreeMap<String, Storage>>,
    /// What storages were asked to do, for the test, and who waits for the end of it.
    asked_storages: RefCell<Vec<StorageOp>>,
    at_storages: RefCell<Vec<(String, Ticket)>>,
    /// The world outside: what it answers, and what it was asked for since the test looked.
    outside: RefCell<Rc<Outside>>,
    /// What a public link to a clip plays.
    plays: RefCell<Option<Plays>>,
    /// The points add-ons read, each by the add-on and its ticket.
    points: RefCell<Points<(String, Ticket)>>,
    went_out: RefCell<Vec<Op>>,
    /// What add-ons answered a call of the host.
    returned: RefCell<Vec<Result<Blob, Fault>>>,
    to_app: RefCell<VecDeque<FromHost>>,
}

/// How a test answers what goes to the internet, to the user's browser and to the clock; what it
/// has no answer for waits.
pub type Outside = dyn Fn(&Op) -> Option<Result<Blob, Fault>>;

/// The view a storage says with where its clips go; those of the app count from one.
const STORAGE: ViewId = ViewId(0);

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
            clips: RefCell::new(Clips::read(Catalogue::of(&paths))),
            paths,
            keys: KeyStore::in_memory(),
            now: Cell::new(now),
            language: RefCell::new("en".to_owned()),
            addons: RefCell::default(),
            views: RefCell::default(),
            asked: RefCell::default(),
            asks: Cell::new(0),
            storages: RefCell::default(),
            declared: RefCell::default(),
            asked_storages: RefCell::default(),
            at_storages: RefCell::default(),
            outside: RefCell::new(Rc::new(|_| None)),
            plays: RefCell::default(),
            points: RefCell::default(),
            went_out: RefCell::default(),
            returned: RefCell::default(),
            to_app: RefCell::default(),
        }))
    }

    /// With the add-on `T`, switched on, as its package names it.
    #[must_use]
    pub fn with<T: Addon>(self, id: &str, name: &str, icon: &str) -> Self {
        let package = package_of::<T>(id, name, icon);
        let kept = Rc::new(
            Kept::open(&self.0.paths, &package, self.keys()).expect("a folder of the test"),
        );
        let (inner, name, own) = (Rc::downgrade(&self.0), id.to_owned(), Rc::clone(&kept));
        let mut added = package.setup.contributions.iter();
        let storage = added.find(|own| own.place == Place::Storage).map(|own| own.id.clone());
        let bare = Bare::start::<T>(id, move |question| {
            let stage = inner.upgrade().map(Stage);
            let answer = stage.as_ref().and_then(|stage| stage.answer(&question, (&name, &own)));
            answer.unwrap_or_else(|| question.unanswered())
        });
        let condition = Condition::Working;
        let state =
            AddonState { package, is_on: true, is_ours: true, condition, ..AddonState::default() };
        let own = Own { state: RefCell::new(state), bare, kept };
        self.0.addons.borrow_mut().push(Rc::new(own));
        self.list();
        if let Some(contribution) = storage {
            let subject = Subject::None;
            self.tell(id, ToAddon::Show { view: STORAGE, contribution, subject });
        }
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

    /// The user's secrets: a test puts those of a program before the add-on there
    /// ([`KeyStore::before`]) before it adds that one.
    pub fn keys(&self) -> KeyStore {
        self.0.keys.clone()
    }

    /// The user gave the add-on `id` this secret.
    pub fn set_secret(&self, id: &str, name: &str, value: &str) {
        self.set_secrets(id, vec![(name.to_owned(), value.to_owned())]);
    }

    fn set_secrets(&self, id: &str, values: Vec<(String, String)>) {
        let Some(own) = self.addon(id) else { return };
        for (name, value) in values {
            own.kept.set_secret(&name, value).expect("the memory of the test");
        }
        self.tell(id, ToAddon::Changed(Changed::Settings));
    }

    pub fn has_secret(&self, id: &str, name: &str) -> bool {
        self.addon(id).is_some_and(|own| own.kept.has_secret(name))
    }

    /// The storage `id` goes like this from now on, and the add-on hears it.
    pub fn set_storage(&self, id: &str, state: StorageState) {
        self.0.storages.borrow_mut().insert(id.to_owned(), state);
        self.tell(id, ToAddon::Changed(Changed::Storage));
    }

    /// How the storage `id` goes.
    pub fn state_of(&self, id: &str) -> StorageState {
        self.0.storages.borrow().get(id).cloned().unwrap_or_default()
    }

    /// Where the clips of the storage `id` go and by which rules, once it says so.
    pub fn storage(&self, id: &str) -> Option<Storage> {
        self.0.declared.borrow().get(id).cloned()
    }

    /// What storages were asked to do since the last call.
    pub fn asked_storages(&self) -> Vec<StorageOp> {
        self.0.asked_storages.take()
    }

    /// Everything a storage was asked to do has ended like this.
    pub fn end_storage(&self, result: &Result<Blob, Fault>) {
        for (id, ticket) in self.0.at_storages.take() {
            self.tell(&id, ToAddon::Done { ticket, result: result.clone() });
        }
    }

    /// What storages were asked to do is this far.
    pub fn storage_goes(&self, data: &Blob) {
        let waits = self.0.at_storages.borrow().clone();
        for (id, ticket) in waits {
            self.tell(&id, ToAddon::Progress { ticket, data: data.clone() });
        }
    }

    /// Whether the add-on `id` waits for the end of what it asked of its storage.
    pub fn is_at_storage(&self, id: &str) -> bool {
        self.0.at_storages.borrow().iter().any(|(own, _)| own == id)
    }

    /// A public link to any clip plays this.
    pub fn set_plays(&self, plays: Plays) {
        self.0.plays.replace(Some(plays));
    }

    /// The user was signed in in the program before the add-on, which kept its token as `name`.
    pub fn sign_in_before(&self, name: &str) {
        let token = Secret::new("a token".to_owned());
        self.keys().before().store_secret(name, &token).expect("the memory of the test");
    }

    /// From now on the world outside answers like this. A sign-in it lets through leaves its secret,
    /// one that ends takes it away.
    pub fn outside(&self, answers: impl Fn(&Op) -> Option<Result<Blob, Fault>> + 'static) {
        self.0.outside.replace(Rc::new(answers));
    }

    /// What add-ons asked of the world outside since the last call.
    pub fn went_out(&self) -> Vec<Op> {
        self.0.went_out.take()
    }

    /// Calls `method` of an interface the add-on `id` provides, as the host does; what it returned
    /// at once.
    pub fn call(
        &self,
        id: &str,
        (interface, method): (&str, &str),
        args: Blob,
    ) -> Option<Result<Blob, Fault>> {
        let (interface, method) = (interface.to_owned(), method.to_owned());
        let call = self.0.asks.get() + 1;
        self.0.asks.set(call);
        self.tell(id, ToAddon::Call { call, interface, method, args, shape: 0 });
        self.0.returned.borrow_mut().pop()
    }

    fn answer(&self, question: &Question, (id, kept): (&str, &Kept)) -> Option<Answer> {
        match question {
            Question::Storage => {
                Some(Answer::Storage(self.0.storages.borrow().get(id).cloned().map(Box::new)))
            }
            Question::Plays { .. } => {
                self.0.plays.borrow().clone().map(|own| Answer::Plays(Some(Box::new(own))))
            }
            Question::Now => Some(Answer::Now(self.0.now.get())),
            Question::Guests(region) => Some(Answer::Guests(guests(&self.packages(), region))),
            Question::Has(other) => {
                let package = self.addon(id)?.state.borrow().package.clone();
                let on = self.packages();
                let there = on.iter().find(|own| own.id == *other);
                let named = package.setup.other(other).zip(there);
                let fits = named.is_some_and(|(own, on)| own.fits(&on.version) == Fit::Yes);
                Some(Answer::Has(fits))
            }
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

    /// Those that are on, as the user reads them.
    fn packages(&self) -> Vec<Package> {
        let language = self.0.language.borrow();
        let addons = self.0.addons.borrow();
        let states = addons.iter().map(|own| own.state.borrow()).filter(|own| own.is_on);
        states.map(|own| own.package.in_language(&language)).collect()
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
        drop(language);
        self.everybody_hears(&ToAddon::Changed(Changed::Guests));
        self.everybody_hears(&ToAddon::Changed(Changed::Addons));
        let on = self.packages();
        let steps = self.0.points.borrow_mut().there_are(&on);
        self.go(steps);
    }

    /// Does what the points say.
    fn go(&self, steps: Vec<Step<(String, Ticket)>>) {
        for step in steps {
            match step {
                Step::Ask { addon, contribution, view, about } => {
                    let subject = Subject::Own(about);
                    self.tell(&addon, ToAddon::Show { view, contribution, subject });
                }
                Step::Close { addon, view } => self.tell(&addon, ToAddon::Hide(view)),
                Step::Tell { readers, gifts } => {
                    let data = answer::GIFTS.write(&gifts);
                    for (addon, ticket) in readers {
                        let data = data.clone();
                        self.tell(&addon, ToAddon::Progress { ticket, data });
                    }
                }
                Step::Say { addon, text } => panic!("{addon} is told: {text}"),
            }
        }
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
                // Without a content it is as it was.
                FromAddon::Shown { view: STORAGE, content, .. } if content.0.is_empty() => {}
                FromAddon::Shown { view: STORAGE, content, .. } => {
                    let mut declared = self.0.declared.borrow_mut();
                    match decode::<Content>(&content.0) {
                        Ok(Content::Storage(own)) => _ = declared.insert(id.to_owned(), *own),
                        _ => _ = declared.remove(id),
                    }
                }
                FromAddon::Shown { view, content, .. } if is_for_a_point(view) => {
                    let value = match decode::<Content>(&content.0) {
                        Ok(Content::Value(value)) => Some(value),
                        _ => None,
                    };
                    // Without a content it is as it was.
                    if !content.0.is_empty() {
                        let steps = self.0.points.borrow_mut().gave(view, value);
                        self.go(steps);
                    }
                }
                FromAddon::Shown { view, revision, content } => {
                    self.say(FromHost::Shown { view, revision, content });
                }
                FromAddon::Do { ticket, op } => self.work(id, &own, ticket, op),
                FromAddon::Failed { what, text, detail } => {
                    self.say(FromHost::Failed { addon: id.to_owned(), what, text, detail });
                }
                FromAddon::Log { level: Level::Error, text } => panic!("{id} says: {text}"),
                FromAddon::Cancel(ticket) => self.cancel(id, ticket),
                FromAddon::Returned { result, .. } => {
                    self.0.returned.borrow_mut().push(result);
                }
                FromAddon::Setup { .. } | FromAddon::Log { .. } | FromAddon::Publish { .. } => {}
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
            Op::Point { point, about, within } => {
                let (on, asked) = (self.packages(), Asked { point, about, within });
                let key = ((id.to_owned(), ticket), id);
                let steps = self.0.points.borrow_mut().reads(key, asked, &on);
                match steps {
                    Ok(steps) => return self.go(steps),
                    Err(refused) => Err(refused),
                }
            }
            Op::Storage(op) => {
                self.0.asked_storages.borrow_mut().push(op);
                self.0.at_storages.borrow_mut().push((id.to_owned(), ticket));
                return;
            }
            Op::Tell { .. }
            | Op::Confirm { .. }
            | Op::Open(_)
            | Op::Copy(_)
            | Op::Sheet { .. }
            | Op::CloseSheet { .. }
            | Op::Clips(ClipOp::Delete(_)) => return self.ask(id, ticket, op),
            Op::Http(_)
            | Op::SignIn(_)
            | Op::SignOut { .. }
            | Op::LeadOn { .. }
            | Op::OpenAgain { .. }
            | Op::Sleep(_) => {
                let outside = Rc::clone(&self.0.outside.borrow());
                let answer = outside(&op);
                self.0.went_out.borrow_mut().push(op.clone());
                let Some(answer) = answer else { return };
                match op {
                    Op::SignIn(own) if answer.is_ok() => {
                        self.set_secret(id, &own.secret, "signed in");
                    }
                    Op::SignOut { secret } => self.set_secret(id, &secret, ""),
                    _ => {}
                }
                answer
            }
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
        let mut points = self.0.points.borrow_mut();
        let mut steps = points.leaves(&(id.to_owned(), ticket));
        if points.is_short() {
            steps.extend(points.there_are(&self.packages()));
        }
        drop(points);
        self.go(steps);
        self.0.at_storages.borrow_mut().retain(|own| (own.0.as_str(), own.1) != (id, ticket));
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
        let subject = self.0.clips.borrow().subject(&addon, about.clone());
        let id = addon.clone();
        let own =
            Open { addon, contribution: contribution.clone(), about, subject: subject.clone() };
        self.0.views.borrow_mut().insert(view, own);
        if let Some(subject) = subject {
            self.tell(&id, ToAddon::Show { view, contribution, subject });
            return;
        }
        // Its clip is gone.
        let content = Blob(encode(&Content::Nothing));
        self.say(FromHost::Shown { view, revision: 0, content });
    }

    /// Every view about clips that are another now is shown again with the clips as they are now, and everybody hears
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
            let subject = self.0.clips.borrow().subject(&addon, about.clone());
            let is_as_before = self
                .0
                .views
                .borrow()
                .get(&view)
                .is_some_and(|open| open.subject.is_some() && open.subject == subject);
            if !is_as_before {
                self.show(view, addon, contribution, about);
            }
        }
    }

    fn wall_shows(&self, shown: ShownWall) {
        self.0.clips.borrow_mut().wall_shows(shown);
        let views = self.0.views.borrow();
        let own = views.iter().filter(|(_, open)| open.about == About::Wall);
        let own: Vec<_> = own
            .map(|(view, open)| (*view, open.addon.clone(), open.contribution.clone()))
            .collect();
        drop(views);
        for (view, addon, contribution) in own {
            self.show(view, addon, contribution, About::Wall);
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
            ToHost::Act { view, revision, action, value, .. } => {
                let addon = self.0.views.borrow().get(&view).map(|open| open.addon.clone());
                if let Some(addon) = addon {
                    self.tell(&addon, ToAddon::Act { view, revision, action, value });
                    self.say(FromHost::Done(view));
                }
            }
            ToHost::Run(Whose { addon, contribution, about, .. }) => {
                let subject = self.0.clips.borrow().subject(&addon, about);
                if let Some(subject) = subject {
                    self.tell(&addon, ToAddon::Run { contribution, subject });
                }
            }
            ToHost::Answer { ask, result } => self.answered(ask, result),
            ToHost::Wall(shown) => self.wall_shows(*shown),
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
            ToHost::SetSecrets { addon, values } => self.set_secrets(&addon, values),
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

/// The package of the add-on `T` as `backspin pack` writes it, without its files.
pub fn package_of<T: Addon>(id: &str, name: &str, icon: &str) -> Package {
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
    package
}

fn refused(kind: FaultKind, text: impl Into<String>) -> Fault {
    Fault { kind, text: text.into() }
}
