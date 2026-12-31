//! Tests without the app: an add-on, a small library, and hands to click with.
//!
//! ```ignore
//! #[test]
//! fn a_clip_goes_to_the_channel_once() {
//!     let mut app = TestApp::<Discord>::new();
//!     app.secret("webhook", "https://discord.com/api/webhooks/1/x");
//!     let clip = app.clip(Clip { title: "Ace".into(), ..clip("cs2") });
//!     app.answer_http(200, "");
//!
//!     app.pick("Send to Discord", [clip]);
//!
//!     assert!(app.requests()[0].url.contains("{webhook}"));
//!     assert_eq!(app.card(clip).unwrap().badges.len(), 1);
//! }
//! ```
//!
//! What the add-on asks the app to do is done at once: a file is sent, a question is answered with
//! yes, a job runs. Only time stands still: what sleeps goes on when the test lets it pass
//! ([`TestApp::passes`]). What a test does not expect is in [`TestApp::did`]. What needs a
//! permission `setup` does not ask for fails here as it does in the app.
//!
//! Two add-ons that work together are tested in one app: [`TestApp::beside`] puts a second one into
//! it, and [`TestApp::meet`] hands over what they tell each other.

#![expect(clippy::panic, reason = "a sentence that ends the test is how it says what is wrong")]

mod alone;
mod app_side;
mod areas;
mod bare;
mod happens;
mod known;
mod library;
mod places;
mod pointer;
mod results;
mod seen;
mod shown;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::marker::PhantomData;
use std::rc::Rc;

use backspin_contract::Blob;
use backspin_contract::clip::{Clip, Time};
use backspin_contract::message::{Changed, Level, Ticket, ToAddon, ViewId};
use backspin_contract::op::{Fault, FaultKind, HttpReply, SheetKind};
use backspin_contract::package::Setup;
use backspin_contract::place::{Content, Contribution};
use backspin_contract::point::{Gift, Point};
use backspin_contract::view::{Gesture, Spot};
use serde::Serialize;

use crate::Addon;
use crate::event::Event;
use crate::run::Runtime;
use crate::run::{self, program};
use alone::Around;
#[doc(hidden)]
pub use alone::Nobody;
pub use alone::Received;
pub use areas::AboutArea;
pub use backspin_contract::op::Op;
pub use backspin_contract::place::{Place, Subject};
pub use backspin_contract::view::Guest;
#[doc(hidden)]
pub use bare::Bare;
use library::{Library, put};
#[doc(hidden)]
pub use seen::is_called;
use shown::entry;
pub use shown::{Shown, carries, takes_there};

/// A clip of a game, ready to be filled: `Clip { title: "Ace".into(), ..clip("cs2") }`.
pub fn clip(game: &str) -> Clip {
    Clip {
        game: game.to_owned(),
        game_name: game.to_owned(),
        length: crate::contract::clip::secs(30),
        is_here: true,
        bytes: 40_000_000,
        ..Clip::default()
    }
}

/// Something of another add-on in a place this one arranges, by the add-on's name and its title:
/// `Guest { group: Some(group::UPLOADS.into()), ..guest("Backblaze", "Backups") }`.
pub fn guest(addon: &str, title: &str) -> Guest {
    let id = |words: &str| words.to_lowercase().replace(' ', "-");
    Guest {
        name: format!("{}/{}", id(addon), id(title)),
        title: title.to_owned(),
        addon: addon.to_owned(),
        ..Guest::default()
    }
}

/// A call of an interface another add-on in the app provides: a call of its own numbers.
const FOREIGN: u64 = 1 << 63;

/// Which operations a test means.
type Fits = Box<dyn Fn(&Op) -> bool>;

/// The add-on `T` in an app made for the test.
pub struct TestApp<T> {
    id: String,
    runtime: Rc<Runtime>,
    setup: Setup,
    /// What it adds in the words of the language the user reads now, once that is another one.
    translated: Vec<Contribution>,
    library: Rc<Library>,
    /// The changes of clips the add-on has heard of.
    seen: u64,
    /// What is open and what it is about.
    subjects: BTreeMap<ViewId, (String, Subject)>,
    /// How many of its events the add-on beside it has heard.
    handed: usize,
    returned: Vec<(u64, Result<Blob, Fault>)>,
    views: u64,
    shown: BTreeMap<ViewId, (u64, Content)>,
    /// What the user does with each view besides the clicks.
    eyes: BTreeMap<ViewId, seen::Eyes>,
    did: Vec<Op>,
    failed: Vec<String>,
    details: Vec<String>,
    logged: Vec<(Level, String)>,
    /// How many of `failed` and of `logged` the test has looked at.
    looked_at: [Cell<usize>; 2],
    published: Vec<(String, Blob)>,
    replies: VecDeque<HttpReply>,
    says_no: bool,
    questions: Vec<String>,
    /// Where the user lets clips go.
    destinations: BTreeSet<String>,
    refused: Vec<(Fits, Fault)>,
    /// How many runs of games there were; each has its number.
    runs: u64,
    open: Vec<(Ticket, Op)>,
    /// What the test keeps on its way ([`TestApp::holds_up`]), and which tickets that is.
    held_up: Vec<Fits>,
    on_the_way: BTreeSet<Ticket>,
    /// The calls another add-on answers right now, with the interface each is of.
    calls: Vec<(Ticket, String)>,
    /// What others give to a point about something.
    gifts: BTreeMap<(Point, Vec<u8>), Vec<Gift>>,
    asleep: Vec<(Time, Ticket)>,
    picked_folder: Option<String>,
    addon: PhantomData<T>,
}

