//! A picture on its way over the clips: the user picks a file, a worker makes it Backspin's own
//! ([`crate::picture_file`]) and keeps it, and then it lies there.
//!
//! - **Where the file goes** is the caller's to say ([`Keep`]): beside a clip, or where the looks of the settings
//!   have theirs. `W` is whose look asked, for by then the page may show another one.
//! - **Each has a new id**, also one that takes another's place: nobody writes into a file that has its name
//!   (`bsp_store::library::films`).
//! - **One at a time.** What adds one waits meanwhile ([`Adding::is_busy`]).
//! - **What went wrong** stands where the user asked for it, beside the way to try again
//!   ([`Adding::failure`]), until they ask for the next one or leave the page.
//! - **Which files go** when the user leaves is [`Seen`]'s to know: until then an undo brings a picture back.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use bsp_i18n::{Kept, kept, text};
use bsp_model::clip::overlay::films::{Film, FilmId, Films, Source};
use bsp_model::clip::overlay::{PLACE_UNIT, Place};
use egui::{Pos2, Rect, Vec2};
use ui_base::platform::PickedPicture;
use ui_view::Added;

use crate::{Part, Target, picture_file, rules};

/// Keeps the file of a film, on a worker.
pub type Keep = Box<dyn FnOnce(FilmId, &[u8]) -> io::Result<()> + Send>;

/// What the picked picture is for.
#[derive(Clone, Debug)]
pub enum Wants {
    /// A new one of this kind.
    New(Rc<Added>),
    /// It takes the place of this film.
    Instead(FilmId),
}

impl Wants {
    /// The film it is for; `None` for a new one.
    fn film(&self) -> Option<FilmId> {
        match self {
            Self::New(_) => None,
            Self::Instead(id) => Some(*id),
        }
    }
}

/// A picture as a worker kept it.
struct Taken {
    id: FilmId,
    title: String,
    size: [u32; 2],
}

enum State {
    /// Windows' picker is open.
    Picking(Receiver<PickedPicture>),
    Reading(Receiver<Result<Taken, Kept>>),
    Failed(Kept),
}

struct Way<W> {
    wants: Wants,
    look: W,
    state: State,
}

/// The one picture on its way (module doc).
pub struct Adding<W>(Option<Way<W>>);

impl<W> Default for Adding<W> {
    fn default() -> Self {
        Self(None)
    }
}

impl<W> Adding<W> {
    /// Takes what the user picks in the `picker` that opened, for the look `look`.
    pub fn ask(&mut self, (wants, look): (Wants, W), picker: Receiver<PickedPicture>) {
        self.0 = Some(Way { wants, look, state: State::Picking(picker) });
    }

    pub fn is_busy(&self) -> bool {
        self.0.as_ref().is_some_and(|way| !matches!(way.state, State::Failed(_)))
    }

    /// Why the last one is not there: a new one, or the one that was to take the place of `film`.
    pub fn failure(&self, film: Option<FilmId>) -> Option<&Kept> {
        match self.0.as_ref().filter(|way| way.wants.film() == film)?.state {
            State::Failed(ref why) => Some(why),
            State::Picking(_) | State::Reading(_) => None,
        }
    }

