//! The pictures add-ons show ([`ui_view::Pictures`]): a file of their package, one they kept, a
//! clip's own or at a time, the art of a game.
//!
//! A view asks in the frame it draws and gets the texture or "on its way". Between two frames
//! [`follow`] finds the file, and a worker reads and decodes it at the size it is drawn in. A
//! picture that is missing is looked for again once an add-on shows something new: a kept one
//! comes a moment after the view that names it.
//!
//! **A picture that changed** ([`Shelf::kept`], [`Shelf::clips_changed`]) is read again when it is
//! drawn next; the old one stands until the new one is there.
//!
//! **A picture has measure:** at most [`LARGEST`] pixels a side and [`MOST_BYTES`] of file, checked
//! before anything is decoded; a larger one is missing. [`AT_ONCE`] of them are read at a time.
//!
//! **Bound:** [`BUDGET`] of textures, the ones nobody drew for longest go first
//! ([`TextureMemory`]). At idle it holds what is on the screen.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use backspin_contract::clip::ClipId;
use backspin_contract::view::Picture;
use bsp_model::game::GameId;
use bsp_model::time::TimeSpan;
use bsp_store::library::picture::{self, Moment};
use egui::{ColorImage, Context, Id, TextureHandle, TextureOptions, Vec2};
use ui_base::runtime::{Holder, TextureMemory};
use ui_library::PictureSource;
use ui_view::{Pictures, Shown};

use super::library_id;
use crate::app::App;

static HOLDER: Holder = Holder::new("add-on pictures");
const BUDGET: usize = 64 << 20;
const LARGEST: u32 = 4096;
const MOST_BYTES: u64 = 16 << 20;
/// What decoding one picture may take: [`LARGEST`] squared in four bytes a pixel, read and turned.
const MOST_MEMORY: u64 = 2 * 4 * (LARGEST as u64) * (LARGEST as u64);
const AT_ONCE: usize = 2;
/// How many passes a game's art stays that nobody draws: as long as a view does.
const KEEP_PASSES: u64 = 90;
/// The widths a picture is decoded at: the next one above what it is drawn in.
const WIDTHS: [u32; 6] = [64, 128, 256, 512, 1024, 2048];

enum State {
    Loading,
    Ready(TextureHandle),
    Missing,
}

struct Slot {
    addon: String,
    picture: Picture,
    /// What it was asked for at; zero once it changed.
    width: u32,
    state: State,
    /// Its latest wish: what an earlier one brings is old.
    wish: u64,
}

struct Wish {
    id: Id,
    number: u64,
    addon: String,
    picture: Picture,
    width: u32,
}

/// The pictures drawn now and lately; a clone is another handle to the same ones, for the app's own
/// parts inside a view (`super::parts`).
#[derive(Clone, Default)]
pub struct Shelf(Rc<RefCell<Inner>>);

struct Inner {
    slots: HashMap<Id, Slot>,
    /// What was asked for and is not being read yet, the first first.
    wishes: VecDeque<Wish>,
    wished: u64,
    reading: usize,
    memory: TextureMemory<Id>,
    /// The games whose art is drawn, each with the pass that asked last. The art comes from the
    /// settings, which hold its texture.
    games: HashMap<String, (Option<TextureHandle>, u64)>,
    came: Receiver<(Id, u64, Option<ColorImage>)>,
    send: Sender<(Id, u64, Option<ColorImage>)>,
}

impl Default for Inner {
    fn default() -> Self {
        let (send, came) = mpsc::channel();
        Self {
            slots: HashMap::new(),
            wishes: VecDeque::new(),
            wished: 0,
            reading: 0,
            memory: TextureMemory::new(&HOLDER, BUDGET),
            games: HashMap::new(),
            came,
            send,
        }
    }
}

fn shown(texture: &TextureHandle) -> Shown {
    Shown::Ready(texture.id(), texture.resolution_vec2())
}

impl Pictures for Shelf {
    fn picture(&mut self, ctx: &Context, addon: &str, picture: &Picture, size: Vec2) -> Shown {
        self.0.borrow_mut().picture(ctx, addon, picture, size)
    }
}

impl Shelf {
    #[cfg(test)]
    pub fn games(&self) -> usize {
        self.0.borrow().games.len()
    }

    /// `addon` kept another picture under `name`, or none any more.
    pub fn kept(&self, addon: &str, name: &str) {
        self.0.borrow_mut().changed(|slot| {
            slot.addon == addon && matches!(&slot.picture, Picture::Kept(own) if own == name)
        });
    }

