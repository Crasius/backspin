//! The files of a package that comes from elsewhere: which of them count ([`listed`]), what they may be
//! called ([`is_name`]), and what the user's yes to one is about ([`sum`]).
//!
//! **A package has bounds** ([`Room`]), so a folder that was picked by mistake is not copied whole, and
//! nobody's file fills the drive. A link in a folder leads elsewhere, and nobody follows it.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use backspin_contract::package::{MOST_FILES, MOST_IN_ALL};
use ring::digest::{Context, SHA256};

use crate::paths::is_device_name;

/// What a package may still hold.
#[derive(Debug)]
pub struct Room {
    files: usize,
    folders: usize,
    bytes: u64,
}

impl Room {
    pub const ALL: Self = Self { files: MOST_FILES, folders: MOST_FILES, bytes: MOST_IN_ALL };

    /// How many bytes it may still have.
    pub const fn left(&self) -> u64 {
        self.bytes
    }

    /// Takes a file of so many bytes.
    pub fn takes(&mut self, bytes: u64) -> io::Result<()> {
        let full = || io::Error::from(io::ErrorKind::FileTooLarge);
        self.files = self.files.checked_sub(1).ok_or_else(full)?;
        self.bytes = self.bytes.checked_sub(bytes).ok_or_else(full)?;
        Ok(())
    }

    pub fn takes_folder(&mut self) -> io::Result<()> {
        let left = self.folders.checked_sub(1);
        self.folders = left.ok_or_else(|| io::Error::from(io::ErrorKind::FileTooLarge))?;
        Ok(())
    }
}

/// Whether `path`, with `/`, names one file inside a folder and nothing else on Windows, which drops
/// dots and spaces at the end of a name and opens a device for some.
pub fn is_name(path: &str) -> bool {
    path.split('/').all(|part| {
        let stem = part.split('.').next().unwrap_or_default();
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(|c: char| c.is_control() || r#"\:*?"<>|"#.contains(c))
            && !is_device_name(stem.trim_end())
    })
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
