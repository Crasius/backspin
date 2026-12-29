//! Tests without the app: an add-on, a small library, and hands to click with.
//!
//! ```ignore
//! #[test]
//! fn a_clip_goes_to_the_channel_once() {
//!     let mut app = TestApp::<Discord>::new();
//!     app.secret("webhook");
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
//! Every test has an add-on of its own, on its own thread. What the add-on asks the app to do is
//! done at once: a file is sent, a question is answered with yes, a job runs. What a test does
//! not expect is in [`TestApp::did`]. What needs a permission `setup` does not ask for fails here
//! as it does in the app.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::marker::PhantomData;
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId, Origin, Span, Time};
use backspin_contract::drawing::Drawing;
use backspin_contract::message::{Changed, FromAddon, GameRun, Level, Ticket, ToAddon, ViewId};
use backspin_contract::op::{
    Answer, ClipOp, Compose, Fault, FaultKind, HttpReply, HttpRequest, Media, MediaOp, Offer, Op,
    Query, Question, RecorderOp, Samples, Track,
};
use backspin_contract::package::{Permission, Setup};
use backspin_contract::place::{Card, Content, Group, Mark, Place, Subject};
use backspin_contract::view::{self, Kind, Node, On, PickRow, Spot, Value};
use backspin_contract::{Blob, decode, encode};

use crate::clips::Fact;
use crate::event::Event;
use crate::settings::Settings;
use crate::{Addon, program, run};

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

/// A clip that was made and not recorded.
fn made() -> Clip {
    Clip { origin: Origin::Export, ..clip("") }
}

/// What the add-on's questions are answered from.
#[derive(Clone, Default)]
struct Library {
    now: Cell<Time>,
    offset: Cell<i32>,
    clips: RefCell<Vec<Clip>>,
    settings: RefCell<BTreeMap<Option<String>, Blob>>,
    saved: RefCell<BTreeMap<String, Blob>>,
    files: RefCell<BTreeMap<(String, String), Vec<u8>>>,
    secrets: RefCell<Vec<String>>,
    running: RefCell<Option<String>>,
    /// What the game says now (`recorder::now`).
    said: RefCell<BTreeMap<String, Blob>>,
}

impl Library {
    /// An empty one, on a day in November 2023.
    fn new() -> Self {
        Self { now: Cell::new(Time(1_700_000_000_000)), ..Self::default() }
    }

    fn answer(&self, question: Question) -> Answer {
        match question {
            Question::Now => Answer::Now(self.now.get()),
            Question::Offset(_) => Answer::Offset(self.offset.get()),
            Question::Clip(id) => {
                let clips = self.clips.borrow();
                Answer::Clip(clips.iter().find(|clip| clip.id == id).cloned().map(Box::new))
            }
            Question::Clips(query) => Answer::Clips(self.find(&query)),
            Question::Settings { game } => {
                let settings = self.settings.borrow();
                Answer::Settings(settings.get(&game).or_else(|| settings.get(&None)).cloned())
            }
            Question::Saved(name) => Answer::Saved(self.saved.borrow().get(&name).cloned()),
            Question::HasSecret(name) => {
                Answer::HasSecret(self.secrets.borrow().contains(&name))
            }
            Question::Running => Answer::Running(self.running.borrow().clone()),
            Question::Words => Answer::Words(None),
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
        let mut clips: Vec<Clip> = self.clips.borrow().iter().filter(fits).cloned().collect();
        clips.sort_by_key(|clip| std::cmp::Reverse(clip.created));
        clips.truncate(query.limit.map_or(usize::MAX, |limit| limit as usize));
        clips
    }

    fn change(&self, ids: &[ClipId], change: impl Fn(&mut Clip)) {
        self.clips.borrow_mut().iter_mut().filter(|clip| ids.contains(&clip.id)).for_each(change);
    }
}

/// Which operations a test means.
type Fits = Box<dyn Fn(&Op) -> bool>;

/// The add-on `T` in an app made for the test.
pub struct TestApp<T> {
    id: String,
    library: Rc<Library>,
    views: u64,
    shown: BTreeMap<ViewId, (u64, Content)>,
    did: Vec<Op>,
    failed: Vec<String>,
    logged: Vec<(Level, String)>,
    published: Vec<(String, Blob)>,
    /// The game that runs.
    run: GameRun,
    replies: VecDeque<HttpReply>,
    says_no: bool,
    refused: Vec<(Fits, Fault)>,
    sounds: HashMap<(ClipId, Track), Vec<f32>>,
    /// What an add-on wrote for a copy of a clip that is not made yet.
    written: Vec<f32>,
    open: Vec<(Ticket, Op)>,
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

impl<T: Addon> TestApp<T> {
    pub fn new() -> Self {
        Self::named("test")
    }

