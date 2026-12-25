//! The emblems of the two sides, copied once from the user's own Counter-Strike 2: none ships with
//! the add-on. The game keeps them as SVG inside its package `pak01`.
//!
//! The package's index (Valve's VPK format): a header, then names as zero-ended texts in three
//! levels (extension, folder, file), each file followed by where its bytes are.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use bsp_store::atomic;
use resvg::{tiny_skia, usvg};

use super::Side;

/// The picture's side in pixels: sharp at the library's size on a scaled display.
const SIZE: u32 = 128;
/// The most bytes read of the index and of an emblem (our own; they are about 20 MB and 9 KB).
const MOST_INDEX: u32 = 256 << 20;
const MOST_EMBLEM: u32 = 1 << 20;

/// The emblem of `side` in the add-on's `folder`, if it is there.
pub fn of(folder: &Path, side: Side) -> Option<PathBuf> {
    Some(file(folder, side)).filter(|file| file.is_file())
}

/// Copies the emblems that are not in `folder` yet from the game whose `cfg` folder is `config`.
pub fn fetch(folder: &Path, config: &Path) -> io::Result<()> {
    let missing = [Side::Ct, Side::T].into_iter().filter(|side| of(folder, *side).is_none());
    let missing: Vec<Side> = missing.collect();
    let Some(game) = config.parent().filter(|_| !missing.is_empty()) else { return Ok(()) };
    let index = index(&mut File::open(game.join("pak01_dir.vpk"))?)?;
    for side in missing {
        let name = match side {
            Side::Ct => "ct_logo",
            Side::T => "t_logo",
        };
        let gone = || io::Error::new(io::ErrorKind::NotFound, format!("no {name}"));
        let entry = find(&index, "vsvg_c", "panorama/images/icons", name).ok_or_else(gone)?;
        let mut archive = File::open(game.join(format!("pak01_{:03}.vpk", entry.archive)))?;
        archive.seek(SeekFrom::Start(entry.offset.into()))?;
        let bytes = read(&mut archive, entry.length, MOST_EMBLEM)?;
        let png = picture(&bytes).ok_or_else(gone)?;
        std::fs::create_dir_all(folder)?;
        atomic::write(&file(folder, side), &png)?;
    }
    Ok(())
}

fn file(folder: &Path, side: Side) -> PathBuf {
    folder.join(match side {
        Side::Ct => "ct.png",
        Side::T => "t.png",
    })
}

/// Where a file of the package lies.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    archive: u16,
    offset: u32,
    length: u32,
}

/// The names part of a package's index file.
fn index(package: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut number = || {
        let mut bytes = [0; 4];
        package.read_exact(&mut bytes).map(|()| u32::from_le_bytes(bytes))
    };
    let (signature, version, length) = (number()?, number()?, number()?);
    if signature != 0x55AA_1234 || !(1..=2).contains(&version) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "no package of the game"));
    }
    if version == 2 {
        for _ in 0..4 {
            number()?;
        }
    }
    read(package, length, MOST_INDEX)
}

fn read(from: &mut impl Read, length: u32, most: u32) -> io::Result<Vec<u8>> {
    if length > most {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "too large"));
    }
    let mut bytes = Vec::new();
    from.take(length.into()).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The file `folder`/`name`.`extension` in the names `index` (module doc).
fn find(index: &[u8], extension: &str, folder: &str, name: &str) -> Option<Entry> {
    let mut left = index;
    loop {
        let of_extension = text(&mut left)?;
        if of_extension.is_empty() {
            return None;
        }
        loop {
            let of_folder = text(&mut left)?;
            if of_folder.is_empty() {
                break;
            }
            loop {
                let of_name = text(&mut left)?;
                if of_name.is_empty() {
                    break;
                }
                // Checksum, bytes kept in the index, archive, offset, length, end mark.
                let (entry, rest) = left.split_first_chunk::<18>()?;
                let [_, _, _, _, k0, k1, a0, a1, o0, o1, o2, o3, l0, l1, l2, l3, _, _] = *entry;
                left = rest.get(usize::from(u16::from_le_bytes([k0, k1]))..)?;
                let is_it = of_extension == extension.as_bytes()
                    && of_folder == folder.as_bytes()
                    && of_name == name.as_bytes();
                if is_it {
                    return Some(Entry {
                        archive: u16::from_le_bytes([a0, a1]),
                        offset: u32::from_le_bytes([o0, o1, o2, o3]),
                        length: u32::from_le_bytes([l0, l1, l2, l3]),
                    });
                }
            }
        }
    }
}