    /// Goes on with it once a frame: `id` makes a new id, `keep` says for a look who keeps its files, and `spawn`
    /// runs a job on a worker. The picture, once it is kept.
    pub fn follow(
        &mut self,
        id: impl FnOnce() -> FilmId,
        keep: impl FnOnce(&W) -> Keep,
        spawn: impl FnOnce(Box<dyn FnOnce() + Send>),
    ) -> Option<Laid<W>> {
        let way = self.0.as_mut()?;
        let read = match &way.state {
            State::Failed(_) => return None,
            State::Reading(inbox) => inbox.try_recv(),
            State::Picking(picker) => {
                let failed = match picker.try_recv() {
                    Err(TryRecvError::Empty) => return None,
                    Ok(PickedPicture::Cancelled) => {
                        self.0 = None;
                        return None;
                    }
                    Ok(PickedPicture::Chosen(file)) => {
                        let (told, inbox) = mpsc::channel();
                        let (id, keep) = (id(), keep(&way.look));
                        spawn(Box::new(move || {
                            // The page is gone when nobody listens.
                            let _page_gone = told.send(taken(&file, id, keep));
                        }));
                        way.state = State::Reading(inbox);
                        return None;
                    }
                    Ok(PickedPicture::Failed(why)) => kept!("picture_file.no_picker", why),
                    Err(TryRecvError::Disconnected) => text!("picture_file.stopped").into(),
                };
                way.state = State::Failed(failed);
                return None;
            }
        };
        match read {
            Err(TryRecvError::Empty) => None,
            Ok(Ok(taken)) => {
                let Way { wants, look, .. } = self.0.take()?;
                Some(Laid { look, wants, taken })
            }
            Ok(Err(why)) => {
                way.state = State::Failed(why);
                None
            }
            // The worker ended without a word.
            Err(TryRecvError::Disconnected) => {
                way.state = State::Failed(text!("picture_file.none").into());
                None
            }
        }
    }
}

fn taken(file: &Path, id: FilmId, keep: Keep) -> Result<Taken, Kept> {
    let picture = picture_file::read(file)?;
    keep(id, &picture.png).map_err(|error| {
        tracing::warn!("A picture was not kept: {error}");
        kept!("picture_file.unkept", error = error.to_string())
    })?;
    let title = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    Ok(Taken { id, title, size: picture.size })
}

/// A picture whose file is there (module doc).
pub struct Laid<W> {
    /// Whose look asked for it.
    pub look: W,
    wants: Wants,
    taken: Taken,
}

impl<W> Laid<W> {
    pub fn id(&self) -> FilmId {
        self.taken.id
    }

    /// Lays it into the look of `target`, over a `picture` of this size, and says which part it is now: a new one
    /// lies over all others where its add-on says, and one that takes another's place has all of it but the
    /// size, as far as there is room. `None` when that one is gone.
    pub fn lay<T: Target>(self, target: &mut T, picture: Vec2) -> Option<Part> {
        let Taken { id, title, size } = self.taken;
        let old = self.wants.film();
        let film = match self.wants {
            Wants::New(kind) => {
                let layer = kind.contribution.layer.as_ref();
                let spot = layer.map(|layer| layer.spot).unwrap_or_default();
                Film {
                    id,
                    of: format!("{}/{}", kind.addon, kind.contribution.id),
                    title,
                    on: true,
                    round: 0,
                    place: Place { x: spot.x, y: spot.y, height: spot.height },
                    size,
                    shown: None,
                    source: Source::Picture {},
                }
            }
            Wants::Instead(old) => {
                Film { id, title, size, ..target.overlay().films.get(old)?.clone() }
            }
        };
        let percent = film.place.percent_of(PLACE_UNIT);
        let picture = Rect::from_min_size(Pos2::ZERO, picture);
        let place = rules::scaled(film.place, rules::film_extent(&film), percent, picture);
        let film = Film { place, ..film };
        target.change(|overlay| match old {
            Some(old) => {
                overlay.films.replace(old, film);
            }
            None => overlay.films.add(film),
        });
        Some(Part::of_film(id))
    }
}

/// The films a page saw in the looks it changes (module doc, Which files go).
#[derive(Debug, Default)]
pub struct Seen(BTreeSet<FilmId>);

impl Seen {
    pub fn see(&mut self, films: impl IntoIterator<Item = FilmId>) {
        self.0.extend(films);
    }

    /// Those that none of the looks `now` names any more, each told once.
    pub fn gone<'a>(&mut self, now: impl IntoIterator<Item = &'a Films>) -> Vec<FilmId> {
        let stays: BTreeSet<FilmId> = now.into_iter().flat_map(Films::ids).collect();
        let gone = self.0.difference(&stays).copied().collect();
        self.0 = stays;
        gone
    }
}

#[cfg(test)]
#[path = "adding_tests.rs"]
mod tests;
