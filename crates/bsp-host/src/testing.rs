//! What the host does with clips and with what an add-on keeps, without its threads and its pipe:
//! for a test that runs an add-on in its own process and reads the files afterwards.

use std::io;
use std::path::PathBuf;

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::link::About;
use backspin_contract::op::{Answer, ClipOp, Fault, Question};
use backspin_contract::package::Package;
use backspin_contract::place::Subject;
use bsp_cloud::KeyStore;
use bsp_store::AppPaths;

use crate::keep::{By, Keep};
use crate::library::{Desk, Library};
use crate::runner;
use crate::runner::input::Inputs;

/// The clips of a library, read and changed as the host does it, each time at once.
pub struct Clips {
    library: Library,
    desk: Desk,
}

impl Clips {
    pub fn read(paths: AppPaths) -> Self {
        let library = Library::default();
        let mut desk = Desk::new(paths, PathBuf::new(), library.clone(), Box::new(|_| {}));
        desk.scan();
        Self { library, desk }
    }

    /// Reads these again; an empty list means all.
    pub fn look(&mut self, clips: &[ClipId]) {
        self.desk.look(clips);
    }

    /// Changes clips for the add-on `addon`: which ones changed, and how it went.
    pub fn change(&mut self, addon: &str, op: &ClipOp) -> (Vec<ClipId>, Result<(), Fault>) {
        self.desk.change(addon, op)
    }

    /// What a view about `about` gets; `None` when its one clip is gone.
    pub fn subject(&self, about: About) -> Option<Subject> {
        runner::subject(about, &self.library.clips())
    }
}

/// What an add-on keeps, with what the user had before it.
pub struct Kept {
    id: String,
    keep: Keep,
    inputs: Inputs,
}

impl Kept {
    pub fn open(paths: &AppPaths, package: &Package) -> Self {
        let keep = Keep::open(paths, package, KeyStore::in_memory());
        Self { id: package.id.clone(), keep, inputs: Inputs::default() }
    }

    pub fn save(&self, name: &str, value: &Blob) -> io::Result<()> {
        self.keep.save(name, value)
    }

    pub fn change_settings(&self, game: Option<&str>, values: &Blob) -> io::Result<()> {
        self.keep.change_settings(game, values, By::AddOn)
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
            Question::Settings { game } => Answer::Settings(self.keep.settings(game.as_deref())),
            Question::Saved(name) => Answer::Saved(self.keep.saved(name)),
            Question::HasSecret(name) => Answer::HasSecret(self.keep.has_secret(name)),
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
