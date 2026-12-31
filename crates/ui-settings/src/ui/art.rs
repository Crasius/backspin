//! The games' pictures: a tile's header (460 by 215) and a game page's hero behind its banner,
//! looked up in this order ([`lookup`]): the user's own picture, the Steam client's
//! (`bsp_store::steam`, by the game's Steam app id), the art a game with an integration ships in
//! its package (`bsp_games::builtin_art`), the icon of the game's program file when the app knows
//! that file, else none. Each is read and decoded once on a background worker the first time a page
//! asks for it, and kept as a texture while the app runs; until it is there, or when the game has
//! none, the tile shows the game's name and the banner its plain fill. A picture is cover-cropped
//! to its place; an icon ([`GamePicture::Icon`]) is drawn whole, [`ICON_SIDE`] square, centred on
//! the plain fill ([`paint`]).
//!
//! - **The user's own picture** ([`Art::set_own`], [`Art::remove_own`]): stored or removed on a
//!   worker; then the game's pictures are read anew. A failure comes back as a sentence for the
//!   activity log ([`Art::take_failures`]).
//! - **Programs** ([`Art::remember_program`]): the program file of a game the user added by it,
//!   kept in `game-programs.json` (`bsp_store::game_picture`, Programs).
//!
//! Reading the files touches no game: the icon comes out of the program file on the disk, never
//! a running process (rule `anticheat`), and nothing opens a connection (rule `desktop`,
//! Network).
//!
//! The Sharper regions board's still is read the same way ([`Art::still`]): the picture of the
//! game's newest clip (`bsp_store::library::picture`), a file the library wrote beside the clip.
//!
//! **A running program's icon** ([`Art::program_icon`]): Add a game's Running now card shows the
//! icon of each program file the recorder lists, read the same way from the file on the disk and
//! kept per path while the app runs. Nothing waits for it ([`Art::is_loading`] leaves it out):
//! the card draws a stand-in until it is there, and a dialog that closed takes it later.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_games::{builtin_art, steam_app_id};
use bsp_i18n::{Kept, kept};
use bsp_model::game::GameId;
use bsp_model::time::WallTime;
use bsp_store::AppPaths;
use bsp_store::game_picture::{self, Source};
use bsp_store::library::picture::{self, Picture};
use bsp_store::steam::{self, SteamArt};
use egui::{ColorImage, Context, CornerRadius, Rect, TextureHandle, TextureOptions, Ui, pos2};
use ui_base::runtime::Spawner;

/// The widest a picture is decoded (our own number: a banner across a 2560 px window).
const MAX_WIDTH: u32 = 2560;
/// The side of a program's icon on a tile or a banner (our own number: the size Explorer's
/// "Large icons" shows a program at, clear on a tile 140 px high and inside the banner's 120).
pub(crate) const ICON_SIDE: f32 = 64.0;

/// One kind of picture of one game.
type Key = (GameId, Kind);
/// A decoded picture and where it came from.
type Decoded = Option<(Picture, GamePicture)>;

/// The pictures a page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    /// A gallery tile's.
    Header,
    /// A game page's banner.
    Hero,
    /// The Sharper regions board's still: the picture of the game's newest clip.
    Still,
}

/// Where the picture a tile or a banner shows came from (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GamePicture {
    /// The user's own picture.
    Own,
    /// The Steam client's picture.
    Steam,
    /// The picture the game's package ships.
    BuiltIn,
    /// The icon of the game's program file.
    Icon,
}

/// A picture as a page draws it.
#[derive(Clone)]
pub(crate) struct Shown {
    pub texture: TextureHandle,
    pub from: GamePicture,
}

impl Shown {
    /// A program's icon is drawn whole and centred, not cover-cropped (module doc).
    pub(crate) fn is_icon(&self) -> bool {
        self.from == GamePicture::Icon
    }
}

/// A change of an own picture or of a program file that ended.
enum Change {
    /// It is done: the game's pictures are read anew.
    Done(GameId),
    /// It failed, in a sentence for the activity log.
    Failed(GameId, Kept),
}

