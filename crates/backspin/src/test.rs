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

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::LazyLock;

use backspin_contract::clip::{Clip, ClipId, Origin, Span, Time};
use backspin_contract::drawing::Drawing;
use backspin_contract::message::{
    Changed, FromAddon, GameRun, Level, RunId, Ticket, ToAddon, ViewId,
};
pub use backspin_contract::op::Op;
use backspin_contract::op::{
    Answer, ClipOp, Compose, Fault, FaultKind, HttpReply, HttpRequest, Media, MediaOp, Offer,
    Query, Question, RecorderOp, Samples, SignIn, Target, Track, Words, origin_of,
};
use backspin_contract::package::{
    Entered, Permission, SettingValue, SettingValues, Setup, missing_for, reaches,
};
use backspin_contract::place::{Card, Content, Contribution, Does, Group, Mark, WallFilter};
pub use backspin_contract::place::{Place, Subject};
use backspin_contract::storage::{Published, Storage, StorageOp, StorageState};
use backspin_contract::view::{self, BoardPart, Kind, MenuEntry, Node, On, PickRow, Spot, Value};
use backspin_contract::{Blob, answer, decode, encode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::clips::Fact;
use crate::event::Event;
use crate::input::Input;
use crate::run::Runtime;
use crate::settings::Settings;
use crate::{Addon, input, program, run};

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

/// What all add-ons of an app share.
#[derive(Default)]
struct World {
    now: Cell<Time>,
    offset: Cell<i32>,
    clips: RefCell<Vec<Clip>>,
    /// How often clips changed.
    changes: Cell<u64>,
    /// How many videos were made.
    made: Cell<u128>,
    running: RefCell<Vec<GameRun>>,
    /// Empty for English.
    language: RefCell<String>,
    /// The interfaces the add-ons in it provide.
    provided: RefCell<BTreeSet<String>>,
}

/// What the add-on's questions are answered from.
#[derive(Clone, Default)]
struct Library {
    world: Rc<World>,
    settings: RefCell<BTreeMap<Option<String>, Blob>>,
    saved: RefCell<BTreeMap<String, Blob>>,
    /// What the test says stands in each; nothing for one the add-on only asked for.
    secrets: RefCell<BTreeMap<String, Option<String>>>,
    /// Where the addresses lead that the user entered, as the app notes them.
    entered: RefCell<Entered>,
    /// Tracks of clips, and what is written for a copy.
    sounds: RefCell<Vec<(ClipId, Track, Vec<f32>)>>,
    written: RefCell<Vec<f32>>,
    /// What the game says now (`recorder::now`).
    said: RefCell<BTreeMap<String, Blob>>,
    /// The mouse and the keys of clips, whole.
    inputs: RefCell<BTreeMap<ClipId, (input::About, Input)>>,
    /// By folder and path.
    files: RefCell<BTreeMap<(String, String), Vec<u8>>>,
    /// How its storage does.
    storage: RefCell<Option<Box<StorageState>>>,
    /// What `setup` asks for.
    may: RefCell<Vec<Permission>>,
    /// Whether the add-on heard or saw something of the user ([`Op::needs`]).
    knows_user: Cell<bool>,
}

impl Library {
    /// The user, or a service they signed in to, has given a secret this value.
    fn give_secret(&self, name: &str, value: Option<&str>) {
        let origin = value.and_then(|own| origin_of(own.trim()));
        note(&mut self.entered.borrow_mut(), name, origin);
        self.secrets.borrow_mut().insert(name.to_owned(), value.map(str::to_owned));
    }

    /// Notes where the texts lead that the user changed; those of the add-on lead nowhere.
    fn note_texts(&self, next: &Blob, is_user: bool) {
        let read = |own: &Blob| decode::<SettingValues>(&own.0).unwrap_or_default();
        let now = self.settings.borrow().get(&None).map(read).unwrap_or_default();
        for (key, value) in read(next) {
            let SettingValue::Text(text) = &value else { continue };
            if now.get(&key) != Some(&value) && !self.secrets.borrow().contains_key(&key) {
                let origin = origin_of(text.trim()).filter(|_| is_user);
                note(&mut self.entered.borrow_mut(), &key, origin);
            }
        }
    }

    /// Whether the app would send the request where it leads once its secrets are in it, by the
    /// permissions the add-on asks for.
    fn may_reach(&self, request: &HttpRequest) -> Result<(), Fault> {
        let refused = |kind, text| Err(Fault { kind, text });
        let mut url = request.url.clone();
        for name in &request.secrets {
            match self.secrets.borrow().get(name) {
                None => return refused(FaultKind::Missing, format!("`{name}` is not set yet")),
                Some(Some(value)) => url = url.replace(&format!("{{{name}}}"), value.trim()),
                Some(None) if url.contains(&format!("{{{name}}}")) => {
                    let text = format!(
                        "the test does not say what the user entered as `{name}`: \
                         `app.secret(\"{name}\", \"https://..\")`"
                    );
                    return refused(FaultKind::Missing, text);
                }
                Some(None) => {}
            }
        }
        let entered = self.entered.borrow();
        if reaches(&self.may.borrow(), &entered, &url) {
            return Ok(());
        }
        refused(FaultKind::NotAllowed, missing_for(&entered, &url))
    }

    /// The place a request goes to: its address, and the secrets in it.
    fn destination(&self, request: &HttpRequest) -> String {
        let address = request.url.split('?').next().unwrap_or_default();
        let secrets = self.secrets.borrow();
        let given: Vec<_> = request.secrets.iter().map(|name| secrets.get(name)).collect();
        format!("{address} {given:?}")
    }

    fn in_a_new_world() -> Self {
        let own = Self::default();
        own.world.now.set(Time(1_700_000_000_000));
        own
    }

    fn answer(&self, question: Question) -> Answer {
        if let Some(lacks) = question.needs().filter(|own| !self.may.borrow().contains(own)) {
            let text = format!("was not answered: {}", lacks.missing());
            run::warn_once(&backspin_contract::name_of(&question), &text);
            return question.unanswered();
        }
        if question.needs().is_some_and(|own| own.tells_of_user()) {
            self.knows_user.set(true);
        }
        match question {
            Question::Now => Answer::Now(self.world.now.get()),
            Question::Offset(_) => Answer::Offset(self.world.offset.get()),
            Question::Clip(id) => {
                let clips = self.world.clips.borrow();
                Answer::Clip(clips.iter().find(|clip| clip.id == id).cloned().map(Box::new))
            }
            Question::Clips(query) => Answer::Clips(self.find(&query)),
            Question::Settings { game } => {
                let settings = self.settings.borrow();
                Answer::Settings(settings.get(&game).or_else(|| settings.get(&None)).cloned())
            }
            Question::Saved(name) => Answer::Saved(self.saved.borrow().get(&name).cloned()),
            Question::HasSecret(name) => {
                Answer::HasSecret(self.secrets.borrow().contains_key(&name))
            }
            Question::Running => Answer::Running(self.world.running.borrow().clone()),
            Question::Words => {
                let language = self.world.language.borrow().clone();
                // The messages are read where they are written (`backspin::words`).
                let words = Words { language, ..Words::default() };
                Answer::Words((!words.language.is_empty()).then(|| Box::new(words)))
            }
            Question::Storage => Answer::Storage(self.storage.borrow().clone()),
            Question::AboutInput(clip) => {
                let inputs = self.inputs.borrow();
                Answer::AboutInput(inputs.get(&clip).map(|(about, _)| Box::new(about.clone())))
            }
            Question::Input { clip, from, to } => {
                let inputs = self.inputs.borrow();
                Answer::Input(inputs.get(&clip).map(|(_, all)| Box::new(part_of(all, from, to))))
            }
        }
    }

    fn find(&self, query: &Query) -> Vec<Clip> {
        let has_fact = |clip: &Clip, name: &str| {
            clip.facts.keys().any(|key| key == name || key.rsplit('/').next() == Some(name))
        };
        let fits = |clip: &&Clip| {
            query.game.as_ref().is_none_or(|game| clip.game == *game)
                && query.from.is_none_or(|from| clip.created >= from)
                && query.to.is_none_or(|to| clip.created <= to)
                && query.tag.as_ref().is_none_or(|tag| clip.tags.contains(tag))
                && (!query.only_favourites || clip.favourite)
                && query.fact.as_ref().is_none_or(|fact| has_fact(clip, fact))
        };
        let mut clips: Vec<Clip> = self.world.clips.borrow().iter().filter(fits).cloned().collect();
        clips.sort_by_key(|clip| std::cmp::Reverse(clip.created));
        clips.truncate(query.limit.map_or(usize::MAX, |limit| limit as usize));
        clips
    }

    fn change(&self, ids: &[ClipId], change: impl Fn(&mut Clip)) {
        let mut clips = self.world.clips.borrow_mut();
        clips.iter_mut().filter(|clip| ids.contains(&clip.id)).for_each(change);
        self.world.changed();
    }

    /// A stretch of a track, filled up with nothing behind its end.
    fn sound(&self, clip: ClipId, track: Track, from: u64, count: u32) -> Samples {
        let sounds = self.sounds.borrow();
        let own = sounds.iter().find(|(id, own, _)| *id == clip && *own == track);
        let whole = own.map_or(&[][..], |(_, _, whole)| whole);
        let from = usize::try_from(from).unwrap_or(usize::MAX);
        let part = whole.iter().skip(from).take(count as usize);
        let data = Blob(part.flat_map(|sample| sample.to_le_bytes()).collect());
        Samples { data, total: whole.len() as u64 }
    }

    fn write_sound(&self, from: u64, samples: &Samples) {
        let (new, _) = samples.data.0.as_chunks::<4>();
        let from = usize::try_from(from).unwrap_or_default();
        let mut written = self.written.borrow_mut();
        let len = written.len().max(from + new.len());
        written.resize(len, 0.0);
        for (own, new) in written.iter_mut().skip(from).zip(new) {
            *own = f32::from_le_bytes(*new);
        }
    }
}

impl World {
    fn changed(&self) {
        self.changes.set(self.changes.get() + 1);
    }

    /// Puts a video into the library that was made from others.
    fn make(&self, clip: Clip) -> ClipId {
        let id = ClipId(u128::MAX - self.made.get());
        self.made.set(self.made.get() + 1);
        let (created, origin) = (self.now.get(), Origin::Export);
        self.clips.borrow_mut().push(Clip { id, created, origin, is_here: true, ..clip });
        self.changed();
        id
    }
}

/// The stretch from `from` to before `to` of `all`, with what is true at its start.
fn part_of(all: &Input, from: Span, to: Span) -> Input {
    let mut start = all.start.clone();
    for moved in all.mouse.iter().filter(|own| i64::from(own.at) < from.0) {
        start.mouse[0] += i64::from(moved.x);
        start.mouse[1] += i64::from(moved.y);
        start.buttons = moved.buttons;
    }
    for own in all.keys.iter().filter(|own| i64::from(own.at) < from.0) {
        start.down.retain(|key| *key != own.key);
        match own.press {
            input::Press::Up => {}
            input::Press::Down => start.down.push(own.key),
            input::Press::Hidden => start.is_hidden = true,
            input::Press::Shown => start.is_hidden = false,
        }
    }
    for own in all.depth.iter().filter(|own| i64::from(own.at) < from.0) {
        if own.key == input::Depth::LIVE {
            start.is_deep = own.depth != 0;
            continue;
        }
        start.depth.retain(|(key, _)| *key != own.key);
        if own.depth != 0 {
            start.depth.push((own.key, own.depth));
        }
    }
    let is_in = |at: i32| (from.0..to.0).contains(&i64::from(at));
    Input {
        from,
        to,
        start,
        mouse: all.mouse.iter().filter(|own| is_in(own.at)).copied().collect(),
        keys: all.keys.iter().filter(|own| is_in(own.at)).copied().collect(),
        depth: all.depth.iter().filter(|own| is_in(own.at)).copied().collect(),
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
    asleep: Vec<(Time, Ticket)>,
    picked_folder: Option<String>,
    addon: PhantomData<T>,
}

impl<T: Addon> Default for TestApp<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// A library somebody can start with: clips with what an add-on wrote on them, and what the add-on
/// keeps beside. A demo writes both down; the add-on then finds them as its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub clips: Vec<Clip>,
    /// The add-on's saved values, by name.
    pub saved: Vec<(String, Blob)>,
}

/// The variable that names the folder of [`Shown::shot`].
#[doc(hidden)]
pub const SHOTS: &str = "BACKSPIN_SHOTS";

/// A view a test hands over to be drawn.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct Shot {
    pub place: Place,
    pub content: Content,
}

