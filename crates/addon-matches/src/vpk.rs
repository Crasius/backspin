//! A game's package `pak01` (Valve's VPK format), read only: its index is a header, then names as
//! zero-ended texts in three levels (extension, folder, file), each file followed by where its
//! bytes are.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// The most bytes read of the index (our own; they are about 20 MB).
const MOST_INDEX: u32 = 256 << 20;

/// Where a file of the package lies.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    archive: u16,
    offset: u32,
    length: u32,
}

impl Entry {
    /// Its bytes from the archives in the `game` folder, `most` at the most.
    pub fn read(&self, game: &Path, most: u32) -> io::Result<Vec<u8>> {
        let mut archive = File::open(game.join(format!("pak01_{:03}.vpk", self.archive)))?;
        archive.seek(SeekFrom::Start(self.offset.into()))?;
        read(&mut archive, self.length, most)
    }
}

/// The names part of a package's index file.
pub fn index(package: &mut impl Read) -> io::Result<Vec<u8>> {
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
pub fn find(index: &[u8], extension: &str, folder: &str, name: &str) -> Option<Entry> {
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
