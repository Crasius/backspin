//! The storage of an add-on the host runs: the upload engine behind one door ([`Storage`]).
//!
//! What goes in is plain data. The add-on says where its clips go
//! ([`backspin_contract::storage::Storage`]: a bucket, a folder in the network, a place whose
//! addresses it signs itself), which ones and when, and the host hands that on with
//! [`Storage::declare`]. What comes out is a state ([`StorageState`]) and the pipe the app's
//! player, menus and cards already speak (`crate::copies::front`). In between runs the one loop
//! every place shares (`crate::copies`): the plan, the gates of a game and of the line, the
//! journals that resume, the proof of each copy, streaming, bringing back.
//!
//! ```text
//!  host ──declare, ask, secrets_changed──► keeper ──► the loop (crate::copies::run)
//!       ◄────────── StorageState ─────────────────────── desk ──► bsp_cloud::target
//! ```
//!
//! - **The keeper** is a thread of its own that starts and ends the loop in the order it was told,
//!   so the host never waits for a copy that ends. No loop runs before an add-on said where. Each
//!   start of it has a number ([`Start`]): the last word of a loop may come after the next one was
//!   asked for, and says nothing about that.
//! - **No key** is in what the add-on says: it names its secrets, and the target gets them when it
//!   is built ([`Ground::secret`]).
//! - **The names** clips know their copies by (`bsp_store::packages::name_in_sidecars`) are older
//!   than the storages.
//!
//! | Module | What it is |
//! |---|---|
//! | `desk` | the place on the control thread: its gates, its test, what the add-on asks |
//! | `end` | the place as an end of a move (`crate::carry`) |
//! | `place` | the way to the place, and what the threads that serve the app know of it |
//! | `missing` | the clips that lie there and are not in this library |
//! | `memory` | what is kept about it: the last test, the line's speed, a pause |
//! | `links` | the files that public links play |
//! | `signed` | a place whose addresses the add-on signs ([`Signs`]) |

mod desk;
mod end;
mod links;
mod memory;
mod missing;
mod place;
mod signed;
mod speed_test;

use std::cell::Cell;
use std::convert::Infallible;
use std::io;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use backspin_contract::Blob;
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::storage::{self as said, Making, StorageOp, StorageState};
use bsp_cloud::gate::Connection;
use bsp_cloud::limit::Limits;
use bsp_cloud::secret::Secret;
use bsp_cloud::wait::StopSignal;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;

pub use self::links::{keep_link_files, plays};
pub use self::memory::Before;
pub use self::signed::Signs;

#[cfg(test)]
pub(crate) use self::end::TO_A_BUCKET;

use self::desk::{Mail, PlaceDesk};
use self::memory::{Memory, Standing};
use self::place::Reached;
use crate::carry::Board;
use crate::copies::Shows;
use crate::copies::hands::FilmStrip;
use crate::copies::mailbox::Post;
use crate::copies::run::{self, Ended, Parts, Setup};
use crate::export::Exporter;
use crate::pacing::Pacing;

/// Reads a secret of the add-on by its name; `None` for one nobody gave.
pub type Secrets = Arc<dyn Fn(&str) -> io::Result<Option<Secret>> + Send + Sync>;

/// What the user calls the storage, in the language they read now (`bsp_store::packages::title_of`). What the
/// add-on calls its place ([`said::Storage::name`]) may be the provider's name.
pub type Title = Arc<dyn Fn() -> String + Send + Sync>;

/// Has the app draw what add-ons show over a clip into a file, as its own exports have it; whether
/// anything is drawn, and only then the file is there. It waits for the app, and ends with the stop.
pub type DrawsLayers = Arc<dyn Fn(ClipId, &Path, &StopSignal) -> Result<bool, Fault> + Send + Sync>;

/// What an ask came to.
pub type Answer = Box<dyn FnOnce(Result<Blob, Fault>) + Send>;

/// One start of the loop ([`Storage::declare`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Start(u64);

/// Hears how the storage goes, and of which start that is.
pub type Tells = Arc<dyn Fn(Start, Option<StorageState>) + Send + Sync>;

/// Every thread that may have a file of this PC open has one, and lets go of it last. So the other end
/// hears when nobody has one any more.
pub type Alive = Sender<Infallible>;

/// Who asks for something ([`Storage::ask`]).
pub struct Asked {
    /// Hears how far the files of a link are.
    pub told: Arc<dyn Fn(Making) + Send + Sync>,
    /// Ends it early.
    pub stop: Arc<StopSignal>,
    /// Hears what it came to, on a thread of the storage.
    pub answer: Answer,
}

