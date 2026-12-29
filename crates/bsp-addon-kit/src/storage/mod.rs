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
//!   so the host never waits for a copy that ends. No loop runs before an add-on said where.
//! - **No key** is in what the add-on says: it names its secrets, and the target gets them when it
//!   is built ([`Ground::secret`]).
//! - **The names** clips know their copies by ([`name_in_sidecars`]) are older than the add-ons.
//!
//! | Module | What it is |
//! |---|---|
//! | `desk` | the place on the control thread: its gates, its test, what the add-on asks |
//! | `place` | the way to the place, and what the threads that serve the app know of it |
//! | `missing` | the clips that lie there and are not in this library |
//! | `memory` | what is kept about it: the last test, the line's speed, a pause |
//! | `links` | the files that public links play |
//! | `signed` | a place whose addresses the add-on signs ([`Signs`]) |

mod desk;
mod links;
mod memory;
mod missing;
mod place;
mod signed;

use std::io;
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use backspin_contract::Blob;
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::storage::{self as said, StorageOp, StorageState};
use bsp_addon::CONTRACT;
use bsp_addon::manifest::{Hosts, Manifest};
use bsp_cloud::KeyStore;
use bsp_cloud::secret::Secret;
use bsp_cloud::wait::StopSignal;
use bsp_ipc::ClientId;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::Clock;
use bsp_store::AppPaths;

pub use self::links::keep_link_files;
pub use self::memory::Before;
pub use self::signed::Signs;

use self::desk::{Mail, PlaceDesk};
use self::memory::{Memory, Standing};
use self::place::Reached;
use crate::copies::Shows;
use crate::copies::mailbox::Post;
use crate::copies::own::FilmStrip;
use crate::copies::run::{self, Ended, Package, Parts, Setup};
use crate::export::{Exporter, InFront};
use crate::pacing::Pacing;

/// Reads a secret of the add-on by its name; `None` for one nobody gave.
pub type Secrets = Arc<dyn Fn(&str) -> io::Result<Option<Secret>> + Send + Sync>;

/// What an ask came to.
pub type Answer = Box<dyn FnOnce(Result<Blob, Fault>) + Send>;

/// Who asks for something ([`Storage::ask`]).
pub struct Asked {
    /// Hears how far it is, 0 to 1.
    pub told: Arc<dyn Fn(f32) + Send + Sync>,
    /// Ends it early.
    pub stop: Arc<StopSignal>,
    /// Hears what it came to, on a thread of the storage.
    pub answer: Answer,
}

/// What a storage runs on: the user's folders, pipes and secrets, or a test's.
#[derive(Clone)]
pub struct Ground {
    /// The id clips know their copies by ([`name_in_sidecars`]).
    pub id: AddonId,
    pub version: String,
    pub paths: AppPaths,
    pub clock: Arc<dyn Clock>,
    pub pacing: Pacing,
    /// The recorder's pipe, for its word on games.
    pub recorder_pipe: String,
    /// The pipe the app plays from and asks about clips on.
    pub app_pipe: String,
    /// What the data pipes are named by.
    pub data_pipes: String,
    /// The mark that lets one program at a time look after this place.
    pub instance: String,
    pub secret: Secrets,
    pub signs: Arc<dyn Signs>,
    /// Makes the files of public links, and their preview strips.
    pub exporter: Arc<dyn Exporter>,
    pub film_strip: FilmStrip,
    /// Hears how it goes, at most once a second while clips are on their way, and `None` once no
    /// place is looked after any more. The app reaches the storage from the first state on. It is
    /// called on the storage's threads.
    pub tell: Arc<dyn Fn(Option<StorageState>) + Send + Sync>,
    /// Hears of a clip whose sidecar changed: its copy was recorded, its video left or came back.
    pub changed: Arc<dyn Fn(ClipId) + Send + Sync>,
}

/// The id under which clips know the copies of the add-on `addon`. The first two storages wrote it
/// into sidecars under other names than their packages have now.
pub fn name_in_sidecars(addon: &str) -> &str {
    match addon {
        "network-share" => "share",
        "s3-storage" => "cloud-s3",
        other => other,
    }
}

/// What the keeper is told.
enum Word {
    Declare(Option<Box<said::Storage>>),
    SecretsChanged,
    Ask(StorageOp, Asked),
}

/// The storage of one add-on (module doc). Dropped, it ends, and waits for what is on its way to
/// hang up.
pub struct Storage {
    words: Option<Sender<Word>>,
    keeper: Option<JoinHandle<()>>,
}

impl Storage {
    pub fn new(ground: Ground) -> io::Result<Self> {
        let (words, heard) = channel();
        let keeper = std::thread::Builder::new()
            .name("storage-keeper".to_owned())
            .spawn(move || keep(&ground, &heard))?;
        Ok(Self { words: Some(words), keeper: Some(keeper) })
    }