/// The pictures read so far (module doc).
pub(crate) struct Art {
    steam: Option<PathBuf>,
    paths: AppPaths,
    /// The program file of each game the user added by it (module doc, Programs).
    programs: BTreeMap<GameId, PathBuf>,
    /// Whether each game asked about has an own picture, as last seen or set.
    owns: HashMap<GameId, bool>,
    /// The picture file of each game's newest clip ([`Self::set_stills`]).
    stills: HashMap<GameId, PathBuf>,
    spawner: Spawner,
    /// Each picture asked for: its texture once decoded; `None` while it loads or when there is
    /// none.
    shown: HashMap<Key, Option<Shown>>,
    /// Counts the times pictures were forgotten: a read started before is stale when it ends.
    epoch: u64,
    /// The reads and changes started and not taken yet.
    pending: usize,
    decoded: Receiver<(Key, u64, Decoded)>,
    send: Sender<(Key, u64, Decoded)>,
    changed: Receiver<Change>,
    send_change: Sender<Change>,
    /// The failures not taken yet ([`Self::take_failures`]).
    failures: Vec<Kept>,
    /// Each running program's icon asked for (module doc): its texture once decoded; `None` while
    /// it loads or when the file holds none.
    icons: HashMap<PathBuf, Option<TextureHandle>>,
    icon_read: Receiver<(PathBuf, Option<Picture>)>,
    send_icon: Sender<(PathBuf, Option<Picture>)>,
}

impl Art {
    pub(crate) fn new(steam: Option<PathBuf>, paths: AppPaths, spawner: Spawner) -> Self {
        let (send, decoded) = mpsc::channel();
        let (send_change, changed) = mpsc::channel();
        let (send_icon, icon_read) = mpsc::channel();
        Self {
            steam,
            programs: game_picture::programs(&paths),
            paths,
            owns: HashMap::new(),
            stills: HashMap::new(),
            spawner,
            shown: HashMap::new(),
            epoch: 0,
            pending: 0,
            decoded,
            send,
            changed,
            send_change,
            failures: Vec::new(),
            icons: HashMap::new(),
            icon_read,
            send_icon,
        }
    }

    /// The icon of the running program file `exe` (module doc), if it is there; the first ask
    /// starts its read.
    pub(crate) fn program_icon(&mut self, ctx: &Context, exe: &Path) -> Option<TextureHandle> {
        while let Ok((file, read)) = self.icon_read.try_recv() {
            let shown = read.and_then(|icon| {
                let name = format!("ui-settings program icon {}", file.display());
                to_texture(ctx, name, &icon)
            });
            self.icons.insert(file, shown);
        }
        if let Some(shown) = self.icons.get(exe) {
            return shown.clone();
        }
        self.icons.insert(exe.to_path_buf(), None);
        let (send, exe, ctx) = (self.send_icon.clone(), exe.to_path_buf(), ctx.clone());
        self.spawner.spawn(move || {
            let icon = game_picture::program_icon(&exe).ok();
            // The page went away when nobody receives; nothing waits for the icon then.
            let _gone = send.send((exe, icon));
            ctx.request_repaint();
        });
        None
    }

    /// The picture of kind `kind` of `game`, if it is there; the first ask starts its read.
    pub(crate) fn get(&mut self, ctx: &Context, game: &GameId, kind: Kind) -> Option<Shown> {
        let builtin = builtin_art(game);
        let (art, builtin) = match kind {
            Kind::Header => (SteamArt::Header, builtin.map(|art| art.header)),
            Kind::Hero => (SteamArt::Hero, builtin.map(|art| art.hero)),
            Kind::Still => return None,
        };
        let own = self.paths.game_picture_file(game);
        let steam = self.steam.clone().zip(steam_app_id(game));
        let program = self.programs.get(game).cloned();
        self.read(ctx, (game.clone(), kind), move || {
            let own = own.is_file().then_some(own);
            let steam = steam.and_then(|(steam, app_id)| steam::art_in(&steam, app_id, art));
            lookup(own, steam, builtin, program)
        })
    }

    /// Whether `game` has an own picture (module doc); the first ask looks at the disk.
    pub(crate) fn has_own(&mut self, game: &GameId) -> bool {
        let paths = &self.paths;
        *self.owns.entry(game.clone()).or_insert_with(|| game_picture::own(paths, game).is_some())
    }

    /// Makes the picture file `file` the own picture of `game`, on a worker (module doc).
    pub(crate) fn set_own(&mut self, ctx: &Context, game: &GameId, file: PathBuf) {
        let paths = self.paths.clone();
        self.change(ctx, game, move |game| {
            game_picture::set_own(&paths, game, &file).map_err(|error| {
                kept!(
                    "picture.not_taken",
                    file = file.display().to_string(),
                    error = error.to_string()
                )
            })
        });
        self.owns.insert(game.clone(), true);
    }