/// What a storage runs on: the user's folders, pipes and secrets, or a test's.
#[derive(Clone)]
pub struct Ground {
    /// The id clips know their copies by (`bsp_store::packages::name_in_sidecars`).
    pub id: AddonId,
    pub title: Title,
    pub paths: AppPaths,
    /// The host's hold of the clips.
    pub library: Arc<Catalogue>,
    pub clock: Arc<dyn Clock>,
    pub pacing: Pacing,
    /// The recorder's pipe, for its word on games.
    pub recorder_pipe: String,
    /// The pipe the app plays from and asks about clips on.
    pub app_pipe: String,
    /// The marker that lets one at a time look after this place.
    pub instance: String,
    pub secret: Secrets,
    pub signs: Arc<dyn Signs>,
    /// Makes the files of public links, and their preview strips.
    pub exporter: Arc<dyn Exporter>,
    pub film_strip: FilmStrip,
    /// The user's limits on the line, the same for all storages.
    pub limits: Limits,
    /// Whether this PC is online, and whether that is paid by the megabyte.
    pub connection: AsksConnection,
    /// What add-ons draw over the clip of a link.
    pub layers: DrawsLayers,
    /// Where a move of clips finds this storage while it is there.
    pub board: Arc<Board>,
    /// Hears how it goes, at most once a second while clips are on their way, and `None` once no
    /// place is looked after any more. The app reaches the storage from the first state on. It is
    /// called on the storage's threads.
    pub tell: Tells,
    /// Hears of a clip whose sidecar changed: its copy was recorded, its video left or came back.
    pub changed: Arc<dyn Fn(ClipId) + Send + Sync>,
    /// For whoever needs to know that the last thread is over. The end of a storage does not wait for
    /// all of them: a look at a folder in the network, or a test of it, may hang for minutes.
    pub alive: Alive,
}

/// Asks Windows for the connection, or answers for a test.
pub type AsksConnection = fn() -> io::Result<Connection>;

/// What the keeper is told.
enum Word {
    Declare(Option<(Start, Box<said::Storage>)>),
    SecretsChanged,
    Ask(StorageOp, Asked),
}

/// The storage of one add-on (module doc). Dropped, it ends, and waits for what is on its way to
/// hang up.
pub struct Storage {
    words: Option<Sender<Word>>,
    /// The last start, and what it cannot change while it runs; `None` once it is to end.
    last: Cell<(Start, Option<Shape>)>,
    pacing: Pacing,
    keeper: Option<JoinHandle<()>>,
}

impl Storage {
    pub fn new(ground: Ground) -> io::Result<Self> {
        let (words, heard) = channel();
        let pacing = ground.pacing.clone();
        let keeper = std::thread::Builder::new()
            .name("storage-keeper".to_owned())
            .spawn(move || keep(&ground, &heard))?;
        Ok(Self { words: Some(words), last: Cell::default(), pacing, keeper: Some(keeper) })
    }

    /// What the add-on says now; `None` while no place is set up, or it is off. Returns the start
    /// that looks after it: the one that is there, or the next one after `None` and for another kind
    /// of place, which has other words and other gates.
    pub fn declare(&self, storage: Option<said::Storage>) -> Option<Start> {
        let shape = storage.as_ref().map(shape_of);
        let (Start(last), before) = self.last.get();
        let start = Start(if shape.is_some() && shape != before { last + 1 } else { last });
        self.last.set((start, shape));
        self.send(Word::Declare(storage.map(|own| (start, Box::new(own)))));
        shape.is_some().then_some(start)
    }

    /// The user gave or removed a secret of the add-on.
    pub fn secrets_changed(&self) {
        self.send(Word::SecretsChanged);
    }

    /// Does `op` for `asker`.
    pub fn ask(&self, op: StorageOp, asker: Asked) {
        self.send(Word::Ask(op, asker));
    }

    fn send(&self, word: Word) {
        if let Some(words) = &self.words {
            if let Some(steps) = self.pacing.steps() {
                steps.told();
            }
            // The keeper ends only with this.
            let _ended = words.send(word);
        }
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        self.words = None;
        if let Some(keeper) = self.keeper.take()
            && keeper.join().is_err()
        {
            tracing::error!("A storage's keeper died.");
        }
    }
}

