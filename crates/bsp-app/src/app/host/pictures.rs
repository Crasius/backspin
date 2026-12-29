//! The pictures add-ons show ([`ui_view::Pictures`]): a file of their package, one they kept, a
//! clip's own or at a time, the art of a game.
//!
//! A view asks in the frame it draws and gets the texture or "on its way". Between two frames
//! [`follow`] finds the file, and a worker reads and decodes it at the size it is drawn in. A
//! picture that is missing is looked for again once an add-on shows something new: a kept one
//! comes a moment after the view that names it.
//!
//! **Bound:** [`BUDGET`] of textures, the ones nobody drew for longest go first
//! ([`TextureMemory`]). At idle it holds what is on the screen.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
/// The widths a picture is decoded at: the next one above what it is drawn in.
const WIDTHS: [u32; 6] = [64, 128, 256, 512, 1024, 2048];

enum State {
    Loading,
    Ready(TextureHandle),
    Missing,
}

struct Slot {
    width: u32,
    state: State,
}

struct Wish {
    id: Id,
    addon: String,
    picture: Picture,
    width: u32,
}

/// The pictures drawn now and lately.
pub struct Shelf {
    slots: HashMap<Id, Slot>,
    wishes: Vec<Wish>,
    memory: TextureMemory<Id>,
    /// Game art comes from the settings, which hold its texture.
    games: HashMap<String, Option<TextureHandle>>,
    came: Receiver<(Id, u32, Option<ColorImage>)>,
    send: Sender<(Id, u32, Option<ColorImage>)>,
}

impl Default for Shelf {
    fn default() -> Self {
        let (send, came) = mpsc::channel();
        Self {
            slots: HashMap::new(),
            wishes: Vec::new(),
            memory: TextureMemory::new(&HOLDER, BUDGET),
            games: HashMap::new(),
            came,
            send,
        }
    }
}

fn shown(texture: &TextureHandle) -> Shown {
    Shown::Ready(texture.id(), texture.size_vec2())
}

impl Pictures for Shelf {
    fn picture(&mut self, ctx: &Context, addon: &str, picture: &Picture, size: Vec2) -> Shown {
        if let Picture::Game(game) = picture {
            return match self.games.get(game) {
                Some(Some(texture)) => shown(texture),
                Some(None) => Shown::Missing,
                None => {
                    self.games.insert(game.clone(), None);
                    ctx.request_repaint();
                    Shown::Loading
                }
            };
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
        // A larger one is on its way; the smaller stands meanwhile.
        let wish = Wish { id, addon: addon.to_owned(), picture: picture.clone(), width };
        self.wishes.push(wish);
        ctx.request_repaint();
        let slot = self.slots.entry(id).or_insert(Slot { width, state: State::Loading });
        slot.width = width;
        match &slot.state {
            State::Ready(texture) => shown(texture),
            _ => {
                slot.state = State::Loading;
                Shown::Loading
            }
        }
    }
}

/// Where a picture is read from.
enum From {
    File(PathBuf),
    /// A clip's video, and the time when it is not the clip's own picture.
    Video(PathBuf, Option<Moment>),
}

/// Every pass: finds what was asked for and takes what came. `is_new` says that an add-on showed
/// something new.
pub fn follow(app: &mut App, ctx: &Context, is_new: bool) {
    let (pass, now) = (ctx.cumulative_pass_nr(), ctx.input(|input| input.time));
    while let Ok((id, width, image)) = app.pictures.came.try_recv() {
        let state = match image {
            Some(image) => {
                app.pictures.memory.add(id, image.size, pass, now);
                let name = "a picture of an add-on";
                State::Ready(ctx.load_texture(name, image, TextureOptions::LINEAR))
            }
            None => State::Missing,
        };
        app.pictures.slots.insert(id, Slot { width, state });
    }
    for gone in app.pictures.memory.sweep(pass, now) {
        app.pictures.slots.remove(&gone);
    }
    if is_new {
        app.pictures.slots.retain(|_, slot| !matches!(slot.state, State::Missing));
    }
    let games: Vec<String> = app.pictures.games.keys().cloned().collect();
    for game in games {
        let art = ui_settings::quick::game_art(&mut app.settings, ctx, &GameId::new(&game));
        app.pictures.games.insert(game, art);
    }
    for wish in std::mem::take(&mut app.pictures.wishes) {
        let (id, width) = (wish.id, wish.width);
        let Some(from) = find(app, &wish) else {
            app.pictures.slots.insert(id, Slot { width, state: State::Missing });
            continue;
        };
        let (send, ctx) = (app.pictures.send.clone(), ctx.clone());
        let source = Arc::clone(&app.sources.pictures);
        app.background.spawner().spawn(move || {
            let image = read(&from, width, &source);
            // The shelf is gone with the app.
            if send.send((id, width, image)).is_ok() {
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
            let (video, _) = video(*clip)?;
            Some(From::Video(video, None))
        }
        Picture::ClipAt(clip, at) => {
            let (video, _) = video(*clip)?;
            let at = TimeSpan::from_millis(at.millis());
            Some(From::Video(video, Some(Moment { at, earliest: at })))
        }
        Picture::Game(_) | Picture::Letters(_) => None,
    }
}

fn read(from: &From, width: u32, source: &PictureSource) -> Option<ColorImage> {
    match from {
        From::File(file) => file_picture(file, width),
        From::Video(video, None) => file_picture(&picture::picture_path(video), width),
        From::Video(video, Some(moment)) => {
            let still = source(video, *moment, width).ok()?;
            let size = [still.width as usize, still.height as usize];
            Some(ColorImage::from_rgba_unmultiplied(size, &still.pixels))
        }
    }
}

/// A PNG or JPEG scaled to at most `width` pixels at its longer side.
fn file_picture(file: &Path, width: u32) -> Option<ColorImage> {
    let image = image::ImageReader::open(file).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let is_larger = image.width().max(image.height()) > width;
    let image = if is_larger { image.thumbnail(width, width) } else { image };
    let image = image.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}