    /// Takes the own picture of `game` away, on a worker (module doc).
    pub(crate) fn remove_own(&mut self, ctx: &Context, game: &GameId) {
        let paths = self.paths.clone();
        self.change(ctx, game, move |game| {
            game_picture::remove_own(&paths, game)
                .map_err(|error| kept!("picture.not_removed", error = error.to_string()))
        });
        self.owns.insert(game.clone(), false);
    }

    /// Remembers `exe` as the program file of `game`, whose icon shows when it has no other
    /// picture (module doc, Programs).
    pub(crate) fn remember_program(&mut self, game: &GameId, exe: &Path) {
        self.programs.insert(game.clone(), exe.to_path_buf());
        self.forget(game);
        let (paths, exe, game) = (self.paths.clone(), exe.to_path_buf(), game.clone());
        let send = self.send_change.clone();
        self.pending += 1;
        // The file only keeps the path for the next start: the picture reads it from memory.
        self.spawner.spawn(move || {
            let change = match game_picture::remember_program(&paths, &game, &exe) {
                Ok(()) => Change::Done(game),
                Err(error) => {
                    let why = kept!("picture.not_remembered", error = error.to_string());
                    Change::Failed(game, why)
                }
            };
            let _gone = send.send(change);
        });
    }

    /// The tile's and the banner's pictures of `game` are read anew; reads still running are
    /// stale ([`Self::take`]).
    fn forget(&mut self, game: &GameId) {
        self.shown.remove(&(game.clone(), Kind::Header));
        self.shown.remove(&(game.clone(), Kind::Hero));
        self.epoch += 1;
    }

    /// Lets every texture go; what is drawn next is read anew, and reads still running are stale.
    pub(crate) fn forget_all(&mut self) {
        self.shown.clear();
        self.icons.clear();
        self.epoch += 1;
    }

    /// The sentences of the changes that failed since the last call, each naming its game.
    pub(crate) fn take_failures(&mut self, ctx: &Context) -> Vec<Kept> {
        self.take(ctx);
        std::mem::take(&mut self.failures)
    }

    /// Runs `work` for `game` on a worker; when it ends, the game's pictures are read anew.
    fn change(
        &mut self,
        ctx: &Context,
        game: &GameId,
        work: impl FnOnce(&GameId) -> Result<(), Kept> + Send + 'static,
    ) {
        let send = self.send_change.clone();
        let (ctx, game) = (ctx.clone(), game.clone());
        self.pending += 1;
        self.spawner.spawn(move || {
            let change = match work(&game) {
                Ok(()) => Change::Done(game),
                Err(why) => Change::Failed(game, why),
            };
            // The page went away when nobody receives; nothing waits for the change then.
            let _gone = send.send(change);
            ctx.request_repaint();
        });
    }

    /// Of `clips` (a clip's game, when it was made and its picture file, in any order), the
    /// newest of each game is its board's still.
    pub(crate) fn set_stills(
        &mut self,
        clips: impl IntoIterator<Item = (GameId, WallTime, PathBuf)>,
    ) {
        let mut newest: HashMap<GameId, (WallTime, PathBuf)> = HashMap::new();
        for (game, made, picture) in clips {
            if newest.get(&game).is_none_or(|(known, _)| made > *known) {
                newest.insert(game, (made, picture));
            }
        }
        self.stills = newest.into_iter().map(|(game, (_, picture))| (game, picture)).collect();
    }

    /// The board's still of `game`, if it is there; the first ask starts its read. `None` for
    /// a game without a clip.
    pub(crate) fn still(&mut self, ctx: &Context, game: &GameId) -> Option<TextureHandle> {
        let file = self.stills.get(game)?.clone();
        let own = move || Some(Found::File(Source::Own(file)));
        let shown = self.read(ctx, (game.clone(), Kind::Still), own);
        shown.map(|shown| shown.texture)
    }

    /// The board opens again: the still is read anew, the game may have a newer clip.
    pub(crate) fn forget_still(&mut self, game: &GameId) {
        self.shown.remove(&(game.clone(), Kind::Still));
    }

