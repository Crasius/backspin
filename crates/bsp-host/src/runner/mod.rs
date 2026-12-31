//! An add-on at work ([`Run`]): one thread that owns its instance, takes its mail one letter at a
//! time and hands on what comes of it.
//!
//! - **What a view shows goes straight to its window** from here, unopened and in order
//!   ([`crate::runner::window`]). Everything else goes to the core, which an add-on cannot run away from
//!   ([`Mail::may_say`]).
//! - **Its questions are answered here too**, from memory: the clips, its settings, its saved
//!   values.
//! - **A revision says which start it belongs to** ([`Run::told`]): the SDK counts from one after
//!   every start, and a click on what an earlier start drew must not reach a handler of this one.
//! - **A view is asked again only when what it is about changed**: the clips a letter names are
//!   filled in when it is its turn, and not when each is the version the view knows. Of a list it
//!   gets the clips that are different ([`update`]), so one changed clip costs its own size and
//!   not the library's; a long list comes in portions.
//! - **What a start keeps and shows counts only while it is the living one** ([`Life`]): the core
//!   ends a start before the next one begins, and a handler that comes back later writes nothing.
//! - **A click stands behind what comes of it** ([`crate::runner::clicks`]): what the add-on says in the
//!   turn of the click, and in the turn of each answer to an operation that began in such a turn.
//! - **After a trap the instance is gone.** Its module would still answer, with a state that broke
//!   in the middle; so the thread ends with it, and the next start has a new one.

pub(crate) mod clicks;
pub(crate) mod code;
pub(crate) mod input;
pub(crate) mod mail;
pub(crate) mod walls;
pub(crate) mod window;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::{slice, thread};

use backspin_contract::area::is_inside;
use backspin_contract::clip::{Clip, ClipId};
use backspin_contract::link::About;
use backspin_contract::message::{
    Changed, FromAddon, GameRun, Level, PORTION, Ticket, ToAddon, ViewId,
};
use backspin_contract::op::{Answer, Op, Question, Words};
use backspin_contract::package::{Fit, Package, Permission};
use backspin_contract::place::{Content, Contribution, Place, Stands, Subject};
use backspin_contract::storage::Plays;
use backspin_contract::view::Guest;
use backspin_contract::{Blob, decode, encode};
use bsp_model::time::{WallTime, utc_offset_minutes_at};
use bsp_store::{AppPaths, library};
use bsp_wasm::{Limits, thread_time};

use crate::Alive;
use crate::core::{Event, Guests, STORAGE, Stored};
use crate::keep::{self, Keep};
use crate::library::pictures::Pictures;
use crate::library::{Clips, Held, Library, clip_of};
use crate::net::http::Lines;
use crate::permission;
use crate::points::is_for_a_point;
use crate::runner::clicks::{Clicks, Turn};
use crate::runner::code::{Codes, Kept, Works};
use crate::runner::input::Inputs;
use crate::runner::mail::{Letter, Mail, Taken};
use crate::runner::walls::{For, Told, Wall};
use crate::runner::window::Windows;
use crate::world::World;

/// How many bits of a revision are the add-on's own; the start stands above them.
const OWN_BITS: u32 = 32;

/// The start whose answer the app knows as `revision`.
pub(crate) const fn start_of(revision: u64) -> u64 {
    revision >> OWN_BITS
}

/// The largest language file that is read; ours have a few KB, and it lies in the add-on's memory.
const WORDS: u64 = 1 << 20;