impl<T: Addon> Default for TestApp<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// The variable that names the folder of [`Shown::shot`].
#[doc(hidden)]
pub const SHOTS: &str = "BACKSPIN_SHOTS";

/// A view a test hands over to be drawn, with what the test did to it. What lives in the app
/// (`Look::lives`) begins where the test left it.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct Shot {
    /// What it is in `setup`; a page without a name for a view that stands in no place.
    pub own: Contribution,
    /// How it stands over the app, when it is a sheet.
    pub sheet: Option<SheetKind>,
    pub content: Content,
    /// The room the test gave it, where it gave one.
    pub size: Option<[f32; 2]>,
    /// What the pointer rests on and what has the keyboard, by the names [`is_called`] knows.
    pub hovered: Option<OnIt>,
    pub focused: Option<String>,
    /// What the hand holds and has not let go.
    pub held: Option<InHand>,
    /// What the hand does in the picture itself, and to what: by a name, as in [`Shot::hovered`].
    pub hand: Option<(String, Gesture)>,
    /// It is a film, so many milliseconds long.
    pub film: Option<u32>,
    /// The user asked for less motion.
    pub is_still: bool,
}

/// What the pointer of a test rests on.
#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
pub struct OnIt {
    pub name: String,
    /// Where on it, in shares of it, when the test said so.
    pub at: Option<[f32; 2]>,
}

/// What a test holds in the hand, over what: both by a name, as in [`Shot::hovered`].
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct InHand {
    pub item: String,
    pub spot: Spot,
    pub over: String,
}

#[expect(clippy::multiple_inherent_impl, reason = "what a test does with the app stands by topic")]
impl<T: Addon> TestApp<T> {
    #[track_caller]
    pub fn new() -> Self {
        Self::named("test")
    }

    /// With the id the add-on has when it is installed, which stands before its facts.
    #[track_caller]
    pub fn named(id: &str) -> Self {
        Self::with(id, Library::in_a_new_world(), |_| {})
    }

    /// An app in which something was there before the add-on ran for the first time.
    ///
    /// ```ignore
    /// let mut app = TestApp::<Organise>::before(|app| app.saved_before("Shelf", &old));
    /// ```
    #[track_caller]
    pub fn before(prepare: impl FnOnce(&mut Self)) -> Self {
        Self::with("test", Library::in_a_new_world(), prepare)
    }

    /// The same app tomorrow: the add-on starts anew with what it saved, the library and the
    /// settings stay.
    #[must_use]
    #[track_caller]
    pub fn started_again(self) -> Self {
        let library = Library::clone(&self.library);
        Self::with(&self.id.clone(), library, |_| {})
    }

    /// Another add-on in the same app: it has the same clips, the same game runs and it is as
    /// late. What it saves and its settings are its own.
    ///
    /// ```ignore
    /// let mut league = TestApp::<League>::named("league-of-legends");
    /// let mut recorder = league.neighbour::<RecordMatches>("record-matches");
    /// league.event(&source_said);
    /// league.meet(&mut recorder);                 // it hears that a match began
    /// assert!(recorder.holds(|op| matches!(op, Op::Recorder(_))));
    /// ```
    pub fn neighbour<U: Addon>(&self, id: &str) -> TestApp<U> {
        let library = Library { world: Rc::clone(&self.library.world), ..Library::default() };
        TestApp::with(id, library, |_| {})
    }

    /// Hands over what the two add-ons told and asked each other since the last time, until both
    /// are quiet: events the other listens to, calls of what it provides, what it gives to a point
    /// this one reads, clips it changed.
    pub fn meet<U: Addon>(&mut self, other: &mut TestApp<U>) {
        self.meets(&other.id);
        other.meets(&self.id);
        while self.hand_to(other) | other.hand_to(self) {}
    }

    /// Whether there was something.
    fn hand_to<U: Addon>(&mut self, other: &mut TestApp<U>) -> bool {
        let events: Vec<_> = self.published.iter().skip(self.handed).cloned().collect();
        self.handed = self.published.len();
        let is_call = |(ticket, op): &mut (Ticket, Op)| match op {
            Op::Call { interface, .. } => {
                other.setup.provides.contains(interface) && !self.on_the_way.contains(ticket)
            }
            _ => false,
        };
        let calls: Vec<_> = self.open.extract_if(.., is_call).collect();
        let is_quiet = events.is_empty()
            && calls.is_empty()
            && other.returned.is_empty()
            && other.seen == self.library.world.changes.get();
        for (topic, data) in events {
            if other.setup.listens.contains(&topic) {
                other.tell(ToAddon::Event { topic, data });
            }
        }
        for (ticket, op) in calls {
            if let Op::Call { interface, method, args, shape } = op {
                let call = ticket.0 | FOREIGN;
                self.calls.push((ticket, interface.clone()));
                other.tell(ToAddon::Call { call, interface, method, args, shape });
            }
        }
        for (call, result) in std::mem::take(&mut other.returned) {
            let ticket = Ticket(call & !FOREIGN);
            self.calls.retain(|(own, _)| *own != ticket);
            self.tell(ToAddon::Done { ticket, result });
        }
        other.hear_of_clips();
        self.takes_gifts_of(other) || !is_quiet
    }

