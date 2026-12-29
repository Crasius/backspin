//! The pictures an add-on can name ([`Pictures`]), as files on this PC, and a clip's own picture
//! made from one of them.

use bsp_i18n::t;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use backspin_contract::clip::ClipId;
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::view::Picture;
use bsp_model::game::GameId;
use bsp_store::AppPaths;
use bsp_store::library::picture::{self, PICTURE_WIDTH, Stamp};

use crate::library::{Library, fault};

/// Where the pictures lie; cheap to clone.
#[derive(Clone)]
pub struct Pictures {
    paths: AppPaths,
    library: Library,
    /// The packages' folders by the add-ons' ids.
    folders: Arc<RwLock<HashMap<String, PathBuf>>>,
}

impl Pictures {
    pub(crate) fn new(paths: AppPaths, library: Library) -> Self {
        Self { paths, library, folders: Arc::default() }
    }

    pub(crate) fn package(&self, addon: &str, folder: &Path) {
        let mut folders = self.folders.write().unwrap_or_else(PoisonError::into_inner);
        folders.insert(addon.to_owned(), folder.to_owned());
    }

    /// The add-on is gone.
    pub(crate) fn forget(&self, addon: &str) {
        self.folders.write().unwrap_or_else(PoisonError::into_inner).remove(addon);
    }

    /// The file of a picture as `addon` may see it; `None` for one that is made from a video.
    pub(crate) fn file(&self, addon: &str, picture: &Picture) -> Option<PathBuf> {
        match picture {
            Picture::Asset(name) => {
                let name = Path::new(name);
                let is_below = name.components().all(|part| matches!(part, Component::Normal(_)));
                let folders = self.folders.read().unwrap_or_else(PoisonError::into_inner);
                folders.get(addon).filter(|_| is_below).map(|folder| folder.join(name))
            }
            Picture::Kept(name) => Some(self.paths.kept_picture_file(addon, name)),
            Picture::Clip(clip) => Some(picture::picture_path(&self.library.get(*clip)?.video)),
            Picture::Game(game) => Some(self.paths.game_picture_file(&GameId::new(game))),
            Picture::ClipAt(..) | Picture::Letters(_) => None,
        }
    }

    /// The bytes of a picture's file.
    pub(crate) fn read(&self, addon: &str, picture: &Picture) -> Option<Vec<u8>> {
        std::fs::read(self.file(addon, picture)?).ok()
    }

    /// Makes `picture` the clip's own. It gets the stamp the app would give one it made from the
    /// video, so nothing makes another in its place.
    pub(crate) fn set(&self, addon: &str, clip: ClipId, own: &Picture) -> Result<(), Fault> {
        let missing = |text: &str| fault(FaultKind::Missing, text.to_owned());
        let held = self.library.get(clip).ok_or_else(|| missing(t!("clip.gone")))?;
        let bytes = self.read(addon, own).ok_or_else(|| missing("There is no such picture"))?;
        let failed = |error: std::io::Error| {
            fault(FaultKind::Failed, format!("The clip's picture stays: {error}"))
        };
        let entry = bsp_store::library::read_listed(&held.video).map_err(failed)?;
        let moment = picture::moment(&entry.sidecar);
        let stamp = Stamp { moment, video_bytes: entry.size.as_bytes() };
        let seen = picture::decode(&bytes, PICTURE_WIDTH).map_err(failed)?;
        let jpeg = picture::encode(seen.width, seen.height, &seen.pixels, stamp).map_err(failed)?;
        picture::write_picture(&held.video, &jpeg).map(drop).map_err(failed)
    }
}
