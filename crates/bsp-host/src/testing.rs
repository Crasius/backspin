//! What the host does with clips and with what an add-on keeps, without its threads and its pipe:
//! for a test that runs an add-on in its own process and reads the files afterwards.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, ShownWall};
use backspin_contract::message::{FromAddon, ToAddon};
use backspin_contract::op::{Answer, ClipOp, Fault, Question};
use backspin_contract::package::Package;
use backspin_contract::place::Subject;
use backspin_contract::view::Guest;
use bsp_cloud::KeyStore;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use ureq::http::Uri;

use crate::keep::{By, Keep};
use crate::library::{Desk, Library};
use crate::runner::input::Inputs;
use crate::runner::walls::Wall;
use crate::world::World;
use crate::{runner, takeover};

pub use crate::points::{Asked, Points, Step};

/// What a test puts in the place of the world outside the host.
#[derive(Default)]
pub struct InTest {
    /// Runs every add-on in this process, and none from its package.
    pub native: Option<Natives>,
    pub doors: Doors,
}

/// Who has something in a region or an area while these packages are on, in this order.
pub fn guests(on: &[Package], region: &str) -> Vec<Guest> {
    crate::core::guests(on).remove(region).unwrap_or_default()
}

/// Answers what an add-on asks while it works.
pub type Answers = Box<dyn Fn(Question) -> Answer>;
/// An add-on at work in this process: it takes a message and says what comes of it.
pub type Native = Box<dyn FnMut(ToAddon) -> Vec<FromAddon>>;
/// Starts the add-on of an id, on the thread that is its own.
pub type Natives = Arc<dyn Fn(&str, Answers) -> Native + Send + Sync>;

/// The services that stand on this PC in a test: the host of each, and where it is reached.
#[derive(Clone, Default)]
pub struct Doors(pub Arc<Vec<(&'static str, String)>>);

impl Doors {
    pub(crate) fn of(&self, address: &Uri) -> Option<Uri> {
        let (_, door) = self.0.iter().find(|(host, _)| address.host() == Some(*host))?;
        let path = address.path_and_query().map_or("/", |own| own.as_str());
        format!("{door}{path}").parse().ok()
    }
}

/// Hands `message` to `native`; its panic as the end a module's trap is.
pub(crate) fn handle(native: &mut Native, message: &ToAddon) -> Result<Vec<FromAddon>, String> {
    let message = message.clone();
    catch_unwind(AssertUnwindSafe(|| native(message))).map_err(|_panic| "it panicked".to_owned())
}

/// The clips of a library, read and changed as the host does it, each time at once.
pub struct Clips {
    library: Library,
    desk: Desk,
    wall: Wall,
}

impl Clips {
    pub fn read(catalogue: Arc<Catalogue>) -> Self {
        let library = Library::default();
        let mut desk = Desk::new(catalogue, PathBuf::new(), library.clone(), Box::new(|_| {}));
        desk.load();
        Self { library, desk, wall: Wall::default() }
    }

    /// The wall shows this by now.
    pub fn wall_shows(&mut self, shown: ShownWall) {
        self.wall = Wall { id: self.wall.id + 1, shown };
    }

    /// Reads these again; an empty list means all.
    pub fn look(&mut self, clips: &[ClipId]) {
        self.desk.look(clips);
        self.desk.tell_news(&[]);
    }

    /// Changes clips for the add-on `addon`: which ones changed, and how it went.
    pub fn change(&mut self, addon: &str, op: &ClipOp) -> (Vec<ClipId>, Result<(), Fault>) {
        let done = self.desk.change(addon, op);
        self.desk.tell_news(&[]);
        done
    }

    /// What a view of `addon` about `about` gets; `None` when its one clip is gone.
    pub fn subject(&self, addon: &str, about: About) -> Option<Subject> {
        runner::subject(about, &self.library.clips(), (addon, &self.wall))
    }
}

/// What an add-on keeps, with what the user had before it.
pub struct Kept {
    id: String,
    keep: Keep,
    inputs: Inputs,
    paths: AppPaths,
}

impl Kept {
    /// `secrets` holds what it is given, and what the user had before it ([`KeyStore::before`]).
    pub fn open(paths: &AppPaths, package: &Package, secrets: KeyStore) -> io::Result<Self> {
        let keep = Keep::open((paths, &World::default()), package, secrets);
        let _was_on = takeover::take_over(&package.id, paths, &keep)?;
        let (id, paths) = (package.id.clone(), paths.clone());
        Ok(Self { id, keep, inputs: Inputs::default(), paths })
    }

    pub fn save(&self, name: &str, value: &Blob) -> io::Result<()> {
        self.keep.save(name, value)
    }

    pub fn change_settings(&self, game: Option<&str>, values: &Blob) -> io::Result<()> {
        self.keep.change_settings(game, values, By::AddOn)
    }

    /// Keeps a secret the user entered, or removes it when it is empty.
    pub fn set_secret(&self, name: &str, value: String) -> io::Result<()> {
        self.keep.set_secret(name, value)
    }

    pub fn has_secret(&self, name: &str) -> bool {
        self.keep.has_secret(name)
    }

    /// Clips changed: the files that were recorded beside them may be others.
    pub fn clips_changed(&self) {
        self.inputs.forget();
    }

    /// Answers what an add-on asks of its clips, of what was recorded beside them and of what it kept;
    /// `None` for anything else.
    pub fn answer(&self, question: &Question, clips: &Clips) -> Option<Answer> {
        let library = clips.library.clips();
        Some(match question {
            Question::Clip(id) => {
                Answer::Clip(library.get(*id).map(|held| Box::new(held.clip.clone())))
            }
            Question::Clips(query) => Answer::Clips(library.find(query, &self.id)),
            Question::Described => Answer::Described(Box::new(library.described().clone())),
            Question::OnWall { first, count, .. } => {
                Answer::OnWall(clips.wall.clips(&library, *first, *count))
            }
            Question::Settings { game } => Answer::Settings(self.keep.settings(game.as_deref())),
            Question::Saved(name) => Answer::Saved(self.keep.saved(name)),
            Question::HasSecret(name) => Answer::HasSecret(self.keep.has_secret(name)),
            Question::Plays { clip, account } => {
                let clip = library.get(*clip).map(|held| &**held);
                Answer::Plays(runner::plays(&self.paths, clip, (&self.id, account)))
            }
            Question::AboutInput(clip) => {
                Answer::AboutInput(self.inputs.about(&clips.library, *clip).map(Box::new))
            }
            Question::Input { clip, from, to } => {
                let input = self.inputs.between(&clips.library, *clip, (*from, *to));
                Answer::Input(input.map(Box::new))
            }
            _ => return None,
        })
    }
}
