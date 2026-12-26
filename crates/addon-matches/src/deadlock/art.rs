//! The heroes' pictures, copied once from the user's own Deadlock: none ships with the add-on and
//! none is fetched. The game keeps them in its package `pak01` as plain pixels behind a header.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use bsp_store::atomic;
use resvg::tiny_skia::{FilterQuality, Pixmap, PixmapPaint, PremultipliedColorU8, Transform};

use super::summary::Hero;
use crate::portraits;
use crate::vpk::{find, index};

const HEROES: &str = "panorama/images/heroes";
const GROUNDS: &str = "panorama/images/heroes/backgrounds";
/// The most bytes read of a picture (our own; a ground has 38 MB).
const MOST: u32 = 96 << 20;
/// Plain pixels of blue, green, red and alpha, as the game numbers its formats.
const PLAIN: u8 = 28;
/// How high the hero stands on the title's ground, as a part of its height.
const STANDS: f32 = 0.86;
/// The part of the hero's picture that fades in from its left edge, where it is cut straight.
const FADES: f32 = 0.16;

/// The ground of a title for the hero `id`, if it is in the add-on's `folder`.
pub fn title(folder: &Path, id: i64) -> Option<PathBuf> {
    Some(title_file(folder, id)).filter(|file| file.is_file())
}

fn title_file(folder: &Path, id: i64) -> PathBuf {
    folder.join("titles").join(format!("{id}.png"))
}

/// Copies the small pictures of `heroes`, and the title's ground of `own`, that are not in
/// `folder` yet, from the package in the `game` folder.
pub fn fetch<'a>(
    folder: &Path,
    game: &Path,
    heroes: impl Iterator<Item = (i64, &'a Hero)>,
    own: i64,
) -> io::Result<()> {
    let is_whole =
        |id| portraits::of(folder, id).is_some() && (id != own || title(folder, id).is_some());
    let missing: Vec<_> = heroes.filter(|(id, _)| !is_whole(*id)).collect();
    if missing.is_empty() {
        return Ok(());
    }
    let index = index(&mut File::open(game.join("pak01_dir.vpk"))?)?;
    let picture = |folder: &str, name: &str| {
        let entry = find(&index, "vtex_c", folder, &format!("{name}_psd"))?;
        pixels(&entry.read(game, MOST).ok()?)
    };
    for (id, hero) in missing {
        if let Some(small) = picture(HEROES, &hero.small) {
            write(&portraits::file(folder, id), &small)?;
        }
        if id == own
            && let Some(ground) = picture(GROUNDS, &hero.ground)
        {
            let card = picture(HEROES, &hero.card);
            write(&title_file(folder, id), &joined(&ground, card.as_ref()).unwrap_or(ground))?;
        }
    }
    Ok(())
}

fn write(file: &Path, picture: &Pixmap) -> io::Result<()> {
    atomic::write(file, &picture.encode_png().map_err(io::Error::other)?)
}

/// The largest picture in `packed`, a compiled texture whose pixels are plain.
fn pixels(packed: &[u8]) -> Option<Pixmap> {
    let number = |at: usize| Some(u32::from_le_bytes(*packed.get(at..)?.first_chunk()?));
    let place = |at| usize::try_from(number(at)?).ok();
    // The header names its blocks: name, place from here, length.
    let blocks = 8 + place(8)?;
    let of_data = |at: &usize| packed.get(*at..*at + 4) == Some(b"DATA");
    let data = (0..place(12)?.min(16)).map(|block| blocks + block * 12).find(of_data)? + 4;
    let data = data + place(data)?;
    let side = |at: usize| Some(u16::from_le_bytes(*packed.get(at..)?.first_chunk()?));
    let (width, height) = (side(data + 20)?.into(), side(data + 22)?.into());
    if packed.get(data + 26) != Some(&PLAIN) {
        return None;
    }
    // The smaller sizes stand before the largest.
    let bytes = usize::try_from(u64::from(width) * u64::from(height) * 4).ok()?;
    let from = packed.len().checked_sub(bytes)?;
    let mut picture = Pixmap::new(width, height)?;
    let (rows, _) = packed.get(from..)?.as_chunks::<4>();
    for (to, [blue, green, red, alpha]) in picture.pixels_mut().iter_mut().zip(rows) {
        let by = |part: &u8| u8::try_from(u16::from(*part) * u16::from(*alpha) / 255);
        let (red, green, blue) = (by(red).ok()?, by(green).ok()?, by(blue).ok()?);
        *to = PremultipliedColorU8::from_rgba(red, green, blue, *alpha)?;
    }
    Some(picture)
}