    /// With the id the add-on has when it is installed, which stands before its facts.
    pub fn named(id: &str) -> Self {
        Self::with(id, Library::new(), |_| {})
    }

    /// An app in which something was there before the add-on ran for the first time.
    ///
    /// ```ignore
    /// let mut app = TestApp::<Organise>::before(|app| app.file("backspin:earlier", "collections.json", OLD));
    /// ```
    pub fn before(prepare: impl FnOnce(&mut Self)) -> Self {
        Self::with("test", Library::new(), prepare)
    }

    /// The same app tomorrow: the add-on starts anew with what it saved, the library and the
    /// settings stay.
    #[must_use]
    pub fn started_again(self) -> Self {
        let library = Rc::unwrap_or_clone(self.library);
        Self::with(&self.id, library, |_| {})
    }

    fn with(id: &str, library: Library, prepare: impl FnOnce(&mut Self)) -> Self {
        let library = Rc::new(library);
        let mut own = Self {
            id: id.to_owned(),
            library,
            views: 0,
            shown: BTreeMap::new(),
            did: Vec::new(),
            failed: Vec::new(),
            logged: Vec::new(),
            published: Vec::new(),
            run: GameRun::default(),
            replies: VecDeque::new(),
            says_no: false,
            refused: Vec::new(),
            sounds: HashMap::new(),
            written: Vec::new(),
            open: Vec::new(),
            addon: PhantomData,
        };
        prepare(&mut own);
        let answers = Rc::clone(&own.library);
        program::begin::<T>(id, Rc::new(move |question| answers.answer(question)));
        own.tell(ToAddon::Changed(Changed::Language));
        own
    }

    /// What `setup` says.
    pub fn setup(&self) -> Setup {
        program::setup_of::<T>()
    }

    // What the app knows.

    /// Puts a clip into the library. One without an id or a time gets them.
    pub fn clip(&mut self, clip: Clip) -> ClipId {
        let id = self.add(clip);
        self.tell(ToAddon::Changed(Changed::Clips(vec![id])));
        id
    }