/// What every add-on's thread reads.
pub(crate) struct Shared {
    pub(crate) paths: AppPaths,
    pub(crate) codes: Codes,
    pub(crate) library: Library,
    pub(crate) windows: Arc<Windows>,
    /// The games that run, the one in front first.
    pub(crate) running: RwLock<Vec<GameRun>>,
    /// What the wall shows, as the app said it last.
    pub(crate) wall: RwLock<Arc<Wall>>,
    pub(crate) guests: RwLock<Arc<Guests>>,
    /// The version of each add-on that works, by its id.
    pub(crate) working: RwLock<BTreeMap<String, String>>,
    pub(crate) language: Arc<RwLock<String>>,
    pub(crate) limits: Limits,
    pub(crate) lines: Lines,
    pub(crate) pictures: Pictures,
    pub(crate) world: World,
    #[cfg(feature = "test-support")]
    pub(crate) native: Option<crate::testing::Natives>,
    /// The code of an add-on is a file, which its thread has open.
    pub(crate) alive: Alive,
}

impl Shared {
    pub(crate) fn wall(&self) -> Arc<Wall> {
        Arc::clone(&self.wall.read().unwrap_or_else(PoisonError::into_inner))
    }
}

/// What an add-on holds and used, for the Add-ons page.
#[derive(Default)]
pub(crate) struct Usage {
    pub(crate) memory: AtomicU64,
    /// The processor time of all its starts.
    pub(crate) cpu_ms: AtomicU64,
}

/// Whether a start is the living one of its add-on (module doc).
#[derive(Default)]
pub(crate) struct Life(Mutex<bool>);

impl Life {
    /// Does `it` unless the start is over; the end waits meanwhile.
    pub(crate) fn while_living<T>(&self, it: impl FnOnce() -> T) -> Option<T> {
        let is_over = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        (!*is_over).then(it)
    }

    pub(crate) fn end(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
    }
}

/// What public links to a clip play, for an add-on and its account.
pub(crate) fn plays(
    paths: &AppPaths,
    clip: Option<&Held>,
    whose: (&str, &str),
) -> Option<Box<Plays>> {
    let clip = clip?;
    let entry = library::read_listed(&clip.video);
    let entry = entry.inspect_err(|error| tracing::info!("No link to a clip: {error}")).ok()?;
    let plays = bsp_storage::storage::plays(paths, &entry, whose);
    let in_english = bsp_i18n::in_english(|| clip_of(&entry, clip.clip.is_here));
    Some(Box::new(Plays { in_english, ..plays }))
}

/// One start of an add-on.
pub(crate) struct Run {
    pub(crate) package: Arc<Package>,
    pub(crate) folder: PathBuf,
    pub(crate) is_ours: bool,
    pub(crate) code: Arc<Kept>,
    pub(crate) keep: Arc<Keep>,
    pub(crate) refused: Arc<RwLock<Vec<Permission>>>,
    pub(crate) stored: Stored,
    /// The input it asked for last.
    pub(crate) inputs: Inputs,
    pub(crate) walls: Told,
    pub(crate) usage: Arc<Usage>,
    pub(crate) mail: Arc<Mail>,
    pub(crate) life: Arc<Life>,
    /// Whether it ever had clips, so it hears of their changes.
    pub(crate) has_clips: Arc<AtomicBool>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) events: Sender<Event>,
    /// Which start it is, counted over all add-ons.
    #[expect(clippy::struct_field_names, reason = "every message calls it so")]
    pub(crate) run: u64,
}

impl Run {
    /// Starts the thread; its end is an [`Event::Ended`].
    pub(crate) fn start(self) -> std::io::Result<()> {
        let name = format!("addon-{}", self.package.id);
        let thread = thread::Builder::new().name(name).stack_size(bsp_wasm::THREAD_STACK);
        let own = Arc::new(self);
        thread.spawn(move || {
            let why = Runner::new(&own).and_then(|mut runner| runner.work()).err();
            // Its mail stays for the core, which gives the next start what still waits there.
            own.life.while_living(|| own.usage.memory.store(0, Ordering::Relaxed));
            let (addon, run, events) = (own.package.id.clone(), own.run, own.events.clone());
            // First, for the files of a removed add-on go once it has ended: its code is one.
            drop(own);
            // It fails only when the host ends.
            let _ending = events.send(Event::Ended { addon, run, why });
            #[cfg(test)]
            seam::after_the_last_word();
        })?;
        Ok(())
    }

