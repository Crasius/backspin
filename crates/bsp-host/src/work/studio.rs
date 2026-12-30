//! Videos, sound and pictures for add-ons: `bsp_studio` behind the seam ([`StudioWork`]).
//!
//! The studio is made with the first piece of work, which also empties its folder; a host that
//! only shows things has none.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use backspin_contract::clip::ClipId;
use backspin_contract::op::{Fault, FaultKind, MediaOp};
use backspin_contract::view::Picture;
use backspin_contract::{Blob, answer};
use bsp_i18n::t;
use bsp_model::clip::Sidecar;
use bsp_model::time::{Clock as _, QpcClock, utc_offset_minutes};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, ClipEntry, ClipName};
use bsp_store::{AppPaths, settings_file};
use bsp_studio::worker::Recorder;
use bsp_studio::{Cancel, Made, Studio};

use crate::keep;
use crate::library::pictures::Pictures;
use crate::library::{Librarian, Library, fault};
use crate::seams::MediaWork;
use crate::work::Work;

/// The media part of the host (module doc).
pub struct StudioWork {
    /// The recorder's program, which writes the videos.
    program: PathBuf,
    parts: Option<Parts>,
    studio: OnceLock<Result<Studio, String>>,
}

#[derive(Clone)]
struct Parts {
    paths: AppPaths,
    library: Library,
    librarian: Librarian,
    pictures: Pictures,
}

impl StudioWork {
    pub fn new(program: PathBuf) -> Self {
        Self { program, parts: None, studio: OnceLock::new() }
    }

    fn studio(&self) -> Result<&Studio, Fault> {
        let made = self.studio.get_or_init(|| {
            let parts = self.parts.clone().ok_or("the host did not begin")?;
            let folder = parts.paths.studio_dir();
            let program = Box::new(Recorder(self.program.clone()));
            Studio::new(Arc::new(parts), program, Arc::new(QpcClock), folder)
                .map_err(|error| error.to_string())
        });
        made.as_ref().map_err(|error| fault(FaultKind::Failed, error.clone()))
    }
}

impl MediaWork for StudioWork {
    fn begin(
        &mut self,
        paths: AppPaths,
        library: Library,
        librarian: Librarian,
        pictures: Pictures,
    ) {
        self.parts = Some(Parts { paths, library, librarian, pictures });
    }

    fn run(&self, op: MediaOp, work: &Work) -> Result<Blob, Fault> {
        let cancel = Arc::new(Cancel::default());
        let own = Arc::clone(&cancel);
        work.on_cancel(move || own.cancel());
        let told = |part: f32| work.progress(answer::PART, &part);
        let asked = bsp_studio::Work { addon: work.addon(), cancel: &cancel, told: &told };
        let drawn = match &op {
            MediaOp::Draw { name, .. } => Some(name.clone()),
            _ => None,
        };
        let made = self.studio()?.run(op, asked)?;
        if let Some(name) = drawn {
            work.picture_kept(name);
        }
        Ok(match made {
            Made::Nothing => answer::nothing(),
            Made::Clip(clip) => answer::CLIP.write(&clip),
            Made::File(file) => answer::MEDIA.write(&file),
            Made::Samples(samples) => answer::SOUND.write(&samples),
        })
    }

    fn temp_file(&self, addon: &str, name: &str) -> Option<(PathBuf, Vec<ClipId>)> {
        let (file, clip) = self.studio.get()?.as_ref().ok()?.temp(addon, name)?;
        Some((file, vec![clip]))
    }

    fn forget(&self, addon: &str) {
        if let Some(Ok(studio)) = self.studio.get() {
            studio.forget(addon);
        }
    }
}

impl bsp_studio::Library for Parts {
    fn clip(&self, clip: ClipId) -> Result<ClipEntry, Fault> {
        let gone = || fault(FaultKind::Missing, t!("clip.gone"));
        let video = self.library.get(clip).ok_or_else(gone)?.video.clone();
        library::read_entry(&video).map_err(|error| {
            tracing::info!("A clip is not here: {error}");
            fault(FaultKind::Missing, t!("clip.not_here"))
        })
    }

    fn catalogue(&self) -> Arc<Catalogue> {
        Catalogue::now(&self.paths)
    }

    fn place(&self, sidecar: &Sidecar) -> io::Result<ClipName> {
        let paths = self.paths.clone();
        let paths = paths.with_storage(&settings_file::load(&self.paths).settings.storage);
        let local = QpcClock.wall_now().with_offset_minutes(utc_offset_minutes());
        library::new_clip_path(&paths, sidecar, local)
    }

    fn added(&self, entry: ClipEntry) {
        self.librarian.made(entry.video_path);
    }

    fn picture(&self, addon: &str, picture: &Picture) -> Option<Vec<u8>> {
        self.pictures.read(addon, picture)
    }

    fn keep_picture(&self, addon: &str, name: &str, picture: Vec<u8>) -> Result<(), Fault> {
        let file = self.paths.kept_picture_file(addon, name);
        keep::write(&self.paths.addon_data_dir(addon), &file, &picture)
            .map_err(|error| keep::fault_of("The picture", &error))
    }
}