impl<T: Addon> TestApp<T> {
    pub fn new() -> Self {
        Self::named("test")
    }

    /// With the id the add-on has when it is installed, which stands before its facts.
    pub fn named(id: &str) -> Self {
        Self::with(id, Library::in_a_new_world(), |_| {})
    }

    /// An app in which something was there before the add-on ran for the first time.
    ///
    /// ```ignore
    /// let mut app = TestApp::<Organise>::before(|app| app.saved_before("Shelf", &old));
    /// ```
    pub fn before(prepare: impl FnOnce(&mut Self)) -> Self {
        Self::with("test", Library::in_a_new_world(), prepare)
    }

    /// An app whose library and saved values are there already, at a time.
    pub fn with_sample(id: &str, sample: Sample, now: Time) -> Self {
        Self::with(id, Library::in_a_new_world(), |app| {
            app.library.world.now.set(now);
            app.library.world.clips.replace(sample.clips);
            app.library.saved.borrow_mut().extend(sample.saved);
        })
    }

    /// The same app tomorrow: the add-on starts anew with what it saved, the library and the
    /// settings stay.
    #[must_use]
    pub fn started_again(self) -> Self {
        let library = Library::clone(&self.library);
        Self::with(&self.id.clone(), library, |_| {})
    }

    /// Another add-on in the same app: it has the same clips, the same game runs and it is as
    /// late. What it saves and its settings are its own.
    ///
    /// ```ignore
    /// let mut league = TestApp::<League>::named("league-of-legends");
    /// let mut recorder = league.beside::<RecordMatches>("record-matches");
    /// league.event(&source_said);
    /// league.meet(&mut recorder);                 // it hears that a match began
    /// assert!(recorder.holds(|op| matches!(op, Op::Recorder(_))));
    /// ```
    pub fn beside<U: Addon>(&self, id: &str) -> TestApp<U> {
        let library = Library { world: Rc::clone(&self.library.world), ..Library::default() };
        TestApp::with(id, library, |_| {})
    }

    /// Hands over what the two add-ons told and asked each other since the last time, until both
    /// are quiet: events the other listens to, calls of what it provides, clips it changed.
    pub fn meet<U: Addon>(&mut self, other: &mut TestApp<U>) {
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
        !is_quiet
    }

    fn hear_of_clips(&mut self) {
        if self.seen != self.library.world.changes.get() {
            self.tell(ToAddon::Changed(Changed::Clips(Vec::new())));
        }
    }