    fn add(&mut self, mut clip: Clip) -> ClipId {
        let mut clips = self.library.clips.borrow_mut();
        let count = clips.len() as u128 + 1;
        if clip.id == ClipId::default() {
            clip.id = ClipId(count);
        }
        if clip.created == Time::default() {
            clip.created = self.library.now.get();
        }
        let id = clip.id;
        clips.push(clip);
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

    /// The clip as it is now.
    pub fn clip_now(&self, id: ClipId) -> Clip {
        let clips = self.library.clips.borrow();
        clips.iter().find(|clip| clip.id == id).cloned().unwrap_or_default()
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
        let clips = self.library.clips.borrow();
        let own = clips.iter().find(|clip| clip.title == title);
        own.unwrap_or_else(|| panic!("no clip is called `{title}`")).id
    }

    /// Puts something an add-on knows on a clip.
    pub fn fact<F: Fact>(&mut self, clip: ClipId, by: &str, fact: &F) {
        let (key, value) = (format!("{by}/{}", F::NAME), Blob(encode(fact)));
        self.library.change(&[clip], |clip| {
            clip.facts.insert(key.clone(), value.clone());
        });
        self.tell(ToAddon::Changed(Changed::Clips(vec![clip])));
    }

    pub fn now(&mut self, now: Time) {
        self.library.now.set(now);
    }

    /// How far this PC's clock is ahead of UTC, in minutes. It is not, until a test says so.
    pub fn ahead_of_utc(&mut self, minutes: i32) {
        self.library.offset.set(minutes);
    }

    pub fn settings<S: Settings>(&mut self, settings: &S) {
        self.library.settings.borrow_mut().insert(None, Blob(encode(settings)));
        self.tell(ToAddon::Changed(Changed::Settings));
    }

    /// The user has given this secret.
    pub fn secret(&mut self, name: &str) {
        self.library.secrets.borrow_mut().push(name.to_owned());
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

    /// From here on these operations fail: `app.fails(|op| matches!(op, Op::Clips(_)))`.
    pub fn fails(&mut self, which: fn(&Op) -> bool) {
        self.refuses(which, FaultKind::Failed, "The test lets this fail");
    }

    /// The library as the add-on has made it.
    pub fn sample(&self) -> Sample {
        let saved = self.library.saved.borrow().clone().into_iter().collect();
        Sample { clips: self.library.clips.borrow().clone(), saved }
    }

    /// The user says no to every question from here on.
    pub fn says_no(&mut self) {
        self.says_no = true;
    }

    /// Every operation that fits fails from here on: `Busy` while the user records.
    pub fn refuses(&mut self, fits: impl Fn(&Op) -> bool + 'static, kind: FaultKind, text: &str) {
        self.refused.push((Box::new(fits), Fault { kind, text: text.to_owned() }));
    }

    /// Gives a clip a track of sound: samples at 48 kHz, mono.
    pub fn sound(&mut self, clip: ClipId, track: Track, samples: Vec<f32>) {
        self.library.change(&[clip], |clip| clip.tracks.push(track));
        self.sounds.insert((clip, track), samples);
    }

    /// What is heard in a clip's track.
    pub fn sound_of(&self, clip: ClipId, track: Track) -> &[f32] {
        self.sounds.get(&(clip, track)).map_or(&[], Vec::as_slice)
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
        run::spawn("other", Some(Box::pin(work)));
        let mut next = VecDeque::new();
        for answer in run::go_on() {
            self.take(answer, &mut next);
        }
        self.tell_all(next);
        let result = result.borrow_mut().take();
        result.unwrap_or_else(|| panic!("the other add-on still waits"))
    }

    pub fn game_ends(&mut self, game: &str) {
        *self.library.running.borrow_mut() = None;
        let started = std::mem::take(&mut self.run);
        let started = if started.game == game { started } else { self.run_of(game) };
        let run = GameRun { ended: self.library.now.get(), ..started };
        self.event(&crate::event::GameEnded(run));
        self.tell(ToAddon::Changed(Changed::Running));
    }

    /// Does something with the add-on itself that no place leads to: hands it what a source said.
    pub fn addon(&mut self, use_it: impl FnOnce(&T)) {
        use_it(&crate::inject::<T>());
        // What it asked for goes out with the next message, whatever that is.
        self.tell(ToAddon::Changed(Changed::Saved(String::new())));
    }

    pub fn game_starts(&mut self, game: &str) {
        self.run = self.run_of(game);
        *self.library.running.borrow_mut() = Some(game.to_owned());
        self.event(&crate::event::GameStarted(self.run.clone()));
        self.tell(ToAddon::Changed(Changed::Running));
    }

    fn run_of(&self, game: &str) -> GameRun {
        let (game, started) = (game.to_owned(), self.library.now.get());
        GameRun { game_name: game.clone(), game, started, ended: Time::default() }
    }

    /// A clip is saved while the add-on listens.
    pub fn saves(&mut self, clip: Clip) -> ClipId {
        let id = self.clip(clip);
        self.event(&crate::event::ClipSaved(self.clip_now(id)));
        id
    }

    /// Something the add-on holds open ends by itself: an offer was fetched, the user stopped
    /// its recording.
    ///
    /// # Panics
    /// When it holds nothing like that.
    pub fn ends(&mut self, fits: impl Fn(&Op) -> bool) {
        let at = self.open.iter().position(|(_, op)| fits(op));
        let (ticket, _) = self.open.remove(at.unwrap_or_else(|| panic!("nothing like that is open")));
        self.tell(ToAddon::Done { ticket, result: Ok(Blob::default()) });
    }

    /// Picks an entry of a clip's menu, a command, a tool, by its title.
    ///
    /// # Panics
    /// When the add-on has none of that title.
    pub fn pick(&mut self, title: &str, clips: impl IntoIterator<Item = ClipId>) {
        let setup = self.setup();
        let own = setup.contributions.iter().find(|own| own.runs && own.title == title);
        let own = own.unwrap_or_else(|| panic!("`setup` adds nothing called `{title}` to pick"));
        let clips: Vec<Clip> = clips.into_iter().map(|id| self.clip_now(id)).collect();
        let subject = if clips.is_empty() { Subject::None } else { Subject::Clips(clips) };
        self.tell(ToAddon::Run { contribution: own.id.clone(), subject });
    }

    /// Picks an entry from a menu the add-on makes for these clips (`clip_entries`).
    ///
    /// # Panics
    /// When it shows none of that name.
    pub fn pick_entry(&mut self, label: &str, clips: impl IntoIterator<Item = ClipId>) {
        let clips = clips.into_iter().map(|id| self.clip_now(id)).collect();
        let view = self.show(&Place::ClipMenu, None, Subject::Clips(clips));
        let menu = match self.shown.get(&view) {
            Some((_, Content::Menu(entries))) => entries.clone(),
            _ => Vec::new(),
        };
        self.choose(view, &menu, label);
    }

    /// Picks an entry from the menu of a group on the wall.
    ///
    /// # Panics
    /// When there is no such group or entry.
    pub fn pick_in_group(&mut self, game: &str, key: &str, label: &str) {
        let view = self.show_wall(game);
        let menu = match self.shown.get(&view) {
            Some((_, Content::Groups(groups))) => {
                groups.iter().find(|group| group.key == key).map(|group| group.menu.clone())
            }
            _ => None,
        };
        self.choose(view, &menu.unwrap_or_else(|| panic!("no group `{key}`")), label);
    }

    fn choose(&mut self, view: ViewId, menu: &[backspin_contract::view::MenuEntry], label: &str) {
        let action = entry(menu, label);
        let action = action.unwrap_or_else(|| panic!("no entry `{label}` to pick"));
        let revision = self.shown.get(&view).map_or(0, |(revision, _)| *revision);
        self.tell(ToAddon::Act { view, revision, action, value: Value::None });
    }

    fn show(&mut self, place: &Place, title: Option<&str>, subject: Subject) -> ViewId {
        let setup = self.setup();
        let own = setup.contributions.iter().find(|own| {
            own.place == *place && title.is_none_or(|title| own.title == title || own.id == title)
        });
        let own = own.unwrap_or_else(|| panic!("`setup` adds nothing to {place:?} {title:?}"));
        self.views += 1;
        let view = ViewId(self.views);
        self.tell(ToAddon::Show { view, contribution: own.id.clone(), subject });
        view
    }

    /// Opens a page by its id or its title.
    pub fn page(&mut self, id: &str) -> Shown<'_, T> {
        let view = self.show(&Place::Page, Some(id), Subject::None);
        Shown { app: self, view }
    }

    /// Opens a clip in the player and looks at the panel beside it.
    pub fn player_panel(&mut self, clip: ClipId) -> Shown<'_, T> {
        let clip = Box::new(self.clip_now(clip));
        self.place(&Place::PlayerPanel, Subject::Clip(clip))
    }