    fn send(&self, event: Event) {
        // It fails only when the host ends.
        let _ending = self.events.send(event);
    }

    /// The revision as the app is told it (module doc).
    fn told(&self, revision: u64) -> u64 {
        (self.run << OWN_BITS) | revision
    }

    /// The add-on's own revision; `None` for one of another start.
    fn own(&self, told: u64) -> Option<u64> {
        (start_of(told) == self.run).then_some(told & ((1 << OWN_BITS) - 1))
    }

    fn answer(&self, question: Question) -> Answer {
        let clips = || self.shared.library.clips();
        if matches!(
            question,
            Question::Clip(_) | Question::Clips(_) | Question::Described | Question::OnWall { .. }
        ) {
            self.has_clips.store(true, Ordering::SeqCst);
        }
        if !self.may_ask(&question) {
            return question.unanswered();
        }
        match question {
            Question::Now => Answer::Now(self.shared.world.wall()),
            Question::Offset(at) => {
                Answer::Offset(utc_offset_minutes_at(WallTime::from_unix_millis(at.0)))
            }
            Question::Clip(id) => {
                let clip = self.shared.library.get(id);
                Answer::Clip(clip.map(|held| Box::new(held.clip.clone())))
            }
            Question::Clips(query) => Answer::Clips(clips().find(&query, &self.package.id)),
            Question::Described => Answer::Described(Box::new(clips().described().clone())),
            Question::OnWall { wall, first, count } => {
                let wall = self.walls.wall(wall);
                let clips = wall.map(|wall| {
                    let clips = self.shared.library.some(wall.part(first, count));
                    wall.clips(&clips, first, count)
                });
                Answer::OnWall(clips.unwrap_or_default())
            }
            Question::Settings { game } => Answer::Settings(self.keep.settings(game.as_deref())),
            Question::Saved(name) => Answer::Saved(self.keep.saved(&name)),
            Question::HasSecret(name) => Answer::HasSecret(self.keep.has_secret(&name)),
            Question::Running => {
                let running = self.shared.running.read().unwrap_or_else(PoisonError::into_inner);
                Answer::Running(running.clone())
            }
            Question::Words => Answer::Words(self.words()),
            Question::Storage => {
                let stored = self.stored.read().unwrap_or_else(PoisonError::into_inner);
                Answer::Storage(stored.clone().map(Box::new))
            }
            Question::Plays { clip, account } => {
                let own = (self.package.id.as_str(), account.as_str());
                let clip = self.shared.library.get(clip);
                Answer::Plays(plays(&self.shared.paths, clip.as_deref(), own))
            }
            Question::Guests(region) => Answer::Guests(self.guests(&region)),
            Question::Has(id) => Answer::Has(self.has(&id)),
            Question::AboutInput(clip) => {
                Answer::AboutInput(self.inputs.about(&self.shared.library, clip).map(Box::new))
            }
            Question::Input { clip, from, to } => {
                let input = self.inputs.between(&self.shared.library, clip, (from, to));
                Answer::Input(input.map(Box::new))
            }
        }
    }

    /// Who stands in a region of this add-on or in an area it stands instead of; anywhere else that
    /// is not its business.
    fn guests(&self, region: &str) -> Vec<Guest> {
        let is_instead = |own: &Contribution| {
            own.stands == Stands::Instead && own.place == Place::Region(region.to_owned())
        };
        let is_its = is_inside(region, &self.package.id)
            || self.package.setup.contributions.iter().any(is_instead);
        let all = self.shared.guests.read().unwrap_or_else(PoisonError::into_inner);
        all.get(region).filter(|_| is_its).cloned().unwrap_or_default()
    }

    /// Whether the add-on `id` works in a version this one was made for. Any that it does not name is
    /// not its business.
    fn has(&self, id: &str) -> bool {
        let working = self.shared.working.read().unwrap_or_else(PoisonError::into_inner);
        let (other, version) = (self.package.setup.other(id), working.get(id));
        other.zip(version).is_some_and(|(other, version)| other.fits(version) == Fit::Yes)
    }

