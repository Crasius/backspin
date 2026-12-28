//! The heroes' and the items' pictures, copied once from the user's own Deadlock: none ships with
//! the add-on and none is fetched. The game keeps them in its package `pak01` behind a header, as
//! plain pixels or in blocks of four by four ([`unpacked`]).

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use bsp_store::atomic;
use resvg::tiny_skia::{FilterQuality, Pixmap, PixmapPaint, PremultipliedColorU8, Transform};

use super::shop::Item;
use super::summary::Hero;
use crate::build::item_file;
use crate::logos::half;
use crate::portraits;
use crate::vpk::{find, index};

const IMAGES: &str = "panorama/images";
const HEROES: &str = "panorama/images/heroes";
const GROUNDS: &str = "panorama/images/heroes/backgrounds";
/// The most bytes read of a picture (our own; a ground has 38 MB).
const MOST: u32 = 96 << 20;
/// Plain pixels of blue, green, red and alpha, as the game numbers its formats.
const PLAIN: u8 = 28;
/// Blocks of four by four pixels in 16 bytes (DXT5).
const PACKED: u8 = 2;
/// An item's picture is halved while it stays at least this wide (our own: it is shown 24 wide).
const ITEM: u32 = 48;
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

/// Copies the pictures of `items` that are not in `folder` yet, from the package in the `game`
/// folder.
pub fn fetch_items<'a>(
    folder: &Path,
    game: &Path,
    items: impl Iterator<Item = (i64, &'a Item)>,
) -> io::Result<()> {
    let missing: Vec<_> = items.filter(|(id, _)| !item_file(folder, *id).is_file()).collect();
    if missing.is_empty() {
        return Ok(());
    }
    let index = index(&mut File::open(game.join("pak01_dir.vpk"))?)?;
    for (id, item) in missing {
        let Some((place, name)) = item.picture.rsplit_once('/') else { continue };
        let entry = find(&index, "vtex_c", &format!("{IMAGES}/{place}"), &format!("{name}_psd"));
        let picture = entry.and_then(|entry| pixels(&entry.read(game, MOST).ok()?));
        if let Some(small) = picture.and_then(small) {
            write(&item_file(folder, id), &small)?;
        }
    }
    Ok(())
}

/// `picture` halved while it is large for an item.
fn small(mut picture: Pixmap) -> Option<Pixmap> {
    while picture.width() / 2 >= ITEM {
        picture = half(&picture)?;
    }
    Some(picture)
}

fn write(file: &Path, picture: &Pixmap) -> io::Result<()> {
    atomic::write(file, &picture.encode_png().map_err(io::Error::other)?)
}

/// The largest picture in `packed`, a compiled texture in one of the two formats read.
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
    let (wide, high) = (u64::from(width), u64::from(height));
    let is_plain = match *packed.get(data + 26)? {
        PLAIN => true,
        PACKED => false,
        _ => return None,
    };
    let bytes = if is_plain { wide * high * 4 } else { wide.div_ceil(4) * high.div_ceil(4) * 16 };
    // The smaller sizes stand before the largest.
    let from = packed.len().checked_sub(usize::try_from(bytes).ok()?)?;
    let mut picture = Pixmap::new(width, height)?;
    let rows = packed.get(from..)?;
    let whole = if is_plain { None } else { Some(unpacked(rows, width)?) };
    let (rows, _) = whole.as_deref().unwrap_or(rows).as_chunks::<4>();
    for (to, [blue, green, red, alpha]) in picture.pixels_mut().iter_mut().zip(rows) {
        let by = |part: &u8| u8::try_from(u16::from(*part) * u16::from(*alpha) / 255);
        let (red, green, blue) = (by(red).ok()?, by(green).ok()?, by(blue).ok()?);
        *to = PremultipliedColorU8::from_rgba(red, green, blue, *alpha)?;
    }
    Some(picture)
}