/// `card` in front of `ground` at its right edge, at half the ground's size: that is still wider than a video needs.
#[expect(clippy::cast_precision_loss, reason = "the sides of pictures")]
fn joined(ground: &Pixmap, card: Option<&Pixmap>) -> Option<Pixmap> {
    let mut title = Pixmap::new(ground.width().div_ceil(2), ground.height().div_ceil(2))?;
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    let half = Transform::from_scale(0.5, 0.5);
    title.draw_pixmap(0, 0, ground.as_ref(), &paint, half, None);
    if let Some(mut card) = card.cloned() {
        let width = card.width().max(1) as usize;
        for (at, pixel) in card.pixels_mut().iter_mut().enumerate() {
            let shown = ((at % width) as f32 / (width as f32 * FADES)).min(1.0);
            *pixel = faded(*pixel, shown);
        }
        let (across, down) = (title.width() as f32, title.height() as f32);
        let by = down * STANDS / card.height() as f32;
        let place = Transform::from_row(
            by,
            0.0,
            0.0,
            by,
            across - card.width() as f32 * by,
            down * (1.0 - STANDS),
        );
        let paint = PixmapPaint { quality: FilterQuality::Bicubic, ..PixmapPaint::default() };
        title.draw_pixmap(0, 0, card.as_ref(), &paint, place, None);
    }
    Some(title)
}

/// `pixel` with the part `shown` of itself.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a part of a byte")]
fn faded(pixel: PremultipliedColorU8, shown: f32) -> PremultipliedColorU8 {
    let by = |part: u8| (f32::from(part) * shown) as u8;
    let (red, green, blue) = (by(pixel.red()), by(pixel.green()), by(pixel.blue()));
    PremultipliedColorU8::from_rgba(red, green, blue, by(pixel.alpha())).unwrap_or(pixel)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A compiled texture of `rows`, with a smaller size before them.
    fn packed(width: u16, height: u16, format: u8, rows: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for number in [0u32, 0, 8, 1] {
            bytes.extend(number.to_le_bytes());
        }
        bytes.extend(b"DATA");
        bytes.extend(8u32.to_le_bytes());
        bytes.extend(28u32.to_le_bytes());
        let mut data = [0; 28];
        data[20..22].copy_from_slice(&width.to_le_bytes());
        data[22..24].copy_from_slice(&height.to_le_bytes());
        data[26] = format;
        bytes.extend(data);
        bytes.extend([9; 4]);
        bytes.extend(rows);
        bytes
    }

    #[test]
    fn plain_pixels_are_read_and_others_are_not() {
        let rows = [10, 20, 30, 255, 200, 100, 50, 0];
        let picture = pixels(&packed(2, 1, PLAIN, &rows)).unwrap();
        assert_eq!(picture.data(), [30, 20, 10, 255, 0, 0, 0, 0]);
        assert!(pixels(&packed(2, 1, 20, &rows)).is_none(), "packed otherwise");
        assert!(pixels(&packed(u16::MAX, u16::MAX, PLAIN, &rows)).is_none(), "17 GB");
        let whole = packed(2, 1, PLAIN, &rows);
        for end in 0..48 {
            assert!(pixels(&whole[..end]).is_none(), "cut at {end}");
        }
    }

    #[test]
    fn the_hero_stands_on_the_right_of_the_ground() {
        let mut ground = Pixmap::new(320, 180).unwrap();
        ground.fill(resvg::tiny_skia::Color::BLACK);
        let mut card = Pixmap::new(28, 38).unwrap();
        card.fill(resvg::tiny_skia::Color::WHITE);
        let title = joined(&ground, Some(&card)).unwrap();
        assert_eq!((title.width(), title.height()), (160, 90));
        let light = |x| title.pixel(x, 60).unwrap().red();
        assert_eq!((light(20), light(130), light(159)), (0, 255, 255));
        assert!((1..200).contains(&light(105)), "it fades in: {}", light(105));
    }

    /// Writes the pictures of one hero of the installed game, to look at.
    #[test]
    #[ignore = "needs BSP_GAME, the game's citadel folder, and BSP_SHOTS, a folder"]
    fn pictures_to_look_at() {
        let path = |name| PathBuf::from(std::env::var_os(name).unwrap());
        let word = |word: &str| word.to_owned();
        let hero = Hero {
            name: word("Grey Talon"),
            small: word("archer_sm"),
            card: word("archer_card"),
            ground: word("grey_talon_bg"),
        };
        let folder = path("BSP_SHOTS");
        fetch(&folder, &path("BSP_GAME"), [(17, &hero)].into_iter(), 17).unwrap();
        assert!(portraits::of(&folder, 17).is_some() && title(&folder, 17).is_some());
    }
}