    /// Whether the package asked for what a question needs and the user lets it.
    fn may_ask(&self, question: &Question) -> bool {
        let refused = self.refused.read().unwrap_or_else(PoisonError::into_inner);
        permission::may_ask(&self.package, &refused, &self.keep, question)
    }

    /// Its words in the user's language (`locales/de.json`); `None` in English, which stands in
    /// its code. A language it does not have is still named: numbers and dates follow it.
    fn words(&self) -> Option<Box<Words>> {
        let language = self.shared.language.read().unwrap_or_else(PoisonError::into_inner).clone();
        let is_tag = language.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
        if language == "en" || !is_tag {
            return None;
        }
        let file = self.folder.join("locales").join(format!("{language}.json"));
        let mut read = Vec::new();
        let file = File::open(file).and_then(|file| file.take(WORDS).read_to_end(&mut read));
        let messages = file.ok().and_then(|_| serde_json::from_slice(&read).ok());
        Some(Box::new(Words { language, messages: messages.unwrap_or_default() }))
    }
}

/// An open view.
struct Asked {
    contribution: String,
    /// What it was last asked with ([`identity`]).
    about: u64,
    /// The clips of a list it knows, by their versions.
    clips: Vec<(ClipId, u64)>,
}

/// What a start works with, on its own thread.
struct Runner {
    run: Arc<Run>,
    works: Works,
    asked: HashMap<ViewId, Asked>,
    clicks: Clicks,
    /// The processor time of earlier starts.
    cpu_before: u64,
}

impl Runner {
    fn new(run: &Arc<Run>) -> Result<Self, String> {
        let own = Arc::clone(run);
        let works = Works::load(run, move |question| own.answer(question))?;
        let cpu_before = run.usage.cpu_ms.load(Ordering::Relaxed);
        Ok(Self {
            run: Arc::clone(run),
            works,
            asked: HashMap::new(),
            clicks: Clicks::default(),
            cpu_before,
        })
    }

    fn work(&mut self) -> Result<(), String> {
        self.give(&ToAddon::Setup, None)?;
        self.run.send(Event::Began { addon: self.run.package.id.clone(), run: self.run.run });
        while let Some(taken) = self.run.mail.take() {
            let (addon, run) = (self.run.package.id.clone(), self.run.run);
            match taken {
                Taken::Letter(letter) => {
                    let of_a_clip = letter.of_a_clip();
                    let done = self.turn(*letter);
                    // Behind all it said, also when that ends it: the core knows whether it counted.
                    if let Some(letter) = of_a_clip {
                        self.run.send(Event::Heard { addon, run, letter });
                    }
                    done?;
                }
                Taken::Held => self.run.send(Event::Held { addon, run }),
                // With a view open it stays, so nobody has to think about it.
                Taken::Quiet(until) if self.asked.keys().all(|view| *view == STORAGE) => {
                    self.run.send(Event::Quiet { addon, run, until });
                }
                Taken::Quiet(_) => {}
            }
        }
        Ok(())
    }

    fn turn(&mut self, letter: Letter) -> Result<(), String> {
        let by = self.behind(&letter);
        let Some(mut message) = self.opened(letter) else { return Ok(()) };
        for ahead in ahead_of(&mut message) {
            self.give(&ahead, by)?;
        }
        self.give(&message, by)?;
        if let ToAddon::Act { view, .. } = message {
            self.run.shared.windows.done(view);
        }
        Ok(())
    }