/// The pixels of a picture `width` wide in `packed`, blocks of 16 bytes: two alphas and the place of
/// each pixel's between them in 3 bits, two colours and the same in 2 bits. Rows up to a whole block.
fn unpacked(packed: &[u8], width: u32) -> Option<Vec<u8>> {
    let width = usize::try_from(width).ok()?;
    let across = width.div_ceil(4);
    let (blocks, _) = packed.as_chunks::<16>();
    let mut rows = vec![0; width * blocks.len().div_ceil(across) * 4 * 4];
    for (at, block) in blocks.iter().enumerate() {
        let [a0, a1, a2, a3, a4, a5, a6, a7, c0, c1, c2, c3, p0, p1, p2, p3] = *block;
        let alphas = between_alphas(a0, a1);
        let colours = between_colours(u16::from_le_bytes([c0, c1]), u16::from_le_bytes([c2, c3]));
        let mut alpha_at = u64::from_le_bytes([a2, a3, a4, a5, a6, a7, 0, 0]);
        let mut colour_at = u32::from_le_bytes([p0, p1, p2, p3]);
        for pixel in 0..16 {
            let alpha = *alphas.get(usize::try_from(alpha_at & 7).ok()?)?;
            let [red, green, blue] = *colours.get(usize::try_from(colour_at & 3).ok()?)?;
            (alpha_at, colour_at) = (alpha_at >> 3, colour_at >> 2);
            let (x, y) = (at % across * 4 + pixel % 4, at / across * 4 + pixel / 4);
            if x < width {
                let place = (y * width + x) * 4;
                rows.get_mut(place..place + 4)?.copy_from_slice(&[blue, green, red, alpha]);
            }
        }
    }
    Some(rows)
}

/// The eight alphas a block chooses from.
fn between_alphas(first: u8, last: u8) -> [u8; 8] {
    let (one, other) = (u16::from(first), u16::from(last));
    let mix = |part: u16, of: u16| u8::try_from((one * (of - part) + other * part) / of);
    let mix = |part, of| mix(part, of).unwrap_or(u8::MAX);
    if first > last {
        [first, last, mix(1, 7), mix(2, 7), mix(3, 7), mix(4, 7), mix(5, 7), mix(6, 7)]
    } else {
        [first, last, mix(1, 5), mix(2, 5), mix(3, 5), mix(4, 5), 0, u8::MAX]
    }
}

/// The four colours a block chooses from, each of the two told in 5, 6 and 5 bits.
fn between_colours(first: u16, last: u16) -> [[u8; 3]; 4] {
    let whole = |of: u16| {
        let part = |bits: u16, most: u16| u8::try_from(bits * 255 / most).unwrap_or(u8::MAX);
        [part(of >> 11, 31), part((of >> 5) & 63, 63), part(of & 31, 31)]
    };
    let (one, other) = (whole(first), whole(last));
    let nearer = |near: [u8; 3], far: [u8; 3]| {
        let mix = |near: u8, far: u8| (u16::from(near) * 2 + u16::from(far)) / 3;
        let mut mixed = near;
        for (to, from) in mixed.iter_mut().zip(far) {
            *to = u8::try_from(mix(*to, from)).unwrap_or(u8::MAX);
        }
        mixed
    };
    [one, other, nearer(one, other), nearer(other, one)]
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
    fn a_picture_in_blocks_is_unpacked() {
        // Red and blue; the first pixel the first colour, the next the second, then between.
        let mut block = vec![255, 0, 0b1000, 0, 0, 0, 0, 0];
        block.extend([0x00, 0xF8, 0x1F, 0x00, 0b1110_0100, 0, 0, 0]);
        let picture = pixels(&packed(4, 4, PACKED, &block)).unwrap();
        let read = |x, y| {
            let of = picture.pixel(x, y).unwrap();
            [of.red(), of.green(), of.blue(), of.alpha()]
        };
        assert_eq!(read(0, 0), [255, 0, 0, 255]);
        assert_eq!(read(1, 0), [0, 0, 0, 0], "the second alpha is none");
        assert_eq!((read(2, 0), read(3, 0)), ([170, 0, 85, 255], [85, 0, 170, 255]));
        assert_eq!(read(3, 3), [255, 0, 0, 255]);
        let narrow = pixels(&packed(3, 2, PACKED, &block)).unwrap();
        assert_eq!((narrow.width(), narrow.pixel(2, 0).unwrap().red()), (3, 170));
        let whole = packed(4, 4, PACKED, &block);
        assert!(pixels(&whole[..40]).is_none(), "cut");
        assert_eq!(small(Pixmap::new(200, 200).unwrap()).unwrap().width(), 50);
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