    /// Lets every texture go; what is drawn next is read anew.
    pub fn forget(&self) {
        let Inner { slots, memory, games, .. } = &mut *self.0.borrow_mut();
        slots.retain(|id, slot| {
            let is_kept = !matches!(slot.state, State::Ready(_));
            if !is_kept {
                memory.remove(id);
            }
            is_kept
        });
        games.clear();
    }

    /// These clips may have other pictures now; an empty list means any clip may.
    pub fn clips_changed(&self, clips: &[ClipId]) {
        self.0.borrow_mut().changed(|slot| match &slot.picture {
            Picture::Clip(clip) | Picture::ClipAt { clip, .. } => {
                clips.is_empty() || clips.contains(clip)
            }
            _ => false,
        });
    }
}

impl Inner {
    fn changed(&mut self, is_it: impl Fn(&Slot) -> bool) {
        self.slots.values_mut().filter(|slot| is_it(slot)).for_each(|slot| slot.width = 0);
    }

    fn picture(&mut self, ctx: &Context, addon: &str, picture: &Picture, size: Vec2) -> Shown {
        if let Picture::Game(game) = picture {
            let pass = ctx.cumulative_pass_nr();
            if let Some((art, asked)) = self.games.get_mut(game) {
                *asked = pass;
                return art.as_ref().map_or(Shown::Missing, shown);
            }
            self.games.insert(game.clone(), (None, pass));
            ctx.request_repaint();
            return Shown::Loading;
        }
        let id = match picture {
            Picture::Letters(_) => return Shown::Missing,
            Picture::Asset(_) | Picture::Kept(_) => Id::unique((addon, picture)),
            _ => Id::unique(picture),
        };
        let pixels = size.max_elem() * ctx.pixels_per_point();
        let last = WIDTHS[WIDTHS.len() - 1];
        let fits = |width: &u32| f64::from(*width) >= f64::from(pixels);
        let width = WIDTHS.into_iter().find(fits).unwrap_or(last);
        if let Some(slot) = self.slots.get(&id).filter(|slot| slot.width >= width) {
            return match &slot.state {
                State::Loading => Shown::Loading,
                State::Missing => Shown::Missing,
                State::Ready(texture) => {
                    let (pass, now) = (ctx.cumulative_pass_nr(), ctx.input(|input| input.time));
                    self.memory.drawn(&id, pass, now);
                    shown(texture)
                }
            };
        }
        // A larger or a newer one is on its way; the one there stands meanwhile.
        self.wished += 1;
        let number = self.wished;
        let wish = Wish { id, number, addon: addon.to_owned(), picture: picture.clone(), width };
        self.wishes.push_back(wish);
        ctx.request_repaint();
        let slot = self.slots.entry(id).or_insert_with(|| Slot {
            addon: addon.to_owned(),
            picture: picture.clone(),
            width,
            state: State::Loading,
            wish: number,
        });
        slot.width = width;
        slot.wish = number;
        if let State::Ready(texture) = &slot.state {
            return shown(texture);
        }
        slot.state = State::Loading;
        Shown::Loading
    }
}

/// Where a picture is read from.
enum From {
    File(PathBuf),
    /// A clip's own picture; while it has none, the moment its card shows.
    Clip(PathBuf, Moment),
    /// A clip's video at a time.
    At(PathBuf, Moment),
}