/// The keeper (module doc).
fn keep(ground: &Ground, words: &Receiver<Word>) {
    let mut running: Option<Running> = None;
    while let Ok(word) = words.recv() {
        match word {
            Word::Declare(None) => {
                if let Some(own) = running.take() {
                    let start = own.start;
                    drop(own);
                    (ground.tell)(start, None);
                }
            }
            Word::Declare(Some((start, storage))) => {
                running.take_if(|own| own.start != start);
                if let Some(own) = &running {
                    own.post.own(Mail::Declared(storage));
                } else {
                    match Running::start(ground, start, *storage) {
                        Ok(own) => running = Some(own),
                        Err(error) => tracing::error!("{} did not start: {error}", ground.id),
                    }
                }
            }
            Word::SecretsChanged => {
                if let Some(own) = &running {
                    own.post.own(Mail::SecretsChanged);
                }
            }
            Word::Ask(op, asker) => match &running {
                Some(own) => own.post.own(Mail::Ask(op, asker)),
                None => (asker.answer)(Err(fault(FaultKind::Failed, "No place is set up yet"))),
            },
        }
        if let Some(steps) = ground.pacing.steps() {
            steps.heard();
        }
    }
}

fn fault(kind: FaultKind, text: impl Into<String>) -> Fault {
    Fault { kind, text: text.into() }
}

/// The loop at work on its thread.
struct Running {
    post: Post<Mail>,
    start: Start,
    thread: Option<JoinHandle<()>>,
}

/// The threads that make the files of links. They are waited for once nobody hears them any more, so
/// what they wrote on this PC is gone when the storage is.
type Threads = Arc<Mutex<Vec<JoinHandle<()>>>>;

/// What cannot change while the loop runs: the kind of place, and whether it lies beyond the user's
/// line.
type Shape = (std::mem::Discriminant<said::Target>, bool);

fn shape_of(storage: &said::Storage) -> Shape {
    (std::mem::discriminant(&storage.target), storage.line.is_some())
}

impl Running {
    fn start(ground: &Ground, start: Start, storage: said::Storage) -> io::Result<Self> {
        let (started, post) = sync_channel(1);
        let ground = ground.clone();
        let name = format!("storage-{}", ground.id);
        let thread = std::thread::Builder::new().name(name).spawn(move || {
            let id = ground.id.clone();
            match serve(ground, (start, storage), started) {
                Ok(Ended::Stopped) => {}
                Ok(Ended::OtherInstance) => {
                    tracing::warn!("Another program looks after the storage of {id}.");
                }
                Err(error) => tracing::error!("The storage of {id} ended: {error}"),
            }
        })?;
        let Ok(post) = post.recv() else {
            let _ended = thread.join();
            return Err(io::Error::other("another program looks after it"));
        };
        Ok(Self { post, start, thread: Some(thread) })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.post.stop();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("A storage's thread died.");
        }
    }
}

/// Runs the loop on this thread until it is stopped; `started` gets the way to it.
fn serve(
    ground: Ground,
    (start, storage): (Start, said::Storage),
    started: std::sync::mpsc::SyncSender<Post<Mail>>,
) -> io::Result<Ended> {
    let setup = Setup {
        id: ground.id.clone(),
        paths: ground.paths.clone(),
        library: Arc::clone(&ground.library),
        clock: Arc::clone(&ground.clock),
        recorder_pipe: ground.recorder_pipe.clone(),
        app_pipe: ground.app_pipe.clone(),
        instance: ground.instance.clone(),
        pacing: ground.pacing.clone(),
    };
    let threads = Threads::default();
    let made = Arc::clone(&threads);
    let ended = run::serve(setup, move |own| {
        let _gone = started.send(own.post.clone());
        let memory = Memory::load(&ground.paths, &ground.id, &storage.target);
        let standing = Arc::new(Mutex::new(Standing::new(storage, memory)));
        let way = place::Way::new(&ground, &own, Arc::clone(&standing));
        let state = Arc::<Mutex<StorageState>>::default();
        let told = Told {
            state: Arc::clone(&state),
            start,
            tell: Arc::clone(&ground.tell),
            changed: Arc::clone(&ground.changed),
        };
        Parts {
            desk: PlaceDesk::new(&ground, way.clone(), &own, (state, made)),
            place: Arc::new(Reached::new(way)),
            shows: Arc::new(told),
        }
    });
    let left = std::mem::take(&mut *threads.lock().unwrap_or_else(PoisonError::into_inner));
    for thread in left {
        if thread.join().is_err() {
            tracing::error!("A link's thread died.");
        }
    }
    ended
}

/// Tells the host how it goes.
struct Told {
    state: Arc<Mutex<StorageState>>,
    start: Start,
    tell: Tells,
    changed: Arc<dyn Fn(ClipId) + Send + Sync>,
}

impl Shows for Told {
    fn draw_again(&self) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner).clone();
        (self.tell)(self.start, Some(state));
    }

    fn clip_changed(&self, clip: &str) {
        if let Ok(clip) = clip.parse() {
            (self.changed)(clip);
        }
    }
}
