//! The files of a package that comes from elsewhere: which of them count ([`listed`]), and what the
//! user's yes to one is about ([`sum`]).
//!
//! **A package has bounds** ([`MOST_FILES`], [`MOST_IN_ALL`]), so a folder that was picked by mistake
//! is not copied whole. A link in it leads elsewhere, and nobody follows it.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use ring::digest::{Context, SHA256};

/// The most files a package has, and the most folders (ours).
pub const MOST_FILES: usize = 500;
/// The most bytes all of them hold (ours).
pub const MOST_IN_ALL: u64 = 64 << 20;

/// What a package may still hold.
#[derive(Debug)]
struct Room {
    files: usize,
    folders: usize,
    bytes: u64,
}

impl Room {
    const ALL: Self = Self { files: MOST_FILES, folders: MOST_FILES, bytes: MOST_IN_ALL };

    /// Takes a file of so many bytes.
    fn takes(&mut self, bytes: u64) -> io::Result<()> {
        let full = || io::Error::from(io::ErrorKind::FileTooLarge);
        self.files = self.files.checked_sub(1).ok_or_else(full)?;
        self.bytes = self.bytes.checked_sub(bytes).ok_or_else(full)?;
        Ok(())
    }

    fn takes_folder(&mut self) -> io::Result<()> {
        let left = self.folders.checked_sub(1);
        self.folders = left.ok_or_else(|| io::Error::from(io::ErrorKind::FileTooLarge))?;
        Ok(())
    }
}

/// The files of the package in `folder` by their paths in it, with `/` and in their order; an error
/// when it holds more than one may (module doc).
pub fn listed(folder: &Path) -> io::Result<Vec<String>> {
    let (mut files, mut folders, mut room) = (Vec::new(), vec![String::new()], Room::ALL);
    while let Some(inside) = folders.pop() {
        for item in fs::read_dir(folder.join(&inside))? {
            let item = item?;
            let name = item.file_name().into_string().map_err(|_| io::ErrorKind::InvalidData)?;
            let path = if inside.is_empty() { name } else { format!("{inside}/{name}") };
            let about = item.metadata()?;
            if about.is_dir() {
                room.takes_folder()?;
                folders.push(path);
            } else if about.is_file() {
                room.takes(about.len())?;
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// What a yes to the package in `folder` is about, and to no other: the SHA-256 of all its files and
/// their paths, in hex digits.
pub fn sum(folder: &Path) -> io::Result<String> {
    let mut sum = Context::new(&SHA256);
    for path in listed(folder)? {
        let bytes = fs::read(folder.join(&path))?;
        for own in [path.as_bytes(), &bytes] {
            sum.update(&(own.len() as u64).to_le_bytes());
            sum.update(own);
        }
    }
    Ok(sum.finish().as_ref().iter().fold(String::new(), |mut text, byte| {
        // Writing into a text never fails.
        let _written = write!(text, "{byte:02x}");
        text
    }))
}
