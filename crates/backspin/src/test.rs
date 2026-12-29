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
//! not expect is in [`TestApp::did`].

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::marker::PhantomData;
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId, Span, Time};
use backspin_contract::drawing::Drawing;
use backspin_contract::message::{Changed, FromAddon, GameRun, Level, Ticket, ToAddon, ViewId};
use backspin_contract::op::{
    Answer, ClipOp, Compose, Fault, FaultKind, HttpReply, HttpRequest, MediaOp, Offer, Op, Query,
    Question, RecorderOp,
};
use backspin_contract::package::Setup;
use backspin_contract::place::{Card, Content, Group, Mark, Place, Subject};
use backspin_contract::view::{Kind, Node, On, Value};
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

/// What the add-on's questions are answered from.
#[derive(Default)]
struct Library {
    now: Cell<Time>,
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
    fn answer(&self, question: Question) -> Answer {
        match question {
            Question::Now => Answer::Now(self.now.get()),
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
            Question::ClockAhead(_) => Answer::ClockAhead(Span(0)),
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

/// The add-on `T` in an app made for the test.
pub struct TestApp<T> {
    library: Rc<Library>,
    views: u64,
    shown: BTreeMap<ViewId, (u64, Content)>,
    did: Vec<Op>,
    failed: Vec<String>,
    logged: Vec<(Level, String)>,
    published: Vec<(String, Blob)>,
    replies: VecDeque<HttpReply>,
    says_no: bool,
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
        let library = Rc::new(Library::default());
        library.now.set(Time(1_700_000_000_000));
        let answers = Rc::clone(&library);
        program::begin::<T>(id, Rc::new(move |question| answers.answer(question)));
        let mut own = Self {
            library,
            views: 0,
            shown: BTreeMap::new(),
            did: Vec::new(),
            failed: Vec::new(),
            logged: Vec::new(),
            published: Vec::new(),
            replies: VecDeque::new(),
            says_no: false,
            open: Vec::new(),
            addon: PhantomData,
        };
        own.tell(ToAddon::Changed(Changed::Language));
        own
    }

    /// What `setup` says.
    pub fn setup(&self) -> Setup {
        program::setup_of::<T>()
    }

    // What the app knows.

    /// Puts a clip into the library. One without an id or a time gets them.
    pub fn clip(&mut self, mut clip: Clip) -> ClipId {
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
        drop(clips);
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

    /// The clip as it is now.
    pub fn clip_now(&self, id: ClipId) -> Clip {
        let clips = self.library.clips.borrow();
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

    pub fn now(&mut self, now: Time) {
        self.library.now.set(now);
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
    pub fn file(&mut self, root: &str, path: &str, data: impl Into<Vec<u8>>) {
        let key = (root.to_owned(), path.to_owned());
        self.library.files.borrow_mut().insert(key, data.into());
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

    // What happens.

    pub fn event(&mut self, event: &impl Event) {
        let (topic, data) = (topic_of(event), event.write());
        self.tell(ToAddon::Event { topic, data });
    }

    pub fn game_ends(&mut self, game: &str) {
        *self.library.running.borrow_mut() = None;
        let ended = self.library.now.get();
        let run = GameRun { game: game.to_owned(), ended, ..GameRun::default() };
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
        *self.library.running.borrow_mut() = Some(game.to_owned());
        let run = GameRun { game: game.to_owned(), started: self.library.now.get(), ..GameRun::default() };
        self.event(&crate::event::GameStarted(run));
        self.tell(ToAddon::Changed(Changed::Running));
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

    /// How the clips of a game stand on the wall.
    pub fn wall(&mut self, game: &str) -> Vec<Group> {
        let view = self.show_wall(game);
        match self.shown.get(&view) {
            Some((_, Content::Groups(groups))) => groups.clone(),
            _ => Vec::new(),
        }
    }

    fn show_wall(&mut self, game: &str) -> ViewId {
        let clips = self.library.find(&Query { game: Some(game.to_owned()), ..Query::default() });
        self.show(&Place::Wall, None, Subject::Library { game: game.to_owned(), clips })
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
        let mut next = VecDeque::from([message]);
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
            FromAddon::Setup(_) | FromAddon::Returned { .. } => {}
        }
    }

    fn work(&mut self, ticket: Ticket, op: Op, next: &mut VecDeque<ToAddon>) {
        self.did.push(op.clone());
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
            Op::ReadFile { root, path } => {
                let files = self.library.files.borrow();
                match files.get(&(root.clone(), path.clone())) {
                    Some(data) => Ok(encode(&Blob(data.clone()))),
                    None => {
                        Err(Fault { kind: FaultKind::Missing, text: format!("There is no {path}") })
                    }
                }
            }
            Op::Media(MediaOp::Compose(_) | MediaOp::CopyWithSound { .. }) => {
                Ok(encode(&ClipId(u128::MAX)))
            }
            _ => Ok(self.change(&op, next)),
        };
        next.push_back(ToAddon::Done { ticket, result: result.map(Blob) });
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
                    ClipOp::SetFact { clip, name, value } => library.change(&[*clip], |clip| {
                        let key = format!("{}/{name}", program::id());
                        if value.0.is_empty() {
                            clip.facts.remove(&key);
                        } else {
                            clip.facts.insert(key, value.clone());
                        }
                    }),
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

    /// Whether these words stand in it.
    pub fn sees(&self, words: &str) -> bool {
        self.tree().words().iter().any(|own| own.contains(words))
    }

    /// Clicks what is called so, a button, a line, an entry.
    ///
    /// # Panics
    /// When nothing of that name can be clicked.
    pub fn click(&mut self, name: &str) -> &mut Self {
        let action = find(self.tree(), name, On::Click);
        let action = action.unwrap_or_else(|| panic!("nothing called `{name}` can be clicked"));
        self.act(action, Value::None)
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
    let in_menu = entry(&node.look.menu, name).or_else(|| match &node.kind {
        Kind::Menu { entries, .. } => entry(entries, name),
        _ => None,
    });
    in_menu.or_else(|| node.children.iter().chain(&node.tools).find_map(|child| find(child, name, on)))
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
