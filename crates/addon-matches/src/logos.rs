//! The games' logos for the match history, from this PC alone: none ships with the add-on and none
//! is fetched. Deadlock's is the one Steam keeps, on one line; League's and Counter-Strike 2's are
//! their programs' icons (Steam's logo of the latter is dark on dark).

use std::io;
use std::path::{Path, PathBuf};

use bsp_store::{atomic, game_picture, steam};
use resvg::tiny_skia::{FilterQuality, IntSize, Pixmap, PixmapPaint, Transform};

use crate::{client, cs2, deadlock};

/// The highest a logo is kept, in pixels (our own: it is shown 22 high).
const HIGH: u32 = 72;

/// The logo of the game `id` in the add-on's `folder`, if it is there.
pub fn of(folder: &Path, id: &str) -> Option<PathBuf> {
    Some(file(folder, id)).filter(|file| file.is_file())
}

fn file(folder: &Path, id: &str) -> PathBuf {
    folder.join("logos").join(format!("{id}.png"))
}

/// Finds a game's logo on this PC.
type Find = fn() -> Option<Pixmap>;

/// Copies the logos that are not in `folder` yet, of the games that are installed.
pub fn fetch(folder: &Path) {
    let games: [(&str, Find); 3] =
        [(game_league::GAME.id, league), (cs2::GAME.id, counter_strike), (deadlock::GAME.id, lock)];
    for (id, find) in games {
        if of(folder, id).is_some() {
            continue;
        }
        let Some(logo) = find().and_then(low) else { continue };
        let png = logo.encode_png().map_err(io::Error::other);
        if let Err(error) = png.and_then(|png| atomic::write(&file(folder, id), &png)) {
            tracing::warn!("The logo of {id} was not kept: {error}");
        }
    }
}

fn league() -> Option<Pixmap> {
    icon(&client::folder()?.join("LeagueClient.exe"))
}

fn counter_strike() -> Option<Pixmap> {
    // ".../game/csgo/cfg" beside ".../game/bin/win64".
    let config = cs2::feed::config_dir()?;
    icon(&config.parent()?.parent()?.join("bin").join("win64").join("cs2.exe"))
}

fn lock() -> Option<Pixmap> {
    let app = deadlock::GAME.steam_app_id?;
    let logo = steam::art_in(&steam::steam_folder()?, app, steam::SteamArt::Logo)?;
    Pixmap::load_png(logo).ok()
}

/// The icon in the program file `exe`, read from the disk.
fn icon(exe: &Path) -> Option<Pixmap> {
    let icon = game_picture::program_icon(exe).ok()?;
    let mut pixels = icon.pixels;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let [red, green, blue, alpha] = pixel;
        for part in [red, green, blue] {
            *part = u8::try_from(u16::from(*part) * u16::from(*alpha) / 255).unwrap_or(*part);
        }
    }
    Pixmap::from_vec(pixels, IntSize::from_wh(icon.width, icon.height)?)
}

/// `logo` halved while it is higher than needed.
pub fn low(mut logo: Pixmap) -> Option<Pixmap> {
    while logo.height() / 2 >= HIGH {
        logo = half(&logo)?;
    }
    Some(logo)
}

/// `picture` at half its size.
pub fn half(picture: &Pixmap) -> Option<Pixmap> {
    let mut half = Pixmap::new((picture.width() / 2).max(1), (picture.height() / 2).max(1))?;
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    half.draw_pixmap(0, 0, picture.as_ref(), &paint, Transform::from_scale(0.5, 0.5), None);
    Some(half)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logo_is_kept_no_larger_than_it_is_shown_sharp() {
        let size = |wide, high| {
            let low = low(Pixmap::new(wide, high).unwrap()).unwrap();
            (low.width(), low.height())
        };
        assert_eq!(size(640, 144), (320, 72));
        assert_eq!(size(256, 256), (128, 128));
        assert_eq!(size(32, 32), (32, 32));
    }

    /// Writes the logos of the installed games, to look at.
    #[test]
    #[ignore = "needs BSP_SHOTS, a folder"]
    fn logos_to_look_at() {
        fetch(Path::new(&std::env::var_os("BSP_SHOTS").unwrap()));
    }
}
