//! The pictures of the looks many clips follow, those for a game and the one for all games
//! (`bsp_model::settings::OverlaySettings`): one file each in the folder of the settings, however many clips
//! show it.
//!
//! - **Where a clip's film lies** ([`Shelf::film`]): beside the clip, or else here. An id is one film's
//!   alone, so nobody has to ask first whose look the clip shows.
//! - **A clip that gets a look of its own** has its own files from then on ([`Shelf::give`]), and a look of a clip
//!   that becomes one for others brings them here ([`Shelf::take`]): second names where the drive can give one,
//!   else copies. So what is here belongs to the settings alone, no clip has to be asked before a file goes, and
//!   a clip with its own look keeps its picture when the settings lose it.
//! - **Who takes a picture out of a look deletes its file** ([`Shelf::remove`]), once nothing can bring it back.
//!   Nothing is ever deleted for not being named: settings that did not load would name none.
//! - **Nobody writes into one**, as beside a clip ([`super`]).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use bsp_model::clip::overlay::films::{FilmId, Films};
use bsp_model::unfinished::Unfinished;

use super::{copied, film_path, named_again};
use crate::library::ClipEntry;
use crate::library::catalogue::Catalogue;
use crate::{AppPaths, at_path};

/// The folder (module doc).
#[derive(Clone, Debug)]
pub struct Shelf(PathBuf);

impl Shelf {
    pub fn of(paths: &AppPaths) -> Self {
        Self(paths.look_pictures_dir())
    }

    /// Where the file of the film `id` lies here.
    pub fn path(&self, id: FilmId) -> PathBuf {
        self.0.join(id.extension())
    }

    /// Where the file of the film `id` over the clip whose video is `video` lies (module doc).
    pub fn film(&self, video: &Path, id: FilmId) -> PathBuf {
        let own = film_path(video, id);
        if own.is_file() { own } else { self.path(id) }
    }

    /// Puts the whole of a new film's file here.
    pub fn put(&self, id: FilmId, bytes: &[u8]) -> io::Result<()> {
        let film = self.path(id);
        let write = || {
            fs::create_dir_all(&self.0)?;
            let mut own = Unfinished::beside(&film, &mut OpenOptions::new())?;
            own.write_all(bytes)?;
            own.becomes(&film)
        };
        write().map_err(|error| at_path(error, &film))
    }

    /// Has the files of `films` here too, which lie beside the video of `clip`. One that is here already stays,
    /// and one that is missing there is missing here.
    pub fn take(&self, library: &Catalogue, clip: &ClipEntry, films: &Films) -> io::Result<()> {
        if films.ids().next().is_none() {
            return Ok(());
        }
        fs::create_dir_all(&self.0).map_err(|error| at_path(error, &self.0))?;
        Self::along(library, clip, films, |video, id| (film_path(video, id), self.path(id)))
    }

    /// Has the files of `films` beside the video of `clip` too, which lie here (as [`Shelf::take`]).
    pub fn give(&self, library: &Catalogue, clip: &ClipEntry, films: &Films) -> io::Result<()> {
        if films.ids().next().is_none() {
            return Ok(());
        }
        Self::along(library, clip, films, |video, id| (self.path(id), film_path(video, id)))
    }

    /// Brings each film from the first to the second of its `places`. The clip keeps its name meanwhile: a
    /// picture is small.
    fn along(
        library: &Catalogue,
        clip: &ClipEntry,
        films: &Films,
        places: impl Fn(&Path, FilmId) -> (PathBuf, PathBuf),
    ) -> io::Result<()> {
        let (_lock, now) = library.find_locked(clip.id, &clip.video_path)?;
        let now = now.ok_or_else(|| at_path(io::ErrorKind::NotFound.into(), &clip.video_path))?;
        for id in films.ids() {
            let (from, to) = places(&now.entry.video_path, id);
            if to.try_exists().map_err(|error| at_path(error, &to))? {
                continue;
            }
            let film = match File::open(&from) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                film => film.map_err(|error| at_path(error, &from))?,
            };
            if !named_again((&film, &from), &to)? {
                let copy = copied(&film, &to, &|_| true)?;
                copy.becomes(&to).map_err(|error| at_path(error, &to))?;
            }
        }
        Ok(())
    }

    /// Deletes the files of `films` here. One that somebody holds stays, and the log says so.
    pub fn remove(&self, films: impl IntoIterator<Item = FilmId>) {
        for id in films {
            let film = self.path(id);
            if let Err(error) = fs::remove_file(&film)
                && error.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!(
                    "A picture no look has any more stays at {}: {error}",
                    film.display()
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "shelf_tests.rs"]
mod tests;