    /// The click behind a letter (module doc).
    fn behind(&mut self, letter: &Letter) -> Option<Turn> {
        match letter {
            Letter::Act { click, .. } if !click.is_waited_for => {
                Some(Turn::passing(*click, self.run.shared.world.now()))
            }
            Letter::Act { click, .. } | Letter::Run { click, .. } => {
                Some(Turn::of(*click, self.run.shared.world.now()))
            }
            Letter::Message(message) => self.clicks.turn(message, self.run.shared.world.now()),
            Letter::Show { .. } | Letter::Gifts { .. } | Letter::Event { .. } => None,
        }
    }

    /// The message a letter means now; `None` for one that means nothing any more.
    fn opened(&mut self, letter: Letter) -> Option<ToAddon> {
        match letter {
            Letter::Show { view, contribution, about, is_again } => {
                let clips = clips_for(&about, &self.run.shared.library);
                let wall = self.run.shared.wall();
                self.run.walls.hears(&about, &wall, For::View);
                let own = Asked {
                    contribution: contribution.clone(),
                    about: identity(&about, &clips, &wall),
                    clips: listed(&about, &clips),
                };
                let was = self.asked.remove(&view).filter(|_| is_again);
                let is_same = was.as_ref().is_some_and(|was| was.about == own.about);
                let update = was.and_then(|was| update(view, &was.clips, &own.clips, &clips));
                self.asked.insert(view, own);
                if is_same {
                    return None;
                }
                if update.is_some() {
                    return update;
                }
                let Some(subject) = subject(about, &clips, (&self.run.package.id, &wall)) else {
                    // Its clip is gone: the place is empty until the clip is back.
                    self.show(view, 0, Blob(encode(&Content::Nothing)));
                    return None;
                };
                self.sees(&subject);
                Some(ToAddon::Show { view, contribution, subject })
            }
            Letter::Run { contribution, about, wall, .. } => {
                let clips = clips_for(&about, &self.run.shared.library);
                self.run.walls.hears(&about, &wall, For::Run);
                let subject = subject(about, &clips, (&self.run.package.id, &wall))?;
                self.sees(&subject);
                Some(ToAddon::Run { contribution, subject })
            }
            Letter::Gifts { ticket, gifts } => Some(ToAddon::Progress { ticket, data: gifts }),
            Letter::Act { view, revision, action, value, .. } => {
                let revision = self.run.own(revision)?;
                Some(ToAddon::Act { view, revision, action, value })
            }
            Letter::Event { topic, data, .. } => Some(ToAddon::Event { topic, data }),
            Letter::Message(message) => {
                match &message {
                    ToAddon::Hide(view) => {
                        self.asked.remove(view);
                        if self.asked.is_empty() {
                            self.run.inputs.forget();
                        }
                    }
                    // The file may be another one by now.
                    ToAddon::Changed(Changed::Clips(_)) => self.run.inputs.forget(),
                    _ => {}
                }
                Some(message)
            }
        }
    }

    /// Remembers whether the add-on got clips to see.
    fn sees(&self, subject: &Subject) {
        let has = matches!(
            subject,
            Subject::Clip(_) | Subject::Clips(_) | Subject::Library { .. } | Subject::Frames { .. }
        );
        if has {
            self.run.has_clips.store(true, Ordering::SeqCst);
        }
    }

