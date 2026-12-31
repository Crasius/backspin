//! The user's own pictures as a page shows them, read from their files once.
//!
//! - **On a worker each**, the first time one of them is there to be shown ([`Stills::follow`]): the whole
//!   picture on the page's surface ([`Surface`]) and a small one for its line.
//! - **A file that is missing** is a state ([`Small::Gone`]): the page shows the rest, and the line says so.
//! - **Bound:** the pictures of what the page shows, at most [`MOST`], and as many again that the user has just
//!   taken away and may bring back.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_i18n::{Kept, text};
use bsp_model::clip::overlay::films::{Film, FilmId, Films};
use egui::{
    Color32, ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2,
};
use image::RgbaImage;
use image::imageops::thumbnail;

use crate::film::{Screens, Small};
use crate::list::MOST;
use crate::picture_file;

/// The box of a small one in pixels: its line's on a screen of twice the points.
const SMALL: [u32; 2] = [80, 48];
/// The box of a whole one in the window's own memory (ours: the settings' picture is a preview).
const LARGE: [u32; 2] = [1024, 1024];

/// What a whole picture is shown on.
pub trait Surface: Sized + Send + 'static {
    /// The surface of `picture`; called on a worker.
    fn of(ctx: &Context, picture: &RgbaImage) -> Result<Self, Kept>;

    /// Shows it at `rect` with corners of `radius`.
    fn paint(&self, painter: &Painter, rect: Rect, radius: f32);
}

impl Surface for TextureHandle {
    fn of(ctx: &Context, picture: &RgbaImage) -> Result<Self, Kept> {
        Ok(texture(ctx, picture, LARGE))
    }

    fn paint(&self, painter: &Painter, rect: Rect, radius: f32) {
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        let shape = egui::epaint::RectShape::filled(rect, radius, Color32::WHITE);
        painter.add(shape.with_texture(self.id(), whole));
    }
}

enum State<S> {
    Reading,
    There { surface: S, small: TextureHandle },
    Gone,
}

type Arrived<S> = (FilmId, Result<(S, TextureHandle), Kept>);

/// The pictures of a page (module doc).
pub struct Stills<S> {
    all: HashMap<FilmId, State<S>>,
    told: Sender<Arrived<S>>,
    inbox: Receiver<Arrived<S>>,
}

impl<S> Default for Stills<S> {
    fn default() -> Self {
        let (told, inbox) = mpsc::channel();
        Self { all: HashMap::new(), told, inbox }
    }
}

impl<S: Surface> Stills<S> {
    /// Takes what the workers read, and has them read what `films` show and is not here: from the first of
    /// the `places` of each that has a file.
    pub fn follow(
        &mut self,
        ctx: &Context,
        films: &Films,
        places: impl Fn(FilmId) -> Vec<PathBuf>,
        spawn: impl Fn(Box<dyn FnOnce() + Send>),
    ) {
        for (id, read) in self.inbox.try_iter() {
            let state = match read {
                Ok((surface, small)) => State::There { surface, small },
                Err(reason) => {
                    tracing::warn!("The picture {id} does not show: {}", reason.source());
                    State::Gone
                }
            };
            self.all.insert(id, state);
        }
        let is_shown = |id: &FilmId| films.get(*id).is_some();
        if self.all.len() > 2 * MOST {
            self.all.retain(|id, _| is_shown(id));
        }
        for id in films.iter().take(MOST).map(|film| film.id) {
            if self.all.contains_key(&id) {
                continue;
            }
            self.all.insert(id, State::Reading);
            let (places, told, ctx) = (places(id), self.told.clone(), ctx.clone());
            spawn(Box::new(move || {
                // The page is gone when nobody listens.
                let _page_gone = told.send((id, read(&ctx, places)));
                ctx.request_repaint();
            }));
        }
    }

    /// How many of them are there to be shown, for the walkthroughs.
    pub fn count(&self) -> usize {
        self.all.values().filter(|own| matches!(own, State::There { .. })).count()
    }
}