    /// Any other place that shows a view.
    pub fn place(&mut self, place: &Place, subject: Subject) -> Shown<'_, T> {
        let view = self.show(place, None, subject);
        Shown { app: self, view }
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
        self.views += 1;
        let view = ViewId(self.views);
        self.tell(ToAddon::Show { view, contribution, subject: Subject::None });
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

    /// How the clips of a game stand on the wall; an arrangement for this game alone goes before
    /// one for every game.
    ///
    /// # Panics
    /// When the add-on arranges no wall of this game.
    pub fn wall(&mut self, game: &str) -> Vec<Group> {
        let view = self.show_wall(game);
        self.groups(view)
    }

    /// The same with an arrangement picked by its title.
    pub fn wall_as(&mut self, title: &str, game: &str) -> Vec<Group> {
        let view = self.show_wall_as(title, game);
        self.groups(view)
    }

    fn groups(&self, view: ViewId) -> Vec<Group> {
        match self.shown.get(&view) {
            Some((_, Content::Groups(groups))) => groups.clone(),
            _ => Vec::new(),
        }
    }

    fn show_wall(&mut self, game: &str) -> ViewId {
        let all = self.setup().contributions.into_iter().filter(|own| own.place == Place::Wall);
        let fits = all.filter(|own| own.game.as_deref().is_none_or(|own| own == game));
        let own = fits.max_by_key(|own| own.game.is_some());
        let own = own.unwrap_or_else(|| panic!("`setup` arranges no wall of `{game}`"));
        self.show_wall_as(&own.id, game)
    }