    /// What a message calls, as its author named it.
    fn called<'a>(&'a self, message: &'a ToAddon) -> &'a str {
        let title = |id: &'a str| {
            let all = &self.run.package.setup.contributions;
            let own = all.iter().find(|own| own.id == id && !own.title.is_empty());
            own.map_or(id, |own| &own.title)
        };
        match message {
            ToAddon::Show { contribution, .. } | ToAddon::Run { contribution, .. } => {
                title(contribution)
            }
            ToAddon::Act { view, .. }
            | ToAddon::Ahead { view, .. }
            | ToAddon::Update { view, .. } => {
                self.asked.get(view).map_or("a view", |own| title(&own.contribution))
            }
            ToAddon::Event { topic, .. } => topic,
            ToAddon::Call { method, .. } => method,
            ToAddon::Setup => "setup",
            ToAddon::Done { .. } | ToAddon::Progress { .. } => "after a wait",
            ToAddon::Hide(_) | ToAddon::Changed(_) | ToAddon::Newer => "after a change",
        }
    }

    fn give(&mut self, message: &ToAddon, by: Option<Turn>) -> Result<(), String> {
        let answers = self.works.handle(message);
        let usage = &self.run.usage;
        let memory = u64::try_from(self.works.memory()).unwrap_or(u64::MAX);
        usage.memory.store(memory, Ordering::Relaxed);
        let worked = u64::try_from(thread_time().as_millis()).unwrap_or(u64::MAX);
        usage.cpu_ms.store(self.cpu_before.saturating_add(worked), Ordering::Relaxed);
        self.deliver(answers.map_err(|trap| format!("'{}': {trap}", self.called(message)))?, by);
        Ok(())
    }

    fn deliver(&mut self, said: Vec<FromAddon>, by: Option<Turn>) {
        let mut others = Vec::new();
        for said in said {
            match &said {
                FromAddon::Do { ticket, op } => {
                    if let Some(turn) = by {
                        self.clicks.begins(*ticket, op, turn);
                    }
                }
                FromAddon::Cancel(ticket) => self.clicks.forget(*ticket),
                _ => {}
            }
            match said {
                FromAddon::Shown { view, revision, content } => self.show(view, revision, content),
                // What it keeps for itself is written here, so the next value of the same name
                // waits for this one.
                FromAddon::Do { ticket, op: Op::Save { name, value } } => {
                    self.kept(ticket, &name, |keep| keep.save(&name, &value));
                }
                FromAddon::Do { ticket, op: Op::KeepPicture { name, data } } => {
                    if self.kept(ticket, &name, |keep| keep.keep_picture(&name, &data)) {
                        let addon = self.run.package.id.clone();
                        self.run.send(Event::PictureKept { addon, name });
                    }
                }
                FromAddon::Log { level, text } => {
                    self.log(level, &text);
                    others.push(FromAddon::Log { level, text });
                }
                other => others.push(other),
            }
        }
        if !others.is_empty() {
            self.run.mail.may_say();
            let (addon, run) = (self.run.package.id.clone(), self.run.run);
            let by = by.map(|turn| turn.click);
            self.run.send(Event::Said { addon, run, by, said: others });
        }
    }

    /// `revision` is the add-on's own.
    fn show(&self, view: ViewId, revision: u64, content: Blob) {
        if view == STORAGE || is_for_a_point(view) {
            // It says what it said before.
            if content.0.is_empty() {
                return;
            }
            let (addon, run) = (self.run.package.id.clone(), self.run.run);
            return self.run.send(if view == STORAGE {
                Event::Declared { addon, run, content }
            } else {
                Event::Gave { addon, run, view, content }
            });
        }
        let told = self.run.told(revision);
        self.run.life.while_living(|| self.run.shared.windows.show(view, told, content));
    }

    /// Writes something the add-on keeps, and answers the operation; whether it is written.
    fn kept(
        &self,
        ticket: Ticket,
        name: &str,
        write: impl FnOnce(&Keep) -> std::io::Result<()>,
    ) -> bool {
        let Some(written) = self.run.life.while_living(|| write(&self.run.keep)) else {
            return false;
        };
        let is_written = written.is_ok();
        let result = written.map(|()| Blob::default()).map_err(|error| {
            tracing::warn!("{}: `{name}` was not kept: {error}", self.run.package.id);
            keep::fault_of(&format!("`{name}`"), &error)
        });
        self.run.mail.send(Letter::Message(ToAddon::Done { ticket, result }));
        is_written
    }

    fn log(&self, level: Level, text: &str) {
        let addon = &self.run.package.id;
        match level {
            Level::Debug => tracing::debug!("{addon}: {text}"),
            Level::Info => tracing::info!("{addon}: {text}"),
            Level::Warning => tracing::warn!("{addon}: {text}"),
            Level::Error => tracing::error!("{addon}: {text}"),
        }
    }
}

