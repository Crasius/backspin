//! The other thread of the preview: it waits for a save, has cargo build and run the tests, and
//! hands what they show to the window.
//!
//! What is saved while a build runs starts the next one. The window hears of it by [`News`] and is
//! woken once for each.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use bsp_model::time::Timestamp;

use super::gallery;
use crate::project::Project;
use crate::saves::{Save, Saves, Watched};
use crate::shot::{self, View};
use crate::{Result, build};

/// What the window hears.
#[derive(Clone, Debug)]
pub(super) enum News {
    Builds,
    /// What the tests of one add-on show now, by its place among them; or those of the gallery, with
    /// the SDK that was just built.
    Built {
        of: Of,
        views: Vec<View>,
        /// Why there are not all of them, or none.
        trouble: Option<String>,
        /// When what was built had been saved; nothing for the first time.
        saved: Option<Timestamp>,
    },
    /// Nothing is built until the next save.
    Rests,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Of {
    Addon(usize),
    Gallery,
}

/// A crate whose tests hand over views.
struct Source {
    of: Of,
    manifest: PathBuf,
    /// The tests to run, by their names; all without.
    only: Option<&'static str>,
    /// Where they leave what they show.
    folder: PathBuf,
}

/// The test of the gallery that hands over all of it.
const ALL: &str = "every_specimen_is_handed_over";

impl Source {
    fn builds(&self) -> (Vec<View>, Option<String>) {
        let _none = fs::remove_dir_all(&self.folder);
        let went = build::hand_over(&self.manifest, self.only, &self.folder);
        let (views, unread) = match shot::handed_over(&self.folder) {
            Ok(views) => (views, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        (views, went.err().or(unread))
    }
}

/// The folder of the gallery, where the SDK at `manifest` is in the repository of Backspin.
pub(super) fn gallery_of(manifest: &Path) -> Option<PathBuf> {
    let own = manifest.ancestors().nth(3)?.join("addons").join("examples").join(gallery::ID);
    own.join("Cargo.toml").is_file().then_some(own)
}

/// All that is built, and what is watched for it.
pub(super) struct Work {
    sources: Vec<Source>,
    /// What the gallery is made of, the SDK's crates and its own, where they are folders here.
    sdk: Vec<PathBuf>,
    saves: Saves,
}

impl Work {
    pub fn of(addons: &[Project], sdk: Option<&Path>) -> Result<Self> {
        let mut sources = Vec::new();
        let mut watched: Vec<Watched> = Vec::new();
        for (at, own) in addons.iter().enumerate() {
            let Some(code) = &own.code else { continue };
            sources.push(Source {
                of: Of::Addon(at),
                manifest: code.manifest.clone(),
                only: None,
                folder: code.target.join("preview").join(&own.package.id),
            });
            if !watched.contains(&own.watched()) {
                watched.push(own.watched());
            }
        }
        let mut made_of = Vec::new();
        // The crates of the SDK lie beside each other.
        let crates = sdk.and_then(|own| own.parent()?.parent());
        if let Some((gallery, crates)) = sdk.and_then(gallery_of).zip(crates) {
            let folder = std::env::temp_dir().join("backspin-preview").join("gallery");
            let (manifest, only) = (gallery.join("Cargo.toml"), Some(ALL));
            sources.push(Source { of: Of::Gallery, manifest, only, folder });
            made_of = vec![crates.to_owned(), gallery.clone()];
            watched.push(Watched { target: gallery.join("target"), root: gallery });
            for own in fs::read_dir(crates).into_iter().flatten().flatten() {
                // What an add-on is built from; the app's other crates change none of its views.
                if own.file_name().to_string_lossy().starts_with("backspin") {
                    let root = own.path();
                    watched.push(Watched { target: root.join("target"), root });
                }
            }
        }
        Ok(Self { sources, sdk: made_of, saves: Saves::of(&watched)? })
    }

    /// Builds, and again after every save, for as long as somebody listens; `wakes` them.
    pub fn runs(mut self, told: &Sender<News>, wakes: &dyn Fn()) {
        let tell = |own| {
            let is_heard = told.send(own).is_ok();
            wakes();
            is_heard
        };
        let mut save: Option<Save> = None;
        loop {
            if !tell(News::Builds) {
                return;
            }
            for own in self.sources.iter().filter(|own| self.is_new(own.of, save.as_ref())) {
                let (views, trouble) = own.builds();
                let saved = save.as_ref().map(|own| own.at);
                tell(News::Built { of: own.of, views, trouble, saved });
            }
            if !tell(News::Rests) {
                return;
            }
            save = self.saves.next();
            if save.is_none() {
                return;
            }
        }
    }

    /// Whether a save may have changed it. The gallery is in this program already, so it is built only
    /// once somebody works on it or on the SDK.
    fn is_new(&self, of: Of, save: Option<&Save>) -> bool {
        let is_sdk = |file: &PathBuf| self.sdk.iter().any(|own| file.starts_with(own));
        match (of, save) {
            (Of::Addon(_), _) => true,
            (Of::Gallery, None) => false,
            (Of::Gallery, Some(save)) => save.files.iter().any(is_sdk),
        }
    }
}