    /// The picture under `key`; the first ask reads and decodes what `source` finds.
    fn read(
        &mut self,
        ctx: &Context,
        key: Key,
        source: impl FnOnce() -> Option<Found> + Send + 'static,
    ) -> Option<Shown> {
        self.take(ctx);
        if let Some(shown) = self.shown.get(&key) {
            return shown.clone();
        }
        self.shown.insert(key.clone(), None);
        let (send, epoch) = (self.send.clone(), self.epoch);
        let ctx = ctx.clone();
        self.pending += 1;
        self.spawner.spawn(move || {
            let decode = |file: PathBuf| {
                std::fs::read(file).ok().and_then(|bytes| picture::decode(&bytes, MAX_WIDTH).ok())
            };
            let read = match source() {
                Some(Found::File(Source::Own(file))) => {
                    decode(file).map(|picture| (picture, GamePicture::Own))
                }
                Some(Found::File(Source::Steam(file))) => {
                    decode(file).map(|picture| (picture, GamePicture::Steam))
                }
                Some(Found::BuiltIn(file)) => {
                    decode(file).map(|picture| (picture, GamePicture::BuiltIn))
                }
                Some(Found::File(Source::Icon(exe))) => {
                    game_picture::program_icon(&exe).ok().map(|icon| (icon, GamePicture::Icon))
                }
                None => None,
            };
            // The page went away when nobody receives; nothing waits for the picture then.
            let _gone = send.send((key, epoch, read));
            ctx.request_repaint();
        });
        None
    }

    /// Where the picture of kind `kind` of `game` came from, once it is read and shown; starts
    /// no read.
    pub(crate) fn shown(&self, game: &GameId, kind: Kind) -> Option<GamePicture> {
        self.shown.get(&(game.clone(), kind))?.as_ref().map(|shown| shown.from)
    }

    /// Whether a picture asked for is still read or decoded, or a change still runs; a running
    /// program's icon is left out (module doc).
    pub(crate) const fn is_loading(&self) -> bool {
        self.pending > 0
    }

    /// Turns every decoded picture into its texture, and reads a changed game's pictures anew.
    fn take(&mut self, ctx: &Context) {
        while let Ok(change) = self.changed.try_recv() {
            self.pending = self.pending.saturating_sub(1);
            let game = match change {
                Change::Done(game) => game,
                Change::Failed(game, why) => {
                    self.owns.remove(&game);
                    self.failures.push(kept!(
                        "picture.failure",
                        game = game.as_str(),
                        failure = why
                    ));
                    game
                }
            };
            self.forget(&game);
        }
        while let Ok(((game, kind), epoch, read)) = self.decoded.try_recv() {
            self.pending = self.pending.saturating_sub(1);
            if epoch != self.epoch {
                // Started before a change: the next ask reads it anew.
                self.shown.remove(&(game, kind));
                continue;
            }
            let shown = read.and_then(|(picture, from)| {
                Some(Shown { texture: texture(ctx, &game, kind, &picture)?, from })
            });
            self.shown.insert((game, kind), shown);
        }
    }
}

/// Where a game's picture is read from ([`lookup`]).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    /// A file on the disk: the user's, Steam's, or the program file whose icon is drawn.
    File(Source),
    /// The JPEG the game's package ships.
    BuiltIn(PathBuf),
}

/// The picture of a game from what is there, in the module doc's order: the user's `own`, then
/// `steam`'s (both as `bsp_store::game_picture::pick` orders them), then the `builtin` art, then
/// the icon of `program`; `None` when none is there.
fn lookup(
    own: Option<PathBuf>,
    steam: Option<PathBuf>,
    builtin: Option<PathBuf>,
    program: Option<PathBuf>,
) -> Option<Found> {
    game_picture::pick(own, steam, None)
        .map(Found::File)
        .or_else(|| builtin.map(Found::BuiltIn))
        .or_else(|| program.map(|exe| Found::File(Source::Icon(exe))))
}

fn texture(ctx: &Context, game: &GameId, kind: Kind, picture: &Picture) -> Option<TextureHandle> {
    to_texture(ctx, format!("ui-settings {} {kind:?}", game.as_str()), picture)
}

/// `picture` as a texture called `name`.
fn to_texture(ctx: &Context, name: String, picture: &Picture) -> Option<TextureHandle> {
    let size = [usize::try_from(picture.width).ok()?, usize::try_from(picture.height).ok()?];
    let image = ColorImage::from_rgba_unmultiplied(size, &picture.pixels);
    Some(ctx.load_texture(name, image, TextureOptions::LINEAR))
}

/// Draws `shown` in `rect` (module doc): a picture cover-cropped with its band `y` of the way
/// down in view and `corners`; an icon whole and centred at [`ICON_SIDE`] (smaller when `rect`
/// is lower), on whatever the caller filled `rect` with.
pub(crate) fn paint(ui: &Ui, shown: &Shown, rect: Rect, corners: CornerRadius, y: f32) {
    if shown.is_icon() {
        let side = ICON_SIDE.min(rect.height() * 0.6).min(rect.width() * 0.6);
        let at = Rect::from_center_size(rect.center(), egui::Vec2::splat(side));
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter_at(rect).image(shown.texture.id(), at, full, egui::Color32::WHITE);
        return;
    }
    let uv = cover(shown.texture.resolution_vec2(), rect.size(), y);
    egui::Image::new((shown.texture.id(), rect.size()))
        .uv(uv)
        .corner_radius(corners)
        .paint_at(ui, rect);
}