/// Every pass: finds what was asked for and takes what came. `is_new` says that an add-on showed
/// something new.
pub fn follow(app: &mut App, ctx: &Context, is_new: bool) {
    let shelf = app.pictures.clone();
    let mut shelf = shelf.0.borrow_mut();
    let shelf = &mut *shelf;
    let (pass, now) = (ctx.cumulative_pass_nr(), ctx.input(|input| input.time));
    while let Ok((id, number, image)) = shelf.came.try_recv() {
        shelf.reading -= 1;
        let Some(slot) = shelf.slots.get_mut(&id).filter(|slot| slot.wish == number) else {
            continue;
        };
        slot.state = match image {
            Some(image) => {
                shelf.memory.add(id, image.resolution(), pass, now);
                let name = "a picture of an add-on";
                State::Ready(ctx.load_texture(name, image, TextureOptions::LINEAR))
            }
            None => State::Missing,
        };
    }
    for gone in shelf.memory.sweep(pass, now) {
        shelf.slots.remove(&gone);
    }
    if is_new {
        shelf.slots.retain(|_, slot| !matches!(slot.state, State::Missing));
    }
    shelf.games.retain(|_, (_, asked)| *asked + KEEP_PASSES >= pass);
    for (game, (art, _)) in &mut shelf.games {
        *art = ui_settings::quick::game_art(&mut app.settings, ctx, &GameId::new(game));
    }
    while shelf.reading < AT_ONCE
        && let Some(wish) = shelf.wishes.pop_front()
    {
        let (id, number, width) = (wish.id, wish.number, wish.width);
        let Some(slot) = shelf.slots.get_mut(&id).filter(|slot| slot.wish == number) else {
            continue;
        };
        let Some(from) = find(app, &wish) else {
            slot.state = State::Missing;
            continue;
        };
        shelf.reading += 1;
        let (send, ctx) = (shelf.send.clone(), ctx.clone());
        let source = Arc::clone(&app.sources.pictures);
        app.background.spawner().spawn(move || {
            let image = read(&from, width, &source);
            // The shelf is gone with the app.
            if send.send((id, number, image)).is_ok() {
                ctx.request_repaint();
            }
        });
    }
}

fn find(app: &App, wish: &Wish) -> Option<From> {
    let video = |clip: ClipId| {
        let entry = library_id(clip).and_then(|clip| app.library.entry(clip));
        entry.map(|entry| (entry.video_path.clone(), picture::moment(&entry.sidecar)))
    };
    match &wish.picture {
        Picture::Asset(name) => {
            let addons = app.host.places.addons();
            let addon = addons.iter().find(|addon| addon.package.id == wish.addon)?;
            // Only what lies in its own folder.
            let inside = Path::new(name);
            let is_inside =
                inside.components().all(|part| matches!(part, std::path::Component::Normal(_)));
            is_inside.then(|| From::File(Path::new(&addon.folder).join(inside)))
        }
        Picture::Kept(name) => {
            Some(From::File(app.sources.paths.kept_picture_file(&wish.addon, name)))
        }
        Picture::Clip(clip) => {
            let (video, moment) = video(*clip)?;
            Some(From::Clip(video, moment))
        }
        Picture::ClipAt { clip, at } => {
            let (video, _) = video(*clip)?;
            let at = TimeSpan::from_millis(at.millis());
            Some(From::At(video, Moment { at, earliest: at }))
        }
        Picture::Game(_) | Picture::Letters(_) => None,
    }
}

fn read(from: &From, width: u32, source: &PictureSource) -> Option<ColorImage> {
    match from {
        From::File(file) => file_picture(file, width),
        From::Clip(video, moment) => file_picture(&picture::picture_path(video), width)
            .or_else(|| still(source, video, *moment, width)),
        From::At(video, moment) => still(source, video, *moment, width),
    }
}

fn still(source: &PictureSource, video: &Path, moment: Moment, width: u32) -> Option<ColorImage> {
    let still = source(video, moment, width).ok()?;
    let size = [still.width as usize, still.height as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, &still.pixels))
}

/// A PNG or JPEG scaled to at most `width` pixels at its longer side.
fn file_picture(file: &Path, width: u32) -> Option<ColorImage> {
    if std::fs::metadata(file).ok()?.len() > MOST_BYTES {
        return None;
    }
    let mut reader = image::ImageReader::open(file).ok()?.with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(LARGEST);
    limits.max_image_height = Some(LARGEST);
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let is_larger = image.width().max(image.height()) > width;
    let image = if is_larger { image.thumbnail(width, width) } else { image };
    let image = image.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_larger_than_any_screen_is_missing_before_it_is_decoded() {
        let folder = std::env::temp_dir().join(format!("bsp-app-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let read = |name: &str, width, height| {
            let file = folder.join(name);
            image::GrayImage::new(width, height).save(&file).unwrap();
            file_picture(&file, 64).map(|picture| picture.resolution())
        };
        assert_eq!(read("good.png", 128, 64), Some([64, 32]));
        assert_eq!(read("high.png", 8, LARGEST + 1), None);
        assert_eq!(read("wide.png", LARGEST + 1, 8), None);
        std::fs::write(folder.join("heavy.png"), vec![0; 17 << 20]).unwrap();
        assert!(file_picture(&folder.join("heavy.png"), 64).is_none());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