/// The text at the start of `left`, which moves behind its end.
fn text<'a>(left: &mut &'a [u8]) -> Option<&'a [u8]> {
    let end = left.iter().position(|byte| *byte == 0)?;
    let (text, rest) = left.split_at(end);
    *left = rest.get(1..)?;
    Some(text)
}

/// The PNG of the drawing inside `compiled`, the game's wrapper around an SVG text.
fn picture(compiled: &[u8]) -> Option<Vec<u8>> {
    let place = |text: &[u8]| compiled.windows(text.len()).position(|part| part == text);
    let svg = compiled.get(place(b"<svg")?..place(b"</svg>")? + b"</svg>".len())?;
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(SIZE, SIZE)?;
    #[expect(clippy::cast_precision_loss, reason = "a small number")]
    let size = SIZE as f32;
    let (across, down) = (size / tree.size().width(), size / tree.size().height());
    let fit = tiny_skia::Transform::from_scale(across, down);
    resvg::render(&tree, fit, &mut pixmap.as_mut());
    pixmap.encode_png().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGO: &[u8] = b"head<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 8 8\">\
        <rect width=\"8\" height=\"8\" fill=\"#f00\"/></svg>tail";

    fn entry(name: &str, kept: &[u8], (archive, offset, length): (u16, u32, u32)) -> Vec<u8> {
        let mut bytes = [name.as_bytes(), &[0, 1, 2, 3, 4]].concat();
        bytes.extend(u16::try_from(kept.len()).unwrap().to_le_bytes());
        bytes.extend(archive.to_le_bytes());
        bytes.extend(offset.to_le_bytes());
        bytes.extend(length.to_le_bytes());
        bytes.extend([0xFF, 0xFF]);
        bytes.extend(kept);
        bytes
    }

    #[test]
    fn the_emblems_are_copied_out_of_the_games_package_once() {
        let root = std::env::temp_dir().join(format!("bsp-emblems-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&root));
        std::fs::create_dir_all(root.join("cfg")).unwrap();
        let length = u32::try_from(LOGO.len()).unwrap();
        let names = [
            b"txt\0other\0".to_vec(),
            entry("ct_logo", b"kept", (9, 9, 9)),
            b"\0\0vsvg_c\0panorama/images/icons\0".to_vec(),
            entry("ct_logo", b"", (7, 3, length)),
            entry("t_logo", b"", (7, 3, length)),
            b"\0\0\0".to_vec(),
        ]
        .concat();
        let mut package = Vec::new();
        let head = [0x55AA_1234, 2, u32::try_from(names.len()).unwrap(), 0, 0, 0, 0];
        for number in head {
            package.extend(u32::to_le_bytes(number));
        }
        package.extend(&names);
        std::fs::write(root.join("pak01_dir.vpk"), &package).unwrap();
        std::fs::write(root.join("pak01_007.vpk"), [b"...", LOGO].concat()).unwrap();
        let kept = root.join("kept");
        assert_eq!(of(&kept, Side::Ct), None);
        fetch(&kept, &root.join("cfg")).unwrap();
        for side in [Side::Ct, Side::T] {
            let png = std::fs::read(of(&kept, side).unwrap()).unwrap();
            let picture = tiny_skia::Pixmap::decode_png(&png).unwrap();
            assert_eq!((picture.width(), picture.height()), (SIZE, SIZE));
            let middle = picture.pixel(SIZE / 2, SIZE / 2).unwrap();
            assert_eq!((middle.red(), middle.alpha()), (255, 255), "it is drawn");
        }
        std::fs::remove_file(root.join("pak01_dir.vpk")).unwrap();
        fetch(&kept, &root.join("cfg")).expect("both are here already");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_cut_or_foreign_package_is_an_error_and_no_picture() {
        assert!(index(&mut &b"no package at all"[..]).is_err());
        let names = [b"vsvg_c\0a\0".to_vec(), entry("b", b"", (1, 1, 1))].concat();
        for end in 0..names.len() {
            assert_eq!(find(&names[..end], "vsvg_c", "a", "b"), None, "cut at {end}");
        }
        assert!(find(&names, "vsvg_c", "a", "b").is_some());
        assert_eq!(picture(b"</svg><svg"), None);
    }
}