    fn show_wall_as(&mut self, title: &str, game: &str) -> ViewId {
        let clips = self.library.find(&Query { game: Some(game.to_owned()), ..Query::default() });
        let subject = Subject::Library { game: game.to_owned(), clips };
        self.show(&Place::Wall, Some(title), subject)
    }

    /// What the add-on says on a clip's card.
    pub fn card(&mut self, clip: ClipId) -> Option<Card> {
        let subject = Subject::Clips(vec![self.clip_now(clip)]);
        let view = self.show(&Place::Card, None, subject);
        match self.shown.get(&view) {
            Some((_, Content::Cards(cards))) => cards.first().cloned(),
            _ => None,
        }
    }

    /// The moments the add-on puts on a clip's timeline.
    pub fn moments(&mut self, clip: ClipId) -> Vec<Mark> {
        let subject = Subject::Clip(Box::new(self.clip_now(clip)));
        let view = self.show(&Place::Moments, None, subject);
        match self.shown.get(&view) {
            Some((_, Content::Marks(marks))) => marks.clone(),
            _ => Vec::new(),
        }
    }

    /// Frames of an overlay.
    pub fn frames(&mut self, subject: Subject) -> Vec<Drawing> {
        let view = self.show(&Place::Overlay, None, subject);
        match self.shown.get(&view) {
            Some((_, Content::Frames(frames))) => frames.clone(),
            _ => Vec::new(),
        }
    }

    // What came of it.

    /// Everything the add-on asked the app to do.
    pub fn did(&self) -> &[Op] {
        &self.did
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
        &self.failed
    }

    /// The log: warnings of the SDK stand here too.
    pub fn logged(&self) -> &[(Level, String)] {
        &self.logged
    }

    /// Whether it holds something open: a job, an offer, a recording.
    pub fn holds(&self, fits: impl Fn(&Op) -> bool) -> bool {
        self.open.iter().any(|(_, op)| fits(op))
    }

    /// The events it told others, as `E`.
    pub fn published<E: Event>(&self) -> Vec<E> {
        let own = self.published.iter().filter(|(topic, _)| topic == E::TOPIC);
        own.filter_map(|(_, data)| E::read(data)).collect()
    }

    fn tell(&mut self, message: ToAddon) {
        self.tell_all(VecDeque::from([message]));
    }