    fn with(id: &str, library: Library, prepare: impl FnOnce(&mut Self)) -> Self {
        let library = Rc::new(library);
        // It stays the current one: what a test asks for by itself (`inject`) is the last app's.
        let runtime = run::fresh();
        let mut own = Self {
            id: id.to_owned(),
            runtime,
            setup: Setup::default(),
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
        own.library.world.provided.borrow_mut().extend(own.setup.provides.iter().cloned());
        own.tell(ToAddon::Changed(Changed::Language));
        own
    }

    /// The user reads another language from now on: `app.speaks("de")`. Every view says its words
    /// anew, from the files in `locales`.
    pub fn speaks(&mut self, language: &str) {
        let language = if language == "en" { "" } else { language };
        self.library.world.language.replace(language.to_owned());
        self.tell(ToAddon::Changed(Changed::Language));
    }

    /// What `setup` says.
    pub fn setup(&self) -> Setup {
        self.setup.clone()
    }

    // What the app knows.

    /// Puts a clip into the library. One without an id or a time gets them.
    pub fn clip(&mut self, mut clip: Clip) -> ClipId {
        let mut clips = self.library.world.clips.borrow_mut();
        let count = clips.len() as u128 + 1;
        if clip.id == ClipId::default() {
            clip.id = ClipId(count);
        }
        if clip.created == Time::default() {
            clip.created = self.library.world.now.get();
        }
        let id = clip.id;
        clips.push(clip);
        drop(clips);
        self.library.world.changed();
        self.tell(ToAddon::Changed(Changed::Clips(vec![id])));
        id
    }

    /// The recorder saves a clip: it carries what the game says now, and the add-on hears of it.
    pub fn saves_clip(&mut self, mut clip: Clip) -> ClipId {
        let said = self.library.said.borrow().clone();
        clip.facts.extend(said);
        let id = self.clip(clip);
        self.event(&crate::event::ClipSaved(self.clip_now(id)));
        id
    }

    /// Something else changes a clip: the user, the app, another add-on.
    pub fn edit(&mut self, id: ClipId, change: impl Fn(&mut Clip)) {
        self.library.change(&[id], change);
        self.tell(ToAddon::Changed(Changed::Clips(vec![id])));
    }

    /// The clip as it is now.
    pub fn clip_now(&self, id: ClipId) -> Clip {
        let clips = self.library.world.clips.borrow();
        clips.iter().find(|clip| clip.id == id).cloned().unwrap_or_default()
    }

    /// Puts something an add-on knows on a clip.
    pub fn fact<F: Fact>(&mut self, clip: ClipId, by: &str, fact: &F) {
        let (key, value) = (format!("{by}/{}", F::NAME), Blob(encode(fact)));
        self.library.change(&[clip], |clip| {
            clip.facts.insert(key.clone(), value.clone());
        });
        self.tell(ToAddon::Changed(Changed::Clips(vec![clip])));
    }

    /// Sets the clock. What sleeps until then goes on.
    pub fn now(&mut self, now: Time) {
        while let Some((due, ticket)) = self.next_awake(now) {
            self.library.world.now.set(due);
            self.open.retain(|(own, _)| *own != ticket);
            self.asleep.retain(|(_, own)| *own != ticket);
            self.tell(ToAddon::Done { ticket, result: Ok(Blob::default()) });
        }
        self.library.world.now.set(now);
    }

    /// Lets time pass: `app.passes(mins(5))`. What sleeps wakes in its turn.
    pub fn passes(&mut self, span: Span) {
        self.now(self.library.world.now.get() + span);
    }

    fn next_awake(&self, until: Time) -> Option<(Time, Ticket)> {
        self.asleep.iter().copied().filter(|(due, _)| *due <= until).min()
    }

    /// How far this PC's clock is ahead of UTC, in minutes. It is not, until a test says so.
    pub fn ahead_of_utc(&mut self, minutes: i32) {
        self.library.world.offset.set(minutes);
    }

    /// Every clip there is, the newest first.
    pub fn library(&self) -> Vec<Clip> {
        self.library.find(&Query::default())
    }

    /// What the add-on saved under a name, a `Saved` under that of its type.
    pub fn saved<V: DeserializeOwned>(&self, name: &str) -> Option<V> {
        self.library.saved.borrow().get(name).and_then(|value| decode(&value.0).ok())
    }

    /// Something was saved under a name by an earlier version.
    pub fn saved_before(&mut self, name: &str, value: &impl Serialize) {
        self.library.saved.borrow_mut().insert(name.to_owned(), Blob(encode(value)));
    }

    pub fn settings<S: Settings>(&mut self, settings: &S) {
        let settings = Blob(encode(settings));
        self.library.note_texts(&settings, true);
        self.library.settings.borrow_mut().insert(None, settings);
        self.tell(ToAddon::Changed(Changed::Settings));
    }

    /// The user has entered this secret: `app.secret("webhook", "https://discord.com/api/x")`. An
    /// address in it has to be one the add-on may reach, as in the app.
    pub fn secret(&mut self, name: &str, value: &str) {
        self.library.give_secret(name, Some(value));
    }

    /// The next request is answered with this.
    pub fn answer_http(&mut self, status: u16, body: impl Into<Vec<u8>>) {
        let body = Blob(body.into());
        self.replies.push_back(HttpReply { status, headers: Vec::new(), body });
    }

    /// A file in a folder the add-on may read.
    pub fn file(&mut self, root: &str, path: &str, content: impl Into<Vec<u8>>) {
        let place = (root.to_owned(), path.to_owned());
        self.library.files.borrow_mut().insert(place, content.into());
    }

    /// What was recorded of the mouse and the keys in a clip, from its first to its last
    /// millisecond. The add-on finds it only with [`Permission::Input`].
    ///
    /// [`Permission::Input`]: backspin_contract::package::Permission::Input
    pub fn input(&mut self, clip: ClipId, about: input::About, whole: Input) {
        self.library.inputs.borrow_mut().insert(clip, (about, whole));
    }

    /// The sound of a clip's track, at 48,000 samples a second.
    pub fn sound(&mut self, clip: ClipId, track: Track, samples: Vec<f32>) {
        self.library.sounds.borrow_mut().push((clip, track, samples));
    }

    /// The sound of a clip's track: what a test gave it, or what the add-on wrote for a copy.
    pub fn sound_of(&self, clip: ClipId, track: Track) -> Vec<f32> {
        let sounds = self.library.sounds.borrow();
        let own = sounds.iter().find(|(id, own, _)| *id == clip && *own == track);
        own.map(|(_, _, samples)| samples.clone()).unwrap_or_default()
    }

    /// The folder the user picks when the add-on asks for one; until then they pick none.
    pub fn picks_folder(&mut self, folder: &str) {
        self.picked_folder = Some(folder.to_owned());
    }

    /// From here on these operations fail: `app.fails(|op| matches!(op, Op::Clips(_)))`.
    pub fn fails(&mut self, which: fn(&Op) -> bool) {
        self.refuses(which, FaultKind::Failed, "The test lets this fail");
    }

    /// The same for a reason the add-on tells apart: `Busy` while the user records.
    pub fn refuses(&mut self, which: impl Fn(&Op) -> bool + 'static, kind: FaultKind, text: &str) {
        self.refused.push((Box::new(which), Fault { kind, text: text.to_owned() }));
    }

    /// From here on these operations stay on their way, like a request to a slow server, until
    /// [`TestApp::goes_on`].
    ///
    /// ```ignore
    /// app.holds_up(|op| matches!(op, Op::Http(_)));
    /// app.page("song").click("Ask");
    /// assert!(app.page("song").sees("Asking .."));
    /// app.answer_http(200, SONG);
    /// app.goes_on();
    /// ```
    pub fn holds_up(&mut self, which: impl Fn(&Op) -> bool + 'static) {
        self.held_up.push(Box::new(which));
    }

    /// What was on its way is answered now, as the test says by now, and nothing is held up any
    /// more.
    pub fn goes_on(&mut self) {
        self.held_up.clear();
        let on_the_way = std::mem::take(&mut self.on_the_way);
        let ops: Vec<_> =
            self.open.extract_if(.., |(ticket, _)| on_the_way.contains(ticket)).collect();
        let mut next = VecDeque::new();
        for (ticket, op) in ops {
            self.answer(ticket, op, &mut next);
        }
        self.tell_all(next);
    }

    /// The user switches the add-on beside it off, also while it answers a call of this one.
    pub fn loses<U: Addon>(&mut self, other: TestApp<U>) {
        let gone = other.setup.provides.clone();
        drop(other);
        self.library.world.provided.borrow_mut().retain(|own| !gone.contains(own));
        let is_lost = |(_, interface): &mut (Ticket, String)| gone.contains(interface);
        let lost: Vec<_> = self.calls.extract_if(.., is_lost).collect();
        for (ticket, _) in lost {
            let text = "The add-on that does this stopped".to_owned();
            let result = Err(Fault { kind: FaultKind::Lost, text });
            self.tell(ToAddon::Done { ticket, result });
        }
    }

    /// The user, or another add-on, changes a clip.
    pub fn changes(&mut self, id: ClipId, change: impl Fn(&mut Clip)) {
        self.library.change(&[id], change);
        self.tell(ToAddon::Changed(Changed::Clips(vec![id])));
    }

    /// The clip of this title, to find one the add-on made.
    ///
    /// # Panics
    /// When there is none.
    pub fn titled(&self, title: &str) -> ClipId {
        let clips = self.library();
        let own = clips.iter().find(|clip| clip.title == title);
        own.unwrap_or_else(|| panic!("no clip is called `{title}`")).id
    }

    /// Something the add-on holds open ends by itself: an offer was fetched, the user stopped
    /// its recording.
    ///
    /// # Panics
    /// When it holds nothing like that.
    pub fn ends(&mut self, which: impl Fn(&Op) -> bool) {
        let at = self.open.iter().position(|(_, op)| which(op));
        let at = at.unwrap_or_else(|| panic!("nothing like that is open"));
        let (ticket, _) = self.open.remove(at);
        self.tell(ToAddon::Done { ticket, result: Ok(Blob::default()) });
    }

    /// The library as the add-on has made it.
    pub fn sample(&self) -> Sample {
        let saved = self.library.saved.borrow().clone().into_iter().collect();
        Sample { clips: self.library.world.clips.borrow().clone(), saved }
    }

    /// What the user was asked so far: the titles of [`crate::app::confirm`], and the app's own
    /// question before clips go to a new place, `May clips go to {webhook}?`.
    pub fn questions(&self) -> &[String] {
        &self.questions
    }

    /// The user says no to every question from here on.
    pub fn says_no(&mut self) {
        self.says_no = true;
    }

    /// How the add-on's storage does, as [`crate::storage::state`] says it.
    pub fn storage_does(&mut self, state: StorageState) {
        *self.library.storage.borrow_mut() = Some(Box::new(state));
        self.tell(ToAddon::Changed(Changed::Storage));
    }

    /// Where the add-on's clips go; `None` while it is not set up.
    pub fn storage(&mut self) -> Option<Storage> {
        match self.look(&Place::Storage, Subject::None) {
            Content::Storage(own) => Some(*own),
            _ => None,
        }
    }

    // What happens.

    pub fn event(&mut self, event: &impl Event) {
        let (topic, data) = (topic_of(event), event.write());
        self.tell(ToAddon::Event { topic, data });
    }

    /// What another add-on does with this one, over an interface it provides.
    ///
    /// ```ignore
    /// app.other(Tags.add(vec![clip], vec!["ace".into()])).unwrap();
    /// ```
    ///
    /// # Panics
    /// When it waits for something that never comes.
    pub fn other<R: 'static>(
        &mut self,
        work: impl Future<Output = crate::Result<R>> + 'static,
    ) -> crate::Result<R> {
        let result = Rc::new(RefCell::new(None));
        let put = Rc::clone(&result);
        let work = async move {
            *put.borrow_mut() = Some(work.await);
            Ok(())
        };
        let entered = run::enter(&self.runtime);
        run::spawn("other", Some(Box::pin(work)));
        drop(entered);
        self.go_on();
        let result = result.borrow_mut().take();
        result.unwrap_or_else(|| panic!("the other add-on still waits"))
    }

