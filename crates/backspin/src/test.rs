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
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::marker::PhantomData;
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId, Origin, Span, Time};
use backspin_contract::drawing::Drawing;
use backspin_contract::message::{Changed, FromAddon, GameRun, Level, Ticket, ToAddon, ViewId};
use backspin_contract::op::{
    Answer, ClipOp, Compose, Fault, FaultKind, HttpReply, HttpRequest, Media, MediaOp, Offer, Op,
    Query, Question, RecorderOp, Samples, Track,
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

/// A clip that was made and not recorded.
fn made() -> Clip {
    Clip { origin: Origin::Export, ..clip("") }
}

/// What the add-on's questions are answered from.
#[derive(Default)]
struct Library {
    now: Cell<Time>,
    offset: Cell<i32>,
    clips: RefCell<Vec<Clip>>,
    settings: RefCell<BTreeMap<Option<String>, Blob>>,
    saved: RefCell<BTreeMap<String, Blob>>,
    secrets: RefCell<Vec<String>>,
    running: RefCell<Option<String>>,
}

impl Library {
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
    library: Rc<Library>,
    views: u64,
    shown: BTreeMap<ViewId, (u64, Content)>,
    did: Vec<Op>,
    failed: Vec<String>,
    logged: Vec<(Level, String)>,
    published: Vec<(String, Blob)>,
    /// The game that runs, and the match in it.
    run: GameRun,
    play: GameRun,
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

impl<T: Addon> TestApp<T> {
    pub fn new() -> Self {
        let library = Rc::new(Library::default());
        library.now.set(Time(1_700_000_000_000));
        let answers = Rc::clone(&library);
        program::begin::<T>("test", Rc::new(move |question| answers.answer(question)));
        let mut own = Self {
            library,
            views: 0,
            shown: BTreeMap::new(),
            did: Vec::new(),
            failed: Vec::new(),
            logged: Vec::new(),
            published: Vec::new(),
            run: GameRun::default(),
            play: GameRun::default(),
            replies: VecDeque::new(),
            says_no: false,
            refused: Vec::new(),
            sounds: HashMap::new(),
            written: Vec::new(),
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

    pub fn game_starts(&mut self, game: &str) {
        self.run = self.run_of(game);
        *self.library.running.borrow_mut() = Some(game.to_owned());
        self.event(&crate::event::GameStarted(self.run.clone()));
        self.tell(ToAddon::Changed(Changed::Running));
    }

    /// The game that runs is closed.
    pub fn game_ends(&mut self) {
        self.library.running.take();
        let run = GameRun { ended: self.library.now.get(), ..std::mem::take(&mut self.run) };
        self.event(&crate::event::GameEnded(run));
        self.tell(ToAddon::Changed(Changed::Running));
    }

    /// A match of the game that runs begins.
    pub fn match_starts(&mut self) {
        self.play = self.run_of(&self.run.game);
        self.event(&crate::event::MatchStarted(self.play.clone()));
    }

    pub fn match_ends(&mut self) {
        let play = GameRun { ended: self.library.now.get(), ..std::mem::take(&mut self.play) };
        self.event(&crate::event::MatchEnded(play));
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
        let all = self.setup().contributions.into_iter().filter(|own| own.place == Place::Wall);
        let fits = all.filter(|own| own.game.as_deref().is_none_or(|own| own == game));
        let own = fits.max_by_key(|own| own.game.is_some());
        let own = own.unwrap_or_else(|| panic!("`setup` arranges no wall of `{game}`"));
        self.wall_as(&own.id, game)
    }

    /// The same with an arrangement picked by its title.
    pub fn wall_as(&mut self, title: &str, game: &str) -> Vec<Group> {
        let clips = self.library.find(&Query { game: Some(game.to_owned()), ..Query::default() });
        let subject = Subject::Library { game: game.to_owned(), clips };
        let view = self.show(&Place::Wall, Some(title), subject);
        match self.shown.get(&view) {
            Some((_, Content::Groups(groups))) => groups.clone(),
            _ => Vec::new(),
        }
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
        if let Some((_, fault)) = self.refused.iter().find(|(fits, _)| fits(&op)) {
            return next.push_back(ToAddon::Done { ticket, result: Err(fault.clone()) });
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

    /// Does what only changes the test's own library.
    fn change(&mut self, op: &Op, next: &mut VecDeque<ToAddon>) -> Vec<u8> {
        let library = &self.library;
        match op {
            Op::Save { name, value } => {
                library.saved.borrow_mut().insert(name.clone(), value.clone());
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

    /// Whether the add-on shows nothing here.
    pub fn is_empty(&self) -> bool {
        matches!(self.app.shown.get(&self.view), Some((_, Content::Nothing)))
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