    fn tell_all(&mut self, mut next: VecDeque<ToAddon>) {
        while let Some(message) = next.pop_front() {
            for answer in run::handle(message) {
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
            FromAddon::Cancel(ticket) => self.open.retain(|(own, _)| *own != ticket),
            FromAddon::Publish { topic, data } => self.published.push((topic, data)),
            FromAddon::Failed { text, .. } => self.failed.push(text),
            FromAddon::Log { level, text } => self.logged.push((level, text)),
            // A call has the number of the ticket that made it.
            FromAddon::Returned { call, result } => {
                next.push_back(ToAddon::Done { ticket: Ticket(call), result });
            }
            FromAddon::Setup(_) => {}
        }
    }

    fn work(&mut self, ticket: Ticket, op: Op, next: &mut VecDeque<ToAddon>) {
        self.did.push(op.clone());
        if let Some(fault) = self.fault(&op) {
            return next.push_back(ToAddon::Done { ticket, result: Err(fault) });
        }
        let mut progress = |data: Vec<u8>| next.push_back(ToAddon::Progress { ticket, data: Blob(data) });
        let result = match &op {
            Op::Job { .. } | Op::Sheet { .. } => return self.open.push((ticket, op)),
            Op::Offer { .. } => {
                progress(encode(&Offer { url: "http://192.168.0.2:8080/clip".to_owned() }));
                return self.open.push((ticket, op));
            }
            Op::Recorder(RecorderOp::Record { .. }) => {
                progress(encode(&true));
                return self.open.push((ticket, op));
            }
            Op::Confirm { .. } if self.says_no => {
                let text = "The user said no".to_owned();
                Err(Fault { kind: FaultKind::Declined, text })
            }
            Op::Http(_) => match self.replies.pop_front() {
                Some(reply) => Ok(encode(&reply)),
                None => {
                    let text = "The test has no answer for this request".to_owned();
                    Err(Fault { kind: FaultKind::Unreachable, text })
                }
            },
            Op::Media(op) => Ok(self.media(op)),
            Op::ReadFile { root, path } => {
                let files = self.library.files.borrow();
                let file = files.get(&(root.clone(), path.clone()));
                file.map(|bytes| encode(&Blob(bytes.clone()))).ok_or_else(|| missing(path))
            }
            Op::ListFiles { root, path } => {
                let files = self.library.files.borrow();
                let below = format!("{}/", path.trim_end_matches('/'));
                let names = files.keys().filter(|(own, _)| own == root).filter_map(|(_, file)| {
                    let name = if path.is_empty() { Some(&**file) } else { file.strip_prefix(&below) };
                    name?.split('/').next()
                });
                Ok(encode(&names.collect::<BTreeSet<_>>()))
            }
            Op::Call { interface, method, args } => {
                if !self.setup().provides.contains(interface) {
                    let result = Err(missing(interface));
                    return next.push_back(ToAddon::Done { ticket, result });
                }
                return next.push_back(ToAddon::Call {
                    call: ticket.0,
                    interface: interface.clone(),
                    method: method.clone(),
                    args: args.clone(),
                });
            }
            _ => Ok(self.change(&op, next)),
        };
        next.push_back(ToAddon::Done { ticket, result: result.map(Blob) });
    }

    /// What the export would make, without a video.
    fn media(&mut self, op: &MediaOp) -> Vec<u8> {
        match op {
            MediaOp::Compose(video) => {
                let parts = video.parts.iter().map(|part| part.to - part.from).sum::<Span>();
                let cover = video.cover.as_ref().map_or(Span(0), |cover| cover.length);
                let (game, title) = (video.game.clone(), video.title.clone());
                let length = parts + cover;
                encode(&self.add(Clip { game, title, length, ..made() }))
            }
            MediaOp::Portable { .. } => encode(&Media::Temp("portable".to_owned())),
            MediaOp::Draw { .. } => Vec::new(),
            MediaOp::ReadSound { clip, track, from, count } => {
                let sound = self.sound_of(*clip, *track);
                let from = usize::try_from(*from).unwrap_or(usize::MAX);
                let heard = sound.iter().skip(from).take(*count as usize);
                let data = Blob(heard.flat_map(|sample| sample.to_le_bytes()).collect());
                encode(&Samples { data, total: sound.len() as u64 })
            }
            MediaOp::WriteSound { from, samples, .. } => {
                let from = usize::try_from(*from).unwrap_or(usize::MAX);
                self.written.resize(from, 0.0);
                let (samples, _) = samples.data.0.as_chunks::<4>();
                self.written.extend(samples.iter().map(|sample| f32::from_le_bytes(*sample)));
                Vec::new()
            }
            MediaOp::CopyWithSound { clip, track, title } => {
                let of = self.clip_now(*clip);
                let copy = self.add(Clip { title: title.clone(), id: ClipId::default(), ..of });
                self.sounds.insert((copy, *track), std::mem::take(&mut self.written));
                encode(&copy)
            }
        }
    }

    /// Why the app would not do it: the test said so, or `setup` asks for no permission.
    fn fault(&self, op: &Op) -> Option<Fault> {
        if let Some((_, fault)) = self.refused.iter().find(|(fits, _)| fits(op)) {
            return Some(fault.clone());
        }
        let wishes = self.setup().permissions;
        let may = |asked: &Permission| wishes.iter().any(|wish| wish.permission.covers(asked));
        // An address that is a secret is known only to the app.
        let is_secret = matches!(op, Op::Http(own) if own.url.starts_with('{'));
        let sends = op.sends_clips().then_some(Permission::SendClips);
        let lacks = op.needs().filter(|_| !is_secret).into_iter().chain(sends).find(|own| !may(own))?;
        let text = format!("`setup` does not ask for it: app.may(Permission::{lacks:?}, \"..\")");
        Some(Fault { kind: FaultKind::NotAllowed, text })
    }

    /// Does what only changes the test's own library.
    fn change(&mut self, op: &Op, next: &mut VecDeque<ToAddon>) -> Vec<u8> {
        let library = &self.library;
        match op {
            Op::Save { name, value } => {
                let mut saved = library.saved.borrow_mut();
                match value.0.is_empty() {
                    true => saved.remove(name),
                    false => saved.insert(name.clone(), value.clone()),
                };
            }
            Op::SaveSettings { game, value } => {
                library.settings.borrow_mut().insert(game.clone(), value.clone());
                next.push_back(ToAddon::Changed(Changed::Settings));
            }
            Op::SetSecret { name, .. } => library.secrets.borrow_mut().push(name.clone()),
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
                        let key = format!("{}/{name}", program::id());
                        for (clip, value) in values {
                            library.change(&[*clip], |clip| match value.0.is_empty() {
                                true => drop(clip.facts.remove(&key)),
                                false => drop(clip.facts.insert(key.clone(), value.clone())),
                            });
                        }
                    }
                    ClipOp::Delete(clips) => {
                        library.clips.borrow_mut().retain(|clip| !clips.contains(&clip.id));
                    }
                    ClipOp::SetPicture { .. } => {}
                }
                next.push_back(ToAddon::Changed(Changed::Clips(Vec::new())));
            }
            Op::Recorder(RecorderOp::Now { name, value }) => {
                let key = format!("{}/{name}", program::id());
                let mut said = library.said.borrow_mut();
                match value.0.is_empty() {
                    true => said.remove(&key),
                    false => said.insert(key, value.clone()),
                };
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
        Vec::new()
    }
}

fn missing(what: &str) -> Fault {
    Fault { kind: FaultKind::Missing, text: format!("There is no `{what}`") }
}

fn topic_of<E: Event>(_: &E) -> String {
    E::TOPIC.to_owned()
}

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
            other => panic!("no view is shown here: {other:?}"),
        }
    }

    /// Whether the add-on shows nothing here.
    pub fn is_empty(&self) -> bool {
        matches!(self.app.shown.get(&self.view), Some((_, Content::Nothing)))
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
        self.change(On::Pick, Value::Picked(key, is_on))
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
    in_menu.or_else(|| node.children.iter().chain(&node.tools).find_map(|child| find(child, name, on)))
}

/// The first node, from the top, that has this name itself and not by something in it.
fn named<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    let own = match &node.kind {
        Kind::Item { label, .. }
        | Kind::Setting { label }
        | Kind::Button { label, .. }
        | Kind::Link { label, .. }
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

fn rows(node: &Node) -> Vec<&PickRow> {
    let own = match &node.kind {
        Kind::Picker { rows, .. } => rows.as_slice(),
        _ => &[],
    };
    own.iter().chain(node.children.iter().flat_map(rows)).collect()
}

fn entry(entries: &[backspin_contract::view::MenuEntry], name: &str) -> Option<u32> {
    entries.iter().find_map(|own| match own.label == name {
        true => own.action,
        false => entry(&own.entries, name),
    })
}

fn first(node: &Node, on: On) -> Option<u32> {
    node.action(on).or_else(|| node.children.iter().find_map(|child| first(child, on)))
}