    /// A game closes while its last clips are still being written: it runs no more, and that it
    /// ended is told at [`TestApp::game_ends`]. The user can start it again before that.
    ///
    /// # Panics
    /// When the game does not run.
    pub fn game_closes(&mut self, game: &str) {
        let now = self.library.world.now.get();
        let mut running = self.library.world.running.borrow_mut();
        let own = running.iter_mut().find(|run| run.game == game && run.ended == Time::default());
        own.unwrap_or_else(|| panic!("`{game}` does not run")).ended = now;
        drop(running);
        self.tell(ToAddon::Changed(Changed::Running));
    }

    /// The end of a game is told: of the run that closed before ([`TestApp::game_closes`]), else
    /// of the one that runs, which closes with this.
    ///
    /// # Panics
    /// When the game does not run.
    pub fn game_ends(&mut self, game: &str) {
        let mut run = {
            let mut running = self.library.world.running.borrow_mut();
            let closed = |run: &GameRun| run.game == game && run.ended != Time::default();
            let at = running.iter().position(closed);
            let at = at.or_else(|| running.iter().position(|run| run.game == game));
            running.remove(at.unwrap_or_else(|| panic!("`{game}` does not run")))
        };
        if run.ended == Time::default() {
            run.ended = self.library.world.now.get();
        }
        self.event(&crate::event::GameEnded(run));
        self.tell(ToAddon::Changed(Changed::Running));
    }

    /// Does something with the add-on itself that no place leads to, or looks at what it holds:
    /// `app.addon(|own| own.count.get())`.
    pub fn addon<R>(&mut self, use_it: impl FnOnce(&T) -> R) -> R {
        let entered = run::enter(&self.runtime);
        let result = use_it(&crate::inject::<T>());
        drop(entered);
        self.go_on();
        result
    }

    /// Takes what was asked for outside a message.
    fn go_on(&mut self) {
        let entered = run::enter(&self.runtime);
        let answers = run::go_on();
        drop(entered);
        let mut next = VecDeque::new();
        for answer in answers {
            self.take(answer, &mut next);
        }
        self.tell_all(next);
    }

    pub fn game_starts(&mut self, game: &str) {
        self.runs += 1;
        let (game, game_name) = (game.to_owned(), game.to_owned());
        let started = self.library.world.now.get();
        let run = GameRun { id: RunId(self.runs), game, game_name, started, ..GameRun::default() };
        self.library.world.running.borrow_mut().insert(0, run.clone());
        self.event(&crate::event::GameStarted(run));
        self.tell(ToAddon::Changed(Changed::Running));
    }

    /// Picks an entry of a clip's menu, a command, a tool, by its title.
    ///
    /// # Panics
    /// When the add-on has none of that title.
    pub fn pick(&mut self, title: &str, clips: impl IntoIterator<Item = ClipId>) {
        let own = self
            .setup
            .contributions
            .iter()
            .find(|own| own.does == Does::Runs && own.title == title);
        let own = own.unwrap_or_else(|| panic!("`setup` adds nothing called `{title}` to pick"));
        let clips: Vec<Clip> = clips.into_iter().map(|id| self.clip_now(id)).collect();
        let subject = if clips.is_empty() { Subject::None } else { Subject::Clips(clips) };
        let contribution = own.id.clone();
        self.tell(ToAddon::Run { contribution, subject });
    }

    /// Picks an entry from a menu the add-on makes for these clips (`clip_entries`).
    ///
    /// # Panics
    /// When it shows none of that name.
    pub fn pick_entry(&mut self, label: &str, clips: impl IntoIterator<Item = ClipId>) {
        let (view, menu) = self.clip_menu(clips);
        self.choose(view, &menu, label);
    }

    /// The words of the menu the add-on makes for these clips; a submenu says its own.
    pub fn entries(&mut self, clips: impl IntoIterator<Item = ClipId>) -> Vec<String> {
        self.clip_menu(clips).1.into_iter().map(|entry| entry.label).collect()
    }

    fn clip_menu(&mut self, clips: impl IntoIterator<Item = ClipId>) -> (ViewId, Vec<MenuEntry>) {
        let clips = clips.into_iter().map(|id| self.clip_now(id)).collect();
        let view = self.show(&Place::ClipMenu, None, Subject::Clips(clips));
        let menu = match self.shown.get(&view) {
            Some((_, Content::Menu(entries))) => entries.clone(),
            _ => Vec::new(),
        };
        (view, menu)
    }

    /// Picks an entry from the menu of a group on the wall.
    ///
    /// # Panics
    /// When there is no such group or entry.
    pub fn pick_in_group(&mut self, game: &str, key: &str, label: &str) {
        let view = self.show(&Place::Wall, None, self.on_the_wall(game));
        let menu = match self.shown.get(&view) {
            Some((_, Content::Groups(groups))) => {
                groups.iter().find(|group| group.key == key).map(|group| group.menu.clone())
            }
            _ => None,
        };
        self.choose(view, &menu.unwrap_or_else(|| panic!("no group `{key}`")), label);
    }

    fn choose(&mut self, view: ViewId, menu: &[MenuEntry], label: &str) {
        let action = entry(menu, label);
        let action = action.unwrap_or_else(|| panic!("no entry `{label}` to pick"));
        let revision = self.shown.get(&view).map_or(0, |(revision, _)| *revision);
        self.tell(ToAddon::Act { view, revision, action, value: Value::None });
    }

    /// Uses a button above the wall while it shows these clips, narrowed so.
    ///
    /// # Panics
    /// When the add-on has none of that title, or the app would not show it: it needs a filter.
    pub fn use_tool(
        &mut self,
        title: &str,
        filter: WallFilter,
        clips: impl IntoIterator<Item = ClipId>,
    ) {
        let setup = self.setup();
        let is_it = |own: &&Contribution| own.place == Place::WallTool && own.title == title;
        let own = setup.contributions.iter().find(is_it);
        let own = own.unwrap_or_else(|| panic!("`setup` adds no tool called `{title}`"));
        let is_there = !own.needs_filter || filter != WallFilter::default();
        assert!(is_there, "`{title}` is not there without a filter");
        let clips = clips.into_iter().map(|id| self.clip_now(id)).collect();
        let subject = Subject::Wall { clips, filter };
        self.tell(ToAddon::Run { contribution: own.id.clone(), subject });
    }

    fn show(&mut self, place: &Place, title: Option<&str>, subject: Subject) -> ViewId {
        let own = self.setup.contributions.iter().find(|own| {
            own.place == *place && title.is_none_or(|title| own.title == title || own.id == title)
        });
        let own = own.unwrap_or_else(|| panic!("`setup` adds nothing to {place:?} {title:?}"));
        let contribution = own.id.clone();
        self.open_view(contribution, subject)
    }

    fn open_view(&mut self, contribution: String, subject: Subject) -> ViewId {
        self.views += 1;
        let view = ViewId(self.views);
        self.subjects.insert(view, (contribution.clone(), subject.clone()));
        self.tell(ToAddon::Show { view, contribution, subject });
        view
    }