/// What a view is about right now, as a number: the clips by their versions, not their bytes.
fn identity(about: &About, clips: &Clips, wall: &Wall) -> u64 {
    let mut hasher = DefaultHasher::new();
    about.hash(&mut hasher);
    let mut version = |id: &ClipId| clips.get(*id).map(|held| held.version).hash(&mut hasher);
    match about.itself() {
        About::Clip(id) | About::Frames { clip: id, .. } => version(id),
        About::Clips(ids) => ids.iter().for_each(version),
        About::Wall => wall.id.hash(&mut hasher),
        About::Library(game) => clips.of_game(game).for_each(|held| version(&held.clip.id)),
        About::None | About::Whether(_) | About::Game(_) | About::Shown(_) | About::Own(_) => {}
    }
    hasher.finish()
}

/// The library, for what is about clips. Anything else is shown while the first scan after the
/// start still reads it, which takes a while for a large one.
fn clips_for(about: &About, library: &Library) -> Arc<Clips> {
    match about.itself() {
        About::None
        | About::Whether(_)
        | About::Game(_)
        | About::Shown(_)
        | About::Wall
        | About::Own(_) => Arc::default(),
        About::Clip(id) | About::Frames { clip: id, .. } => library.some(slice::from_ref(id)),
        About::Clips(ids) => library.some(ids),
        About::Library(_) => library.clips(),
    }
}

/// The clips of a list, by their versions; none for anything else.
fn listed(about: &About, clips: &Clips) -> Vec<(ClipId, u64)> {
    let own = |held: &Arc<Held>| (held.clip.id, held.version);
    match about {
        About::Clips(ids) => ids.iter().filter_map(|id| clips.get(*id)).map(own).collect(),
        About::Library(game) => clips.of_game(game).map(own).collect(),
        _ => Vec::new(),
    }
}

/// What makes the list `now` of the list `was`; `None` where the whole list is the shorter way.
fn update(
    view: ViewId,
    was: &[(ClipId, u64)],
    now: &[(ClipId, u64)],
    clips: &Clips,
) -> Option<ToAddon> {
    let known: HashMap<ClipId, u64> = was.iter().copied().collect();
    let new = now.iter().filter(|(id, version)| known.get(id) != Some(version));
    let new: Vec<ClipId> = new.map(|(id, _)| *id).collect();
    if was.is_empty() || new.len() > PORTION.min(now.len() / 2) {
        return None;
    }
    let is_there: HashSet<ClipId> = now.iter().map(|(id, _)| *id).collect();
    let gone = was.iter().map(|(id, _)| *id).filter(|id| !is_there.contains(id)).collect();
    let clips = new.iter().filter_map(|id| clips.get(*id)).map(|held| held.clip.clone()).collect();
    Some(ToAddon::Update { view, clips, gone })
}

/// Takes from a long list what goes ahead of it, so no message is larger than its portion.
fn ahead_of(message: &mut ToAddon) -> Vec<ToAddon> {
    let ToAddon::Show { view, subject, .. } = message else { return Vec::new() };
    let view = *view;
    let subject = if let Subject::Whether(about) = subject { &mut **about } else { subject };
    let (Subject::Clips(clips) | Subject::Library { clips, .. }) = subject else {
        return Vec::new();
    };
    let mut ahead = Vec::new();
    while clips.len() > PORTION {
        let rest = clips.split_off(PORTION);
        ahead.push(ToAddon::Ahead { view, clips: std::mem::replace(clips, rest) });
    }
    ahead
}

/// The made-up clip ([`ClipId::SAMPLE`]).
fn sample() -> Clip {
    Clip { id: ClipId::SAMPLE, ..Clip::default() }
}