/// The uv rect that covers a place of `rect` size with an image of `image` size
/// (`object-fit: cover`), the visible band `y` of the way down (`object-position: center y`).
pub(crate) fn cover(image: egui::Vec2, rect: egui::Vec2, y: f32) -> Rect {
    let scale = (rect.x / image.x).max(rect.y / image.y);
    let shown = rect / (image * scale);
    let x0 = (1.0 - shown.x) / 2.0;
    let y0 = (1.0 - shown.y) * y;
    Rect::from_min_size(pos2(x0, y0), shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Built-in art shows where neither the user nor Steam has a picture, and before the program's
    /// icon; the own picture and Steam's win over it.
    #[test]
    fn built_in_art_comes_after_the_own_picture_and_steams_and_before_the_icon() {
        let art = || Some(PathBuf::from("addons/game/hero.jpg"));
        let own = || Some(PathBuf::from("own.jpg"));
        let steam = || Some(PathBuf::from("hero.jpg"));
        let exe = || Some(PathBuf::from("g.exe"));
        let built_in = art().map(Found::BuiltIn);
        assert_eq!(lookup(None, None, art(), exe()), built_in, "over the icon");
        assert_eq!(lookup(None, None, art(), None), built_in);
        let steams = Some(Found::File(Source::Steam(PathBuf::from("hero.jpg"))));
        assert_eq!(lookup(None, steam(), art(), exe()), steams, "Steam's wins");
        let owns = Some(Found::File(Source::Own(PathBuf::from("own.jpg"))));
        assert_eq!(lookup(own(), steam(), art(), exe()), owns, "the own picture wins");
        assert_eq!(lookup(own(), None, art(), None), owns);
        let icon = Some(Found::File(Source::Icon(PathBuf::from("g.exe"))));
        assert_eq!(lookup(None, None, None, exe()), icon, "the icon without built-in art");
        assert_eq!(lookup(None, None, None, None), None);
    }

    /// Every game that ships built-in art (one that is not Steam-only, `bsp_games::builtin_art`)
    /// ships a header and a hero that decode, the header in Steam's header shape and the hero a
    /// banner's width.
    #[test]
    fn every_shipped_built_in_art_decodes() {
        let decoded = |file: &Path| {
            picture::decode(&std::fs::read(file).unwrap(), MAX_WIDTH)
                .unwrap_or_else(|error| panic!("{}: {error:?}", file.display()))
        };
        let shipped: Vec<_> = bsp_games::games()
            .into_iter()
            .filter_map(|game| Some((game.id, builtin_art(&GameId::new(game.id))?)))
            .collect();
        for (id, art) in &shipped {
            let header = decoded(&art.header);
            assert_eq!((header.width, header.height), (460, 215), "{id}: the header");
            let hero = decoded(&art.hero);
            assert!((1200..=1280).contains(&hero.width), "{id}: the hero {}", hero.width);
            assert!(hero.width > 2 * hero.height, "{id}: a banner's shape");
        }
        assert!(shipped.len() >= 2, "League of Legends and Battlefield 6 at least");
    }

    /// A picture of the tile's own shape shows whole; a wider or a taller one loses its sides or
    /// its top and bottom, never its shape.
    #[test]
    fn cover_keeps_the_shape_and_crops_only_what_does_not_fit() {
        let tile = egui::vec2(460.0, 215.0);
        let whole = cover(tile * 2.0, tile, 0.5);
        assert!((whole.min.x).abs() < 1e-6 && (whole.max.y - 1.0).abs() < 1e-6, "{whole:?}");
        let wide = cover(egui::vec2(1920.0, 620.0), tile, 0.5);
        assert!(wide.min.x > 0.0 && (wide.height() - 1.0).abs() < 1e-6, "{wide:?}");
        let tall = cover(egui::vec2(600.0, 900.0), tile, 0.3);
        assert!((tall.width() - 1.0).abs() < 1e-6 && tall.min.y > 0.0, "{tall:?}");
        assert!((tall.min.y / (1.0 - tall.height()) - 0.3).abs() < 1e-4, "30 % down");
    }
}