    /// Shows a place, takes what it says and closes it again.
    fn look(&mut self, place: &Place, subject: Subject) -> Content {
        self.look_at(place, None, subject)
    }

    fn look_at(&mut self, place: &Place, title: Option<&str>, subject: Subject) -> Content {
        let view = self.show(place, title, subject);
        let content = self.shown.remove(&view).map(|(_, content)| content);
        self.subjects.remove(&view);
        self.tell(ToAddon::Hide(view));
        content.unwrap_or_default()
    }

    /// What is on the screen gets its clips as they are now, as the app does it.
    fn fresh_subjects(&mut self, next: &mut VecDeque<ToAddon>) {
        let library = Rc::clone(&self.library);
        let now = |clip: &Clip| {
            library.world.clips.borrow().iter().find(|own| own.id == clip.id).cloned()
        };
        for (view, (contribution, subject)) in &mut self.subjects {
            let new = match &*subject {
                Subject::Clip(clip) => now(clip).map(|clip| Subject::Clip(Box::new(clip))),
                Subject::Clips(clips) => {
                    Some(Subject::Clips(clips.iter().filter_map(now).collect()))
                }
                Subject::Library { game, .. } => {
                    let query = Query { game: Some(game.clone()), ..Query::default() };
                    Some(Subject::Library { game: game.clone(), clips: library.find(&query) })
                }
                _ => None,
            };
            if let Some(new) = new.filter(|new| new != subject) {
                *subject = new.clone();
                let (view, contribution) = (*view, contribution.clone());
                next.push_back(ToAddon::Show { view, contribution, subject: new });
            }
        }
    }