/// What a letter to `addon` is about, with the clips filled in; `None` when its one clip is gone.
pub(crate) fn subject(
    about: About,
    clips: &Clips,
    (addon, wall): (&str, &Wall),
) -> Option<Subject> {
    let clip = |id: ClipId| clips.get(id).map(|held| Box::new(held.clip.clone()));
    let held = |ids: &[ClipId]| -> Vec<Clip> {
        ids.iter().filter_map(|id| clips.get(*id)).map(|held| held.clip.clone()).collect()
    };
    Some(match about {
        About::None => Subject::None,
        About::Whether(about) => Subject::Whether(Box::new(subject(*about, clips, (addon, wall))?)),
        About::Game(game) => Subject::Game(game),
        About::Clip(id) => Subject::Clip(clip(id)?),
        About::Clips(ids) => Subject::Clips(held(&ids)),
        About::Library(game) => {
            let clips = clips.of_game(&game).map(|held| held.clip.clone()).collect();
            Subject::Library { game, clips }
        }
        About::Frames { clip: id, from, step_us, count, drawn, .. } => {
            let drawn = Box::new(decode(&drawn.0).ok()?);
            let clip = if id == ClipId::SAMPLE { Box::new(sample()) } else { clip(id)? };
            Subject::Frames { clip, from, step_us, count, drawn }
        }
        About::Shown(key) => Subject::Shown(key),
        About::Wall => Subject::Wall(wall.told_to(addon)),
        About::Own(own) => Subject::Own(own),
    })
}

/// Where a test looks at what an add-on's thread still has once it said that it ended.
#[cfg(test)]
pub(crate) mod seam {
    use std::sync::{Mutex, MutexGuard};

    static HELD: Mutex<()> = Mutex::new(());

    /// Every such thread stays behind its last word until this is let go of.
    pub(crate) fn hold() -> MutexGuard<'static, ()> {
        HELD.lock().unwrap()
    }

    pub(super) fn after_the_last_word() {
        drop(HELD.lock());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn what_is_about_no_clip_does_not_wait_for_the_library() {
        // Nothing ever reads this one.
        let library = Library::default();
        for about in [About::None, About::Game("cs2".to_owned()), About::Own(Blob::default())] {
            assert!(clips_for(&about, &library).get(ClipId(1)).is_none());
        }
    }

    #[test]
    fn a_start_that_is_over_writes_nothing_and_its_end_waits_for_what_it_writes() {
        let (life, written) = (Arc::new(Life::default()), Arc::new(Mutex::new(Vec::new())));
        let ending = life.while_living(|| {
            let (own, after, (began, is_there)) =
                (Arc::clone(&life), Arc::clone(&written), channel());
            let ending = thread::spawn(move || {
                began.send(()).unwrap();
                own.end();
                after.lock().unwrap().push("the next start");
            });
            is_there.recv().unwrap();
            written.lock().unwrap().push("the old one");
            ending
        });
        ending.unwrap().join().unwrap();
        assert_eq!(life.while_living(|| written.lock().unwrap().push("too late")), None);
        assert_eq!(*written.lock().unwrap(), ["the old one", "the next start"]);
    }

    #[test]
    fn a_long_list_comes_in_portions_and_in_its_order() {
        let clip = |id| Clip { id: ClipId(id), ..Clip::default() };
        let ids = 1..=2 * PORTION as u128 + 3;
        let subject = Subject::Clips(ids.clone().map(clip).collect());
        let mut message = ToAddon::Show { view: ViewId(1), contribution: String::new(), subject };

        let mut all = ahead_of(&mut message);
        all.push(message);

        let portions: Vec<Vec<Clip>> = all
            .into_iter()
            .filter_map(|message| match message {
                ToAddon::Ahead { clips, .. }
                | ToAddon::Show { subject: Subject::Clips(clips), .. } => Some(clips),
                _ => None,
            })
            .collect();
        assert_eq!(portions.iter().map(Vec::len).collect::<Vec<_>>(), [PORTION, PORTION, 3]);
        assert!(portions.concat().iter().map(|clip| clip.id.0).eq(ids));
    }
}