impl<S: Surface> Screens for Stills<S> {
    fn paint(&mut self, painter: &Painter, film: &Film, rect: Rect, radius: f32) {
        if let Some(State::There { surface, .. }) = self.all.get(&film.id) {
            surface.paint(painter, rect, radius);
        }
    }

    fn small(&self, film: FilmId) -> Small<'_> {
        match self.all.get(&film) {
            Some(State::There { small, .. }) => Small::There(small),
            Some(State::Gone) => Small::Gone,
            Some(State::Reading) | None => Small::Reading,
        }
    }
}

fn read<S: Surface>(ctx: &Context, places: Vec<PathBuf>) -> Result<(S, TextureHandle), Kept> {
    let is_missing =
        |path: &PathBuf| path.metadata().is_err_and(|error| error.kind() == ErrorKind::NotFound);
    let path = places.into_iter().find(|path| !is_missing(path));
    let picture = picture_file::kept(&path.ok_or(text!("list.gone"))?)?;
    Ok((S::of(ctx, &picture)?, texture(ctx, &picture, SMALL)))
}

/// `picture` in a box `across` and `down` pixels large, and no larger than it is.
fn texture(ctx: &Context, picture: &RgbaImage, [across, down]: [u32; 2]) -> TextureHandle {
    let (width, height) = picture.dimensions();
    let of = |picture: &RgbaImage| {
        let size = [picture.width() as usize, picture.height() as usize];
        ColorImage::from_rgba_unmultiplied(size, picture.as_raw())
    };
    let made = if width <= across && height <= down {
        of(picture)
    } else if u64::from(width) * u64::from(down) > u64::from(height) * u64::from(across) {
        of(&thumbnail(picture, across, (height * across / width).max(1)))
    } else {
        of(&thumbnail(picture, (width * down / height).max(1), down))
    };
    ctx.load_texture("film", made, TextureOptions::LINEAR)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use bsp_model::clip::overlay::films::Entry;
    use bsp_model::clip::overlay::films::test_support::picture;
    use bsp_model::scratch::Folder;
    use image::Rgba;

    use super::*;

    /// The own copy goes before the one many clips share, a missing file is said and not asked for again, and
    /// a large picture is no larger in the window's memory than the box.
    #[test]
    fn a_picture_is_read_once_from_the_first_place_that_has_it() {
        let root = Folder::new("bsp-ui-overlay-stills");
        let [own, shared] = ["own", "shared"].map(|name| root.join(name));
        let of = |width, height| RgbaImage::from_pixel(width, height, Rgba([9, 9, 9, 255]));
        of(2048, 512).save_with_format(&own, image::ImageFormat::Png).unwrap();
        of(3, 2).save_with_format(&shared, image::ImageFormat::Png).unwrap();

        let ids = [1, 2, 3].map(FilmId::from_u32);
        let all = ids.map(|id| Entry::Film(Box::new(picture(id, "Logo")))).into();
        let films = Films { all, order: Vec::new() };
        let gone = root.join("gone");
        let places = |id: FilmId| match id.as_u32() {
            1 => vec![own.clone(), shared.clone()],
            2 => vec![gone.clone(), shared.clone()],
            _ => vec![gone.clone()],
        };
        let work = RefCell::new(Vec::new());
        let ctx = Context::default();
        let mut stills = Stills::<TextureHandle>::default();
        let mut follow = || {
            stills.follow(&ctx, &films, places, |job| work.borrow_mut().push(job));
            let jobs = work.take();
            let count = jobs.len();
            for job in jobs {
                job();
            }
            count
        };
        assert_eq!((follow(), follow(), follow()), (3, 0, 0));

        let size = |id: FilmId| match (stills.all.get(&id), stills.small(id)) {
            (Some(State::There { surface, .. }), Small::There(small)) => {
                Some((surface.resolution(), small.resolution()))
            }
            (_, Small::Gone) => None,
            _ => panic!("it was read"),
        };
        assert_eq!(size(ids[0]), Some(([1024, 256], [80, 20])));
        assert_eq!(size(ids[1]), Some(([3, 2], [3, 2])));
        assert_eq!((size(ids[2]), stills.count()), (None, 2));
    }
}