    /// Opens a page by its id or its title.
    pub fn page(&mut self, id: &str) -> Shown<'_, T> {
        let view = self.show(&Place::Page, Some(id), Subject::None);
        Shown { app: self, view }
    }

    /// Opens a page of the settings the add-on draws itself, by its title.
    pub fn settings_page(&mut self, title: &str) -> Shown<'_, T> {
        let view = self.show(&Place::Settings, Some(title), Subject::None);
        Shown { app: self, view }
    }

    /// Opens a clip in the player and looks at the panel beside it.
    pub fn player_panel(&mut self, clip: ClipId) -> Shown<'_, T> {
        let clip = Box::new(self.clip_now(clip));
        self.place(&Place::PlayerPanel, Subject::Clip(clip))
    }

    /// Looks at what stands in the details of a clip beside the wall.
    pub fn clip_details(&mut self, clip: ClipId) -> Shown<'_, T> {
        let clip = Box::new(self.clip_now(clip));
        self.place(&Place::Details, Subject::Clip(clip))
    }

    /// Whether the page is in the navigation now ([`crate::setup::AddedPage::when`]).
    pub fn has_page(&mut self, id: &str) -> bool {
        let view = self.show(&Place::Page, Some(id), Subject::Whether);
        !matches!(self.shown.get(&view), Some((_, Content::Nothing)))
    }

    /// Any other place that shows a view:
    /// `app.place(&Place::GameSettings, Subject::Game("cs2".into()))`.
    pub fn place(&mut self, place: &Place, subject: Subject) -> Shown<'_, T> {
        let view = self.show(place, None, subject);
        Shown { app: self, view }
    }

    /// What this add-on puts into the places that `view` of another one opens; `None` where it
    /// draws nothing.
    ///
    /// ```ignore
    /// let page = league.page("matches").tree().clone();
    /// assert!(tips.fills(&page).unwrap().sees("Buy boots"));
    /// ```
    pub fn fills(&mut self, view: &Node) -> Option<Shown<'_, T>> {
        let setup = self.setup();
        let filled = regions(view).into_iter().find(|(name, _)| {
            setup.contributions.iter().any(|own| own.place == Place::Region((*name).clone()))
        });
        let (name, about) = filled?;
        let (place, about) = (Place::Region(name.clone()), Subject::Own(about.clone()));
        let view = self.show(&place, None, about);
        let draws = matches!(self.shown.get(&view), Some((_, Content::View(_))));
        draws.then_some(Shown { app: self, view })
    }

    /// The sheet that is open.
    ///
    /// # Panics
    /// When none is.
    pub fn sheet(&mut self) -> Shown<'_, T> {
        let open = self.open.iter().rev().find_map(|(_, op)| match op {
            Op::Sheet { id, .. } => Some(id.clone()),
            _ => None,
        });
        let contribution = open.unwrap_or_else(|| panic!("no sheet is open"));
        let view = self.open_view(contribution, Subject::None);
        Shown { app: self, view }
    }

    /// The user closes the sheet.
    pub fn close_sheet(&mut self) {
        let at = self.open.iter().rposition(|(_, op)| matches!(op, Op::Sheet { .. }));
        if let Some(at) = at {
            let (ticket, _) = self.open.remove(at);
            self.tell(ToAddon::Done { ticket, result: Ok(Blob::default()) });
        }
    }

    /// How the clips of a game stand on the wall.
    pub fn wall(&mut self, game: &str) -> Vec<Group> {
        let walls = self.setup.contributions.iter().filter(|own| own.place == Place::Wall);
        let fits = walls.filter(|own| own.game.as_deref().is_none_or(|own| own == game));
        // One for this game alone goes before one for every game.
        let own = fits.max_by_key(|own| own.game.is_some()).map(|own| own.id.clone());
        self.wall_as(&own.unwrap_or_else(|| panic!("`setup` arranges no wall of `{game}`")), game)
    }

    /// The same with an arrangement picked by its title.
    pub fn wall_as(&mut self, title: &str, game: &str) -> Vec<Group> {
        match self.look_at(&Place::Wall, Some(title), self.on_the_wall(game)) {
            Content::Groups(groups) => groups,
            _ => Vec::new(),
        }
    }

    /// What stands over `clips` where they are not the whole of their group.
    pub fn wall_part(&mut self, clips: impl IntoIterator<Item = ClipId>) -> Vec<Group> {
        let clips = clips.into_iter().map(|clip| self.clip_now(clip)).collect();
        match self.look(&Place::Wall, Subject::Clips(clips)) {
            Content::Groups(groups) => groups,
            _ => Vec::new(),
        }
    }

    fn on_the_wall(&self, game: &str) -> Subject {
        let clips = self.library.find(&Query { game: Some(game.to_owned()), ..Query::default() });
        Subject::Library { game: game.to_owned(), clips }
    }

    /// What the add-on says on a clip's card.
    pub fn card(&mut self, clip: ClipId) -> Option<Card> {
        let subject = Subject::Clips(vec![self.clip_now(clip)]);
        match self.look(&Place::Card, subject) {
            Content::Cards(cards) => cards.into_iter().next(),
            _ => None,
        }
    }

    /// The moments the add-on puts on a clip's timeline.
    pub fn moments(&mut self, clip: ClipId) -> Vec<Mark> {
        let subject = Subject::Clip(Box::new(self.clip_now(clip)));
        match self.look(&Place::Moments, subject) {
            Content::Marks(marks) => marks,
            _ => Vec::new(),
        }
    }

    /// The marks in the lane of this title under a clip's timeline.
    pub fn lane(&mut self, title: &str, clip: ClipId) -> Vec<Mark> {
        let subject = Subject::Clip(Box::new(self.clip_now(clip)));
        match self.look_at(&Place::Lane, Some(title), subject) {
            Content::Marks(marks) => marks,
            _ => Vec::new(),
        }
    }

    /// Frames of an overlay.
    pub fn frames(&mut self, subject: Subject) -> Vec<Drawing> {
        match self.look(&Place::Overlay, subject) {
            Content::Frames(frames) => frames,
            _ => Vec::new(),
        }
    }

    // What came of it.

    /// Everything the add-on asked the app to do.
    pub fn did(&self) -> &[Op] {
        &self.did
    }

    /// The clip the add-on opened last.
    pub fn opened_clip(&self) -> Option<ClipId> {
        self.did.iter().rev().find_map(|op| match op {
            Op::Open(Target::Clip { clip, .. }) => Some(*clip),
            _ => None,
        })
    }

    pub fn requests(&self) -> Vec<&HttpRequest> {
        let requests = self.did.iter().filter_map(|op| match op {
            Op::Http(own) => Some(own),
            _ => None,
        });
        requests.collect()
    }

    /// The videos it had made.
    pub fn videos(&self) -> Vec<&Compose> {
        let videos = self.did.iter().filter_map(|op| match op {
            Op::Media(MediaOp::Compose(own)) => Some(own),
            _ => None,
        });
        videos.collect()
    }

    /// What the user was told went wrong.
    pub fn failed(&self) -> &[String] {
        self.looked_at[0].set(self.failed.len());
        &self.failed
    }

    /// The same errors with everything that led to them, as the log and `backspin dev` say them.
    pub fn details(&self) -> &[String] {
        self.looked_at[0].set(self.failed.len());
        &self.details
    }

    /// The log: warnings of the SDK stand here too.
    pub fn logged(&self) -> &[(Level, String)] {
        self.looked_at[1].set(self.logged.len());
        &self.logged
    }

    /// Whether it holds something open: a job, an offer, a recording, or a request that is still on
    /// its way.
    pub fn holds(&self, fits: impl Fn(&Op) -> bool) -> bool {
        self.open.iter().any(|(_, op)| fits(op))
    }

    /// The user stops the job of this title in the activity list.
    pub fn stops_job(&mut self, title: &str) {
        let is_it = |op: &Op| matches!(op, Op::Job { title: own } if own == title);
        let at = self.open.iter().position(|(_, op)| is_it(op));
        let (ticket, _) = self.open.remove(at.unwrap_or_else(|| panic!("no job `{title}` runs")));
        let text = "The user stopped it".to_owned();
        let result = Err(Fault { kind: FaultKind::Declined, text });
        self.tell(ToAddon::Done { ticket, result });
    }

    /// The events it told others, as `E`.
    pub fn published<E: Event>(&self) -> Vec<E> {
        let _entered = run::enter(&self.runtime);
        let own = self.published.iter().filter(|(topic, _)| topic == E::TOPIC);
        own.filter_map(|(_, data)| E::read(data)).collect()
    }

    fn tell(&mut self, message: ToAddon) {
        self.tell_all(VecDeque::from([message]));
    }

    fn tell_all(&mut self, mut next: VecDeque<ToAddon>) {
        while let Some(message) = next.pop_front() {
            if let ToAddon::Changed(Changed::Clips(_)) = &message {
                self.seen = self.library.world.changes.get();
                self.fresh_subjects(&mut next);
            }
            let entered = run::enter(&self.runtime);
            let answers = run::handle(message);
            drop(entered);
            for answer in answers {
                self.take(answer, &mut next);
            }
        }
    }

    fn take(&mut self, answer: FromAddon, next: &mut VecDeque<ToAddon>) {
        match answer {
            // Looks as before.
            FromAddon::Shown { view, revision, content } if content.0.is_empty() => {
                if let Some((own, _)) = self.shown.get_mut(&view) {
                    *own = revision;
                }
            }
            FromAddon::Shown { view, revision, content } => match decode(&content.0) {
                Ok(content) => {
                    self.shown.insert(view, (revision, content));
                }
                Err(error) => self.logged.push((Level::Error, error.to_string())),
            },
            FromAddon::Do { ticket, op } => self.work(ticket, op, next),
            FromAddon::Cancel(ticket) => {
                self.open.retain(|(own, _)| *own != ticket);
                self.asleep.retain(|(_, own)| *own != ticket);
            }
            FromAddon::Publish { topic, data } => self.published.push((topic, data)),
            FromAddon::Failed { text, detail, .. } => {
                self.failed.push(text);
                self.details.push(detail);
            }
            FromAddon::Log { level, text } => self.logged.push((level, text)),
            FromAddon::Returned { call, result } if call & FOREIGN != 0 => {
                self.returned.push((call, result));
            }
            // A call of its own has the number of the ticket that made it.
            FromAddon::Returned { call, result } => {
                next.push_back(ToAddon::Done { ticket: Ticket(call), result });
            }
            FromAddon::Setup(_) => {}
        }
    }

    /// Asks what the app asks before it does this. Clips, and whatever an add-on says that heard or
    /// saw the user, go to a new place only after a yes, which holds until the address or a secret in
    /// it changes.
    fn ask_user(&mut self, op: &Op) -> Result<(), Fault> {
        let is_told = op.needs(self.library.knows_user.get()).contains(&Permission::SendClips);
        let bare = |page: &str| page.split(['?', '#']).next().unwrap_or_default().to_owned();
        let goes = match op {
            Op::Http(request) => Some((self.library.destination(request), request.url.as_str())),
            Op::SignIn(own) => Some((bare(&own.page), own.page.as_str())),
            _ => op.opens_address().map(|page| (bare(page), page)),
        };
        if let Some((place, to)) = goes.filter(|_| is_told) {
            if !self.destinations.contains(&place) {
                self.questions.push(format!("May clips go to {to}?"));
                match self.users_word() {
                    Ok(()) => _ = self.destinations.insert(place),
                    // The app says its words, without the button.
                    Err(_) if matches!(op, Op::Tell { .. }) => {}
                    Err(no) => return Err(no),
                }
            }
            return Ok(());
        }
        match op {
            Op::Confirm { title, .. } => {
                self.questions.push(title.clone());
                self.users_word()
            }
            Op::SignIn(_) | Op::AskSecret { .. } => self.users_word(),
            _ => Ok(()),
        }
    }

    fn users_word(&self) -> Result<(), Fault> {
        if self.says_no {
            let text = "The user said no".to_owned();
            return Err(Fault { kind: FaultKind::Declined, text });
        }
        Ok(())
    }

    fn work(&mut self, ticket: Ticket, op: Op, next: &mut VecDeque<ToAddon>) {
        self.did.push(op.clone());
        if self.held_up.iter().any(|own| own(&op)) {
            self.on_the_way.insert(ticket);
            return self.open.push((ticket, op));
        }
        self.answer(ticket, op, next);
    }

    fn answer(&mut self, ticket: Ticket, op: Op, next: &mut VecDeque<ToAddon>) {
        if let Some(fault) = self.fault(&op) {
            return next.push_back(ToAddon::Done { ticket, result: Err(fault) });
        }
        if let Err(fault) = self.ask_user(&op) {
            return next.push_back(ToAddon::Done { ticket, result: Err(fault) });
        }
        let mut progress = |data: Blob| next.push_back(ToAddon::Progress { ticket, data });
        let result = match &op {
            Op::Job { .. } | Op::Sheet { .. } => return self.open.push((ticket, op)),
            Op::Offer { .. } => {
                let url = "http://192.168.0.2:8080/clip".to_owned();
                progress(answer::OFFER.write(&Offer { url }));
                return self.open.push((ticket, op));
            }
            Op::Recorder(RecorderOp::Record { .. }) => {
                progress(answer::RECORDS.write(&true));
                return self.open.push((ticket, op));
            }
            Op::Sleep(span) => {
                self.asleep.push((self.library.world.now.get() + *span, ticket));
                return self.open.push((ticket, op));
            }
            Op::Http(_) => {
                self.replies.pop_front().map(|own| answer::REPLY.write(&own)).ok_or_else(|| {
                    let text = "The test has no answer for this request".to_owned();
                    Fault { kind: FaultKind::Unreachable, text }
                })
            }
            Op::PickFolder { .. } => {
                Ok(answer::FOLDER.write(&self.picked_folder.clone().filter(|_| !self.says_no)))
            }
            Op::Media(op) => Ok(self.media(op)),
            // What lies there has the clip's own number; no clip here is one of another PC.
            Op::Storage(StorageOp::Publish { clip, .. }) => {
                Ok(answer::PUBLISHED.write(&Published {
                    video: format!("video-{}", clip.0),
                    length: self.clip_now(*clip).length,
                    ..Published::default()
                }))
            }
            Op::Storage(StorageOp::ClipsOf(_)) => Ok(answer::CLIPS_OF.write(&Vec::new())),
            Op::Storage(StorageOp::BringBack) => Ok(answer::COUNT.write(&0)),
            Op::ReadFile { root, path } => {
                let files = self.library.files.borrow();
                let file = files.get(&(root.clone(), path.clone()));
                let file = file.map(|bytes| answer::FILE.write(&Blob(bytes.clone())));
                file.ok_or_else(|| missing(path))
            }
            Op::ListFiles { root, path } => {
                let files = self.library.files.borrow();
                let below = format!("{}/", path.trim_end_matches('/'));
                let names = files.keys().filter(|(own, _)| own == root).filter_map(|(_, file)| {
                    let name =
                        if path.is_empty() { Some(&**file) } else { file.strip_prefix(&below) };
                    name?.split('/').next()
                });
                let names: BTreeSet<_> = names.map(str::to_owned).collect();
                Ok(answer::NAMES.write(&names.into_iter().collect()))
            }
            Op::Call { interface, method, args, shape } => {
                if !self.setup.provides.contains(interface) {
                    // It waits for the two to meet.
                    if self.library.world.provided.borrow().contains(interface) {
                        return self.open.push((ticket, op));
                    }
                    let result = Err(missing(interface));
                    return next.push_back(ToAddon::Done { ticket, result });
                }
                return next.push_back(ToAddon::Call {
                    call: ticket.0,
                    interface: interface.clone(),
                    method: method.clone(),
                    args: args.clone(),
                    shape: *shape,
                });
            }
            _ => Ok(self.change(&op, next)),
        };
        next.push_back(ToAddon::Done { ticket, result });
    }

    fn media(&self, op: &MediaOp) -> Blob {
        let library = &self.library;
        match op {
            MediaOp::Compose(own) => {
                let length = own.parts.iter().map(|part| part.to - part.from).sum::<Span>();
                let length = own.cover.as_ref().map_or(length, |cover| length + cover.length);
                let (title, game) = (own.title.clone(), own.game.clone());
                answer::CLIP.write(&library.world.make(Clip {
                    title,
                    game,
                    length,
                    ..Clip::default()
                }))
            }
            MediaOp::Portable { .. } => {
                answer::MEDIA.write(&Media::Temp("portable.mp4".to_owned()))
            }
            MediaOp::ReadSound { clip, track, from, count } => {
                answer::SOUND.write(&library.sound(*clip, *track, *from, *count))
            }
            MediaOp::WriteSound { from, samples, .. } => {
                library.write_sound(*from, samples);
                answer::nothing()
            }
            MediaOp::CopyWithSound { clip, track, title } => {
                let id = library.world.make(Clip { title: title.clone(), ..self.clip_now(*clip) });
                library.sounds.borrow_mut().push((id, *track, library.written.take()));
                answer::CLIP.write(&id)
            }
            MediaOp::Draw { .. } | MediaOp::GiveBack { .. } => answer::nothing(),
        }
    }

    /// Why the app would not do it: the test said so, or `setup` asks for no permission.
    fn fault(&self, op: &Op) -> Option<Fault> {
        if let Some((_, fault)) = self.refused.iter().find(|(which, _)| which(op)) {
            return Some(fault.clone());
        }
        let not_allowed = |text| Some(Fault { kind: FaultKind::NotAllowed, text });
        if let Some(key) = self.changes_entered(op) {
            return not_allowed(format!("`{key}` is an address only the user enters"));
        }
        let wishes = &self.setup.permissions;
        let may = |asked: &Permission| wishes.iter().any(|wish| wish.permission.covers(asked));
        let knows_user = &self.library.knows_user;
        let needs = op.needs(knows_user.get());
        if let Some(lacks) = needs.iter().find(|own| !may(own)) {
            return not_allowed(lacks.missing());
        }
        knows_user.set(knows_user.get() || needs.iter().any(Permission::tells_of_user));
        match op {
            Op::Http(request) => self.library.may_reach(request).err(),
            _ => None,
        }
    }

    /// The address of the user's own that `op` would change.
    fn changes_entered(&self, op: &Op) -> Option<String> {
        let settings = self.library.settings.borrow();
        let now = match op {
            Op::SaveSettings { game: Some(game), .. } => settings.get(&Some(game.clone())),
            _ => None,
        };
        let now = now.or_else(|| settings.get(&None));
        self.setup.changes_entered(op, now).map(str::to_owned)
    }

    /// Does what only changes the test's own library.
    fn change(&mut self, op: &Op, next: &mut VecDeque<ToAddon>) -> Blob {
        let library = &self.library;
        match op {
            Op::Save { name, value } => {
                let mut saved = library.saved.borrow_mut();
                put(&mut saved, name, value);
            }
            Op::SaveSettings { game, value } => {
                if game.is_none() {
                    library.note_texts(value, false);
                }
                library.settings.borrow_mut().insert(game.clone(), value.clone());
                next.push_back(ToAddon::Changed(Changed::Settings));
            }
            Op::AskSecret { name } => {
                library.give_secret(name, None);
                next.push_back(ToAddon::Changed(Changed::Settings));
            }
            Op::SignIn(SignIn { secret, .. }) => {
                library.give_secret(secret, Some("the token of the hour"));
                next.push_back(ToAddon::Changed(Changed::Settings));
            }
            Op::SignOut { secret: name } | Op::ForgetSecret { name } => {
                library.secrets.borrow_mut().remove(name);
                library.entered.borrow_mut().remove(name);
                next.push_back(ToAddon::Changed(Changed::Settings));
            }
            Op::Clips(op) => {
                match op {
                    ClipOp::Tag { clips, add, remove } => library.change(clips, |clip| {
                        clip.tags.retain(|tag| !remove.contains(tag) && !add.contains(tag));
                        clip.tags.extend(add.iter().cloned());
                    }),
                    ClipOp::SetTitle { clip, title } => {
                        library.change(&[*clip], |clip| title.clone_into(&mut clip.title));
                    }
                    ClipOp::SetFavourite { clips, is_on } => {
                        library.change(clips, |clip| clip.favourite = *is_on);
                    }
                    ClipOp::SetFacts { name, values } => {
                        let key = format!("{}/{name}", self.id);
                        for (clip, value) in values {
                            library.change(&[*clip], |clip| put(&mut clip.facts, &key, value));
                        }
                    }
                    ClipOp::Delete(clips) => {
                        library.world.clips.borrow_mut().retain(|clip| !clips.contains(&clip.id));
                        library.world.changed();
                    }
                    ClipOp::SetPicture { .. } => {}
                }
                next.push_back(ToAddon::Changed(Changed::Clips(Vec::new())));
            }
            Op::Recorder(RecorderOp::Now { name, value }) => {
                let key = format!("{}/{name}", self.id);
                let mut said = library.said.borrow_mut();
                put(&mut said, &key, value);
            }
            Op::CloseSheet { id } => {
                let is_it = |own: &Op| matches!(own, Op::Sheet { id: own, .. } if own == id);
                if let Some(at) = self.open.iter().position(|(_, op)| is_it(op)) {
                    let (ticket, _) = self.open.remove(at);
                    next.push_back(ToAddon::Done { ticket, result: Ok(Blob::default()) });
                }
            }
            _ => {}
        }
        answer::nothing()
    }
}