    fn hear_of_clips(&mut self) {
        if self.seen != self.library.world.changes.get() {
            self.tell(ToAddon::Changed(Changed::Clips(Vec::new())));
        }
    }

    #[track_caller]
    fn with(id: &str, library: Library, prepare: impl FnOnce(&mut Self)) -> Self {
        let library = Rc::new(library);
        // It stays the current one: what a test asks for by itself (`inject`) is the last app's.
        let runtime = run::fresh();
        let mut own = Self {
            id: id.to_owned(),
            runtime,
            setup: Setup::default(),
            translated: Vec::new(),
            library,
            seen: 0,
            subjects: BTreeMap::new(),
            handed: 0,
            returned: Vec::new(),
            views: 0,
            shown: BTreeMap::new(),
            did: Vec::new(),
            failed: Vec::new(),
            details: Vec::new(),
            logged: Vec::new(),
            looked_at: Default::default(),
            eyes: BTreeMap::new(),
            published: Vec::new(),
            replies: VecDeque::new(),
            says_no: false,
            questions: Vec::new(),
            destinations: BTreeSet::new(),
            refused: Vec::new(),
            runs: 0,
            open: Vec::new(),
            held_up: Vec::new(),
            on_the_way: BTreeSet::new(),
            calls: Vec::new(),
            gifts: BTreeMap::new(),
            asleep: Vec::new(),
            picked_folder: None,
            addon: PhantomData,
        };
        prepare(&mut own);
        let answers = Rc::clone(&own.library);
        let entered = run::enter(&own.runtime);
        program::begin::<T>(id, Rc::new(move |question| answers.answer(question)));
        own.setup = program::setup_of::<T>();
        drop(entered);
        let wishes = own.setup.permissions.iter().map(|wish| wish.permission.clone());
        own.library.may.replace(wishes.collect());
        let problems = own.setup.problems();
        assert!(problems.is_empty(), "`setup` cannot be like this: {}", problems.join("; "));
        own.library.takes_in(id, &own.setup);
        own.library.world.provided.borrow_mut().extend(own.setup.provides.iter().cloned());
        own.tell(ToAddon::Changed(Changed::Language));
        own
    }

    /// The user reads another language from now on: `app.speaks("de")`. Every view says its words
    /// anew, from the files in `locales`. What `setup` adds is found by its words in that language too.
    pub fn speaks(&mut self, language: &str) {
        let language = if language == "en" { "" } else { language };
        self.library.world.language.replace(language.to_owned());
        self.tell(ToAddon::Changed(Changed::Language));
        let _entered = run::enter(&self.runtime);
        self.translated = program::setup_of::<T>().contributions;
    }

    /// What `setup` says.
    pub fn setup(&self) -> Setup {
        self.setup.clone()
    }
}

impl<T> TestApp<T> {
    /// What `setup` adds, first in the words the test began with and then in those the user reads now.
    fn adds(&self) -> impl Iterator<Item = &Contribution> {
        self.setup.contributions.iter().chain(&self.translated)
    }

    /// The errors the test has not looked at.
    fn unseen(&self) -> Vec<String> {
        let [failed, logged] = &self.looked_at;
        let told = self.details.iter().skip(failed.get());
        let told = told.map(|text| format!("the user was told (`app.failed()`): {text}"));
        let logged = self.logged.iter().skip(logged.get()).filter(|own| own.0 == Level::Error);
        let logged = logged.map(|(_, text)| format!("the log says (`app.logged()`): {text}"));
        told.chain(logged).collect()
    }
}

/// What the add-on still holds is dropped where it belongs, and a test that ends with an error
/// nobody looked at is red.
impl<T> Drop for TestApp<T> {
    fn drop(&mut self) {
        let entered = run::enter(&self.runtime);
        run::end();
        drop(entered);
        let unseen = self.unseen();
        if unseen.is_empty() {
            return;
        }
        let unseen = unseen.join("\n  ");
        assert!(
            std::thread::panicking(),
            "the test ended without a look at what went wrong:\n  {unseen}"
        );
        #[expect(clippy::print_stderr, reason = "it is often why the test failed")]
        {
            eprintln!("before that this went wrong, and the test did not look at it:\n  {unseen}");
        }
    }
}

fn missing(what: &str) -> Fault {
    Fault { kind: FaultKind::Missing, text: format!("There is no `{what}`") }
}

fn topic_of<E: Event>(_: &E) -> String {
    E::TOPIC.to_owned()
}
