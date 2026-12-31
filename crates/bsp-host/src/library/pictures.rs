//! The pictures an add-on can name ([`Pictures`]), as files on this PC, and a clip's own picture
//! made from one of them.
//!
//! Such a file is a stranger's: it is read up to [`MOST_BYTES`] and used up to [`MOST_SIDE`] a
//! side, whatever is made of it here or in the export ([`Pictures::read`]).

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use backspin_contract::clip::ClipId;
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::view::Picture;
use bsp_i18n::t;
use bsp_model::game::GameId;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::picture::{self, PICTURE_WIDTH, Stamp};

use crate::library::{Library, fault};

const MOST_BYTES: u64 = 16 << 20;
const MOST_SIDE: u32 = 4_096;

/// Where the pictures lie; cheap to clone.
#[derive(Clone)]
pub struct Pictures {
    paths: AppPaths,
    catalogue: Arc<Catalogue>,
    library: Library,
    /// The packages' folders by the add-ons' ids.
    folders: Arc<RwLock<HashMap<String, PathBuf>>>,
}

impl Pictures {
    pub(crate) fn new((paths, catalogue): (AppPaths, Arc<Catalogue>), library: Library) -> Self {
        Self { paths, catalogue, library, folders: Arc::default() }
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
            Picture::ClipAt { .. } | Picture::Letters(_) => None,
        }
    }

    /// The bytes of a picture's file; `None` for one that is not there or too large to use.
    pub(crate) fn read(&self, addon: &str, picture: &Picture) -> Option<Vec<u8>> {
        let file = self.file(addon, picture)?;
        let is_small = std::fs::metadata(&file).ok()?.len() <= MOST_BYTES;
        let bytes = if is_small { std::fs::read(&file).ok() } else { None };
        let fits = |(width, height)| width <= MOST_SIDE && height <= MOST_SIDE;
        let bytes = bytes.filter(|own| picture::size(own).is_ok_and(fits));
        if bytes.is_none() {
            tracing::warn!("{addon}: {picture:?} is no picture, or too large for one");
        }
        bytes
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
        picture::write_picture(self.catalogue.now(), entry.id, &held.video, &jpeg)
            .map(drop)
            .map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::TimeSpan;
    use bsp_store::library::picture::Moment;

    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_picture_of_an_add_on_is_used_only_up_to_a_size() {
        let scratch = Scratch::new("pictures");
        let own = Pictures::new(
            (scratch.paths.clone(), Catalogue::of(&scratch.paths)),
            Library::default(),
        );
        let folder = scratch.paths.local_dir().join("own");
        std::fs::create_dir_all(&folder).unwrap();
        own.package("own", &folder);
        let moment = Moment { at: TimeSpan::ZERO, earliest: TimeSpan::ZERO };
        let read = |name: &str, width: u32, height: u32, extra: usize| {
            let pixels = vec![0; width as usize * height as usize * 4];
            let stamp = Stamp { moment, video_bytes: 0 };
            let mut file = picture::encode(width, height, &pixels, stamp).unwrap();
            file.resize(file.len() + extra, 0);
            std::fs::write(folder.join(name), file).unwrap();
            own.read("own", &Picture::Asset(name.to_owned())).is_some()
        };
        assert!(read("fine.jpg", 4_096, 8, 0));
        assert!(!read("wide.jpg", 4_097, 8, 0));
        assert!(!read("high.jpg", 8, 4_097, 0));
        assert!(!read("long.jpg", 8, 8, 16 << 20));
    }
}