impl<T> TestApp<T> {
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
        assert!(
            unseen.is_empty() || std::thread::panicking(),
            "the test ended without a look at what went wrong:\n  {}",
            unseen.join("\n  ")
        );
    }
}

fn missing(what: &str) -> Fault {
    Fault { kind: FaultKind::Missing, text: format!("There is no `{what}`") }
}

fn topic_of<E: Event>(_: &E) -> String {
    E::TOPIC.to_owned()
}

/// What an empty place shows.
static NOTHING: LazyLock<Node> = LazyLock::new(Node::default);

/// A view that is open.
pub struct Shown<'a, T> {
    app: &'a mut TestApp<T>,
    view: ViewId,
}

impl<T: Addon> Shown<'_, T> {
    /// The tree as the app has it now.
    ///
    /// # Panics
    /// When the place shows no view.
    pub fn tree(&self) -> &Node {
        match self.app.shown.get(&self.view) {
            Some((_, Content::View(node))) => node,
            Some((_, Content::Nothing)) => &NOTHING,
            other => panic!("no view is shown here: {other:?}"),
        }
    }

    /// Its words from top to bottom, one text to a line.
    pub fn text(&self) -> String {
        self.tree().words().join("\n")
    }

    /// Whether the add-on shows nothing here.
    pub fn is_empty(&self) -> bool {
        matches!(self.app.shown.get(&self.view), Some((_, Content::Nothing)))
    }

    /// Hands the view over to `backspin shot`, which makes a picture of it; in any other test run
    /// this does nothing.
    ///
    /// ```ignore
    /// app.page("week").shot("a full week");
    /// ```
    ///
    /// # Panics
    /// When the picture's place cannot be written.
    pub fn shot(&self, name: &str) -> &Self {
        if let Some(folder) = std::env::var_os(SHOTS) {
            let folder = std::path::PathBuf::from(folder);
            let contribution = self.app.subjects.get(&self.view).map(|(own, _)| own);
            let mut added = self.app.setup.contributions.iter();
            let own = added.find(|own| Some(&own.id) == contribution);
            let place = own.map_or(Place::Page, |own| own.place.clone());
            let shot = Shot { place, content: Content::View(self.tree().clone()) };
            let written = std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(folder.join(format!("{name}.view")), encode(&shot)));
            written.unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
        }
        self
    }

    /// Something happens elsewhere while the view stays open.
    pub fn outside(&mut self, happens: impl FnOnce(&mut TestApp<T>)) -> &mut Self {
        happens(self.app);
        self
    }

    /// Whether these words stand in it.
    pub fn sees(&self, words: &str) -> bool {
        self.tree().words().iter().any(|own| own.contains(words))
    }

    /// What is called so: a line, a button, a text; its hint counts as its name too.
    ///
    /// # Panics
    /// When nothing is.
    pub fn node(&self, name: &str) -> &Node {
        named(self.tree(), name).unwrap_or_else(|| panic!("nothing is called `{name}`"))
    }

    /// Clicks what is called so, a button, a line, an entry.
    ///
    /// # Panics
    /// When nothing of that name can be clicked.
    pub fn click(&mut self, name: &str) -> &mut Self {
        self.does(name, On::Click, Value::None)
    }

    /// Clicks an entry or a button that belongs to what is called `name`: `Delete` of a line.
    ///
    /// # Panics
    /// When it has none.
    pub fn click_in(&mut self, name: &str, what: &str) -> &mut Self {
        let action = find(self.node(name), what, On::Click);
        let action = action.unwrap_or_else(|| panic!("`{name}` has no `{what}` to click"));
        self.act(action, Value::None)
    }

    /// Does anything a user can do to what is called so.
    ///
    /// # Panics
    /// When it cannot be done to it.
    pub fn does(&mut self, name: &str, on: On, value: Value) -> &mut Self {
        let action = find(self.tree(), name, on);
        let action = action.unwrap_or_else(|| panic!("nothing called `{name}` answers {on:?}"));
        self.act(action, value)
    }

    /// Drops clips on what is called so.
    ///
    /// # Panics
    /// When it takes none.
    pub fn drop_clips(&mut self, name: &str, clips: impl IntoIterator<Item = ClipId>) -> &mut Self {
        let takes = self.node(name).look.takes.as_ref();
        assert!(takes.is_some_and(|own| !own.clips.is_empty()), "`{name}` takes no clips");
        let dropped = view::Drop { clips: clips.into_iter().collect(), ..view::Drop::default() };
        self.does(name, On::Drop, Value::Drop(dropped))
    }

    /// Drags what is called `item` onto, before or after what is called `name`. When that refuses
    /// it, nothing happens and why comes back.
    ///
    /// # Panics
    /// When the one cannot be dragged or the other takes nothing there.
    pub fn drag(&mut self, item: &str, spot: Spot, name: &str) -> Result<(), String> {
        let item = self.node(item).look.drags.clone();
        let item = item.unwrap_or_else(|| panic!("it cannot be dragged"));
        let takes = self.node(name).look.takes.clone().unwrap_or_default();
        let says = if spot == Spot::On { &takes.items } else { &takes.beside };
        assert!(!says.is_empty(), "`{name}` takes nothing there");
        if takes.refuses.contains(&item) {
            return Err(takes.because);
        }
        let dropped = view::Drop { item: Some(item), spot, ..view::Drop::default() };
        self.does(name, On::Drop, Value::Drop(dropped));
        Ok(())
    }

    /// Types another name over what is called so.
    pub fn renames(&mut self, name: &str, to: &str) -> &mut Self {
        self.does(name, On::Rename, Value::Text(to.to_owned()))
    }

    /// Switches a row of a picker by what it is called.
    ///
    /// # Panics
    /// When there is none.
    pub fn picks(&mut self, row: &str, is_on: bool) -> &mut Self {
        let row = rows(self.tree()).into_iter().find(|own| own.label == row);
        let key = row.unwrap_or_else(|| panic!("there is no such row to pick")).key.clone();
        self.change(On::Pick, Value::Picked { key, is_on })
    }

    /// Moves or sizes a part of a board, by what it is called, to `at` and `size`.
    ///
    /// # Panics
    /// When there is none.
    pub fn places(&mut self, part: &str, at: [f32; 2], size: [f32; 2]) -> &mut Self {
        let own = parts(self.tree()).into_iter().find(|own| own.label == part);
        let key =
            own.unwrap_or_else(|| panic!("no part of a board is called `{part}`")).key.clone();
        let action = board(self.tree()).and_then(|own| own.action(On::Change));
        let action = action.expect("the board answers when a part was placed");
        self.act(action, Value::Placed { key, at, size })
    }

    /// The parts of the board.
    pub fn parts(&self) -> Vec<&BoardPart> {
        parts(self.tree())
    }

    /// The rows there are to pick from.
    pub fn rows(&self) -> Vec<&PickRow> {
        rows(self.tree())
    }

    /// Changes the first control of this kind: `change(On::Change, Value::Bool(true))`.
    ///
    /// # Panics
    /// When there is none.
    pub fn change(&mut self, on: On, value: Value) -> &mut Self {
        let action = first(self.tree(), on);
        let action = action.unwrap_or_else(|| panic!("nothing here answers {on:?}"));
        self.act(action, value)
    }

    /// Switches the control with this tooltip or name: a select, a toggle.
    ///
    /// # Panics
    /// When nothing of that name can be changed.
    pub fn set(&mut self, name: &str, value: Value) -> &mut Self {
        let action = find(self.tree(), name, On::Change);
        let action = action.unwrap_or_else(|| panic!("nothing called `{name}` can be changed"));
        self.act(action, value)
    }

    /// Types into the first field.
    pub fn types(&mut self, text: &str) -> &mut Self {
        self.change(On::Change, Value::Text(text.to_owned()))
    }

    fn act(&mut self, action: u32, value: Value) -> &mut Self {
        let revision = self.app.shown.get(&self.view).map_or(0, |(revision, _)| *revision);
        self.app.tell(ToAddon::Act { view: self.view, revision, action, value });
        self
    }
}

