//! A picture the user picked to lay over their clips, made what Backspin keeps of it.
//!
//! - **What it may bring**, checked before a pixel is decoded: [`MOST_BYTES`] of file and [`LARGEST`] pixels a
//!   side. An export takes no larger one either. PNG and JPEG, by what the file is and not by its ending.
//! - **What is kept** is a PNG of its pixels, turned as a photo says it was taken. Nothing else of the file
//!   comes along: a photo also tells where it was taken.
//! - It reads and decodes, so it is for a worker's thread.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor, Read as _, Seek};
use std::path::Path;

use bsp_i18n::{Kept, integer, kept, text};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{DynamicImage, ImageDecoder as _, ImageError, ImageReader, Limits, RgbaImage};

/// The most pixels a side has (our own).
pub const LARGEST: u32 = 4_096;
/// The largest file (our own).
pub const MOST_BYTES: u64 = 16 << 20;
/// What decoding takes at the most: a picture of [`LARGEST`] squared with sixteen bits a colour.
const MOST_MEMORY: u64 = 8 * (LARGEST as u64) * (LARGEST as u64);

/// A picture as Backspin keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub png: Vec<u8>,
    /// Its width and height in pixels.
    pub size: [u32; 2],
}

/// Reads `file` (module doc); the user's sentence when it cannot be taken (UW-03).
pub fn read(file: &Path) -> Result<Taken, Kept> {
    let unread = |error: io::Error| kept!("picture_file.unread", error = error.to_string());
    let own = File::open(file).map_err(unread)?;
    if own.metadata().map_err(unread)?.len() > MOST_BYTES {
        return Err(kept!("picture_file.heavy", most = MOST_BYTES >> 20));
    }
    let mut bytes = Vec::new();
    // It may grow meanwhile.
    BufReader::new(own).take(MOST_BYTES).read_to_end(&mut bytes).map_err(unread)?;
    let picture = decoded(Cursor::new(&bytes))?;
    let mut png = Vec::new();
    let to = PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive);
    picture.write_with_encoder(to).map_err(|_| text!("picture_file.none"))?;
    Ok(Taken { png, size: picture.dimensions().into() })
}

/// The pixels of `file`, one that Backspin keeps.
pub fn kept(file: &Path) -> Result<RgbaImage, Kept> {
    let own = File::open(file);
    let own = own.map_err(|error| kept!("picture_file.unread", error = error.to_string()))?;
    decoded(BufReader::new(own))
}

fn decoded(from: impl BufRead + Seek) -> Result<RgbaImage, Kept> {
    let picture = turned(from).map_err(|error| match error {
        ImageError::Limits(_) => kept!("picture_file.large", most = integer(LARGEST.into())),
        _ => text!("picture_file.none").into(),
    });
    picture.map(DynamicImage::into_rgba8)
}

fn turned(from: impl BufRead + Seek) -> Result<DynamicImage, ImageError> {
    let mut reader = ImageReader::new(from).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST);
    limits.max_image_height = Some(LARGEST);
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let turned = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(turned);
    Ok(picture)
}

#[cfg(test)]
mod tests {
    use bsp_model::scratch::Folder;
    use image::{GrayImage, ImageFormat, Rgb, RgbImage, Rgba};

    use super::*;

    /// `jpeg` as a camera held upright writes it: turned a quarter to the right to be looked at, with a word
    /// of where it was.
    fn photo(jpeg: &[u8]) -> Vec<u8> {
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0".to_vec();
        // One field: orientation, a short, one of it, 6.
        exif.extend([1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
        exif.extend(b"Rosenheim");
        let length = u16::try_from(exif.len() + 2).unwrap().to_be_bytes();
        [&jpeg[..2], &[0xFF, 0xE1], &length, &exif, &jpeg[2..]].concat()
    }

    #[test]
    fn a_picture_is_kept_as_it_looks_and_with_nothing_else_of_its_file() {
        let dir = Folder::new("bsp-ui-overlay-picture-file");
        let logo =
            RgbaImage::from_fn(5, 3, |x, y| Rgba([10, 200, 30, u8::try_from(x * 40 + y).unwrap()]));
        logo.save(dir.join("logo.png")).unwrap();
        let taken = read(&dir.join("logo.png")).unwrap();
        assert_eq!(taken.size, [5, 3]);
        assert_eq!(image::load_from_memory(&taken.png).unwrap().into_rgba8(), logo);

        // Black above white, lying on its side in the file. Its ending says something else.
        let lying = RgbImage::from_fn(64, 32, |x, _| Rgb([if x < 32 { 0 } else { 255 }; 3]));
        let mut jpeg = Vec::new();
        lying.write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg).unwrap();
        std::fs::write(dir.join("photo.png"), photo(&jpeg)).unwrap();
        let taken = read(&dir.join("photo.png")).unwrap();
        let stands = image::load_from_memory(&taken.png).unwrap().into_luma8();
        assert_eq!((taken.size, stands.dimensions()), ([32, 64], (32, 64)));
        assert!(stands.get_pixel(16, 8).0[0] < 10 && stands.get_pixel(16, 56).0[0] > 245);
        assert!(!taken.png.windows(9).any(|own| own == b"Rosenheim"), "where it was taken");
    }

    #[test]
    fn what_is_no_picture_or_too_much_of_one_is_refused_with_its_reason() {
        let dir = Folder::new("bsp-ui-overlay-picture-file-refused");
        let said = |name: &str| read(&dir.join(name)).unwrap_err().said();
        GrayImage::new(LARGEST, 2).save(dir.join("wide.png")).unwrap();
        assert_eq!(read(&dir.join("wide.png")).unwrap().size, [LARGEST, 2]);
        GrayImage::new(LARGEST + 1, 2).save(dir.join("wider.png")).unwrap();
        GrayImage::new(2, LARGEST + 1).save(dir.join("higher.jpg")).unwrap();
        let large = "The picture is too large. It can be up to 4,096 pixels wide and high.";
        assert_eq!((said("wider.png"), said("higher.jpg")), (large.to_owned(), large.to_owned()));
        std::fs::write(dir.join("heavy.png"), vec![0; (16 << 20) + 1]).unwrap();
        assert_eq!(said("heavy.png"), "The file is too large. A picture can have up to 16 MB.");
        std::fs::write(dir.join("words.png"), "no picture").unwrap();
        let none = "This file is no PNG or JPEG picture, or it is damaged.";
        assert_eq!(said("words.png"), none);
        let whole = std::fs::read(dir.join("wide.png")).unwrap();
        std::fs::write(dir.join("half.png"), &whole[..whole.len() / 2]).unwrap();
        assert_eq!(said("half.png"), none);
        assert!(said("gone.png").starts_with("The file could not be read: "));
    }
}