    /// What the add-on says now; `None` while no place is set up, or it is off.
    pub fn declare(&self, storage: Option<said::Storage>) {
        self.send(Word::Declare(storage.map(Box::new)));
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
                if running.take().is_some() {
                    (ground.tell)(None);
                }
            }
            Word::Declare(Some(storage)) => {
                // Another kind of place has other words and other gates: it starts anew.
                running.take_if(|own| !own.fits(&storage));
                if let Some(own) = &running {
                    own.post.own(Mail::Declared(storage));
                } else {
                    match Running::start(ground, *storage) {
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
    }
}

fn fault(kind: FaultKind, text: impl Into<String>) -> Fault {
    Fault { kind, text: text.into() }
}

/// The loop at work on its thread.
struct Running {
    post: Post<Mail>,
    /// What cannot change while it runs.
    shape: Shape,
    thread: Option<JoinHandle<()>>,
}

/// The kind of place, and whether it lies beyond the user's line.
type Shape = (std::mem::Discriminant<said::Target>, bool);

fn shape_of(storage: &said::Storage) -> Shape {
    (std::mem::discriminant(&storage.target), storage.line.is_some())
}

impl Running {
    fn start(ground: &Ground, storage: said::Storage) -> io::Result<Self> {
        let shape = shape_of(&storage);
        let (started, post) = sync_channel(1);
        let ground = ground.clone();
        let name = format!("storage-{}", ground.id);
        let thread = std::thread::Builder::new().name(name).spawn(move || {
            let id = ground.id.clone();
            match serve(ground, storage, started) {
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
        Ok(Self { post, shape, thread: Some(thread) })
    }

    fn fits(&self, storage: &said::Storage) -> bool {
        self.shape == shape_of(storage)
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
    storage: said::Storage,
    started: std::sync::mpsc::SyncSender<Post<Mail>>,
) -> io::Result<Ended> {
    let package = Package {
        id: ground.id.clone(),
        manifest: manifest(&ground, &storage.name),
        log: "",
        name: "A storage",
    };
    let setup = Setup {
        paths: ground.paths.clone(),
        clock: Arc::clone(&ground.clock),
        recorder_pipe: ground.recorder_pipe.clone(),
        addon_pipe: ground.app_pipe.clone(),
        data_pipes: ground.data_pipes.clone(),
        instance: ground.instance.clone(),
        keys: KeyStore::of_addon(ground.id.as_str()),
        pacing: ground.pacing.clone(),
        in_front: Arc::new(InFront::default()),
        system_language: bsp_i18n::language(),
        own_process: false,
        has_switch: false,
    };
    run::serve(package, setup, move |own| {
        let _gone = started.send(own.post.clone());
        let memory = Memory::load(&ground.paths, &ground.id, &storage.target);
        let standing = Arc::new(Mutex::new(Standing::new(storage, memory)));
        let way = place::Way::new(&ground, &own, Arc::clone(&standing));
        let state = Arc::<Mutex<StorageState>>::default();
        let told = Told {
            state: Arc::clone(&state),
            tell: Arc::clone(&ground.tell),
            changed: Arc::clone(&ground.changed),
        };
        Parts {
            desk: PlaceDesk::new(&ground, way.clone(), &own, state),
            place: Arc::new(Reached::new(way)),
            shows: Arc::new(told),
        }
    })
}

/// What the app hears with `Hello`: a program of contract 2 without a page.
fn manifest(ground: &Ground, name: &str) -> Manifest {
    Manifest {
        id: ground.id.as_str().to_owned(),
        name: name.to_owned(),
        description: String::new(),
        version: ground.version.clone(),
        author: String::new(),
        contract: CONTRACT,
        exe: None,
        background: true,
        hosts: Hosts::default(),
        permissions: Vec::new(),
        own_window: false,
        views: Vec::new(),
        capabilities: Vec::new(),
        translations: std::collections::BTreeMap::new(),
    }
}

/// Tells the host how it goes, where a program would draw its page.
struct Told {
    state: Arc<Mutex<StorageState>>,
    tell: Arc<dyn Fn(Option<StorageState>) + Send + Sync>,
    changed: Arc<dyn Fn(ClipId) + Send + Sync>,
}

impl Shows for Told {
    fn open(&self, _by: (ClientId, u32), _section: &str) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }

    fn close(&self, _by: (ClientId, u32)) {}

    fn gone(&self, _client: ClientId) {}

    fn draw_again(&self) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner).clone();
        (self.tell)(Some(state));
    }

    fn clip_changed(&self, clip: &str) {
        if let Ok(clip) = clip.parse() {
            (self.changed)(clip);
        }
    }

    fn close_all(&self) {}
}