fn find(node: &Node, name: &str, on: On) -> Option<u32> {
    let is_named = node.look.hint == name || node.words().first() == Some(&name);
    if let (true, Some(action)) = (is_named, node.action(on)) {
        return Some(action);
    }
    let in_menu = (on == On::Click).then(|| {
        entry(&node.look.menu, name).or_else(|| match &node.kind {
            Kind::Menu { entries, .. } => entry(entries, name),
            _ => None,
        })
    });
    let in_menu = in_menu.flatten();
    in_menu
        .or_else(|| node.children.iter().chain(&node.tools).find_map(|child| find(child, name, on)))
}

/// The first node, from the top, that has this name itself and not by something in it.
fn named<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    let own = match &node.kind {
        Kind::Item { label, .. }
        | Kind::Setting { label }
        | Kind::Button { label, .. }
        | Kind::Link { label }
        | Kind::Toggle { label, .. }
        | Kind::Check { label, .. }
        | Kind::Menu { label, .. } => label,
        Kind::Text { text, .. } | Kind::Chip { text, .. } => text,
        Kind::Section { title } | Kind::Empty { title, .. } => title,
        _ => "",
    };
    if own == name || node.look.hint == name {
        return Some(node);
    }
    node.children.iter().chain(&node.tools).find_map(|child| named(child, name))
}

fn parts(node: &Node) -> Vec<&BoardPart> {
    match &node.kind {
        Kind::Board { parts, .. } => parts.iter().collect(),
        _ => node.children.iter().flat_map(parts).collect(),
    }
}

/// The first board: other things that change may stand above it.
fn board(node: &Node) -> Option<&Node> {
    let is_it = matches!(node.kind, Kind::Board { .. });
    if is_it { Some(node) } else { node.children.iter().find_map(board) }
}

fn rows(node: &Node) -> Vec<&PickRow> {
    let own = match &node.kind {
        Kind::Picker { rows, .. } => rows.as_slice(),
        _ => &[],
    };
    own.iter().chain(node.children.iter().flat_map(rows)).collect()
}

/// The places a view opens to others, with what each is about.
fn regions(node: &Node) -> Vec<(&String, &Blob)> {
    let own = match &node.kind {
        Kind::Region { name, subject } => Some((name, subject)),
        _ => None,
    };
    own.into_iter().chain(node.children.iter().flat_map(regions)).collect()
}

/// An empty value takes the old one away, as everywhere in the contract.
fn put(all: &mut BTreeMap<String, Blob>, name: &str, value: &Blob) {
    if value.0.is_empty() {
        all.remove(name);
    } else {
        all.insert(name.to_owned(), value.clone());
    }
}

/// Notes where an address the user entered leads, or that none stands there.
fn note(entered: &mut Entered, name: &str, origin: Option<String>) {
    match origin {
        Some(origin) => entered.insert(name.to_owned(), origin),
        None => entered.remove(name),
    };
}

fn entry(entries: &[MenuEntry], name: &str) -> Option<u32> {
    let of = |own: &MenuEntry| {
        if own.label == name { own.action } else { entry(&own.entries, name) }
    };
    entries.iter().find_map(of)
}

fn first(node: &Node, on: On) -> Option<u32> {
    node.action(on).or_else(|| node.children.iter().find_map(|child| first(child, on)))
}
