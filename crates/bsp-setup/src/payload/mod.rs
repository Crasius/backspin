//! The payload: the base and every add-on, appended to the setup's own file. The CI
//! builds the setup once and attaches the freshly built packages after their builds
//! (`ci/pack-setup.sh`), so no `include_bytes!` waits on another build.
//!
//! ```text
//! [ the setup program ][ payload: tar, gzip -9 ][ trailer: "BSPSETUP" + 16 hex digits ]
//! ```
//!
//! The trailer is text so that a shell writes it with `printf`: the magic and the payload's
//! length in bytes as 16 lower-case hex digits; the payload ends where the trailer starts.
//! Inside the gzip stream is a ustar archive ([`tar`]) laid out as `dist\` is (rule
//! `rust`, Ship): the base's files at the top (`Backspin.exe`, `Backspin Recorder.exe`, the
//! notices), each add-on under `addons2/<id>/` with its `addon.json` (`bsp_store::packages`).
//! Nothing else may stand in it ([`Place::of`]): a path that climbs out or a file of `addons2/`
//! itself is an error, so an archive can never write outside the install folder.
//!
//! Deflate, not zstd: the workspace already links flate2's pure-Rust decoder, a shell packs it
//! with `gzip` alone, and the decode of the whole payload takes a fraction of a second; the
//! sizes are in `docs/release.md`, Packages. gzip's CRC-32 is checked at the end of every read
//! ([`tar::Entries::finish`]), so a damaged download fails before anything is swapped
//! in.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Take};
use std::path::{Path, PathBuf};

use backspin_contract::package::is_id;
use bsp_i18n::t;
use bsp_store::packages::{PACKAGE_FILE, SHIPPED_FOLDER};
use flate2::read::GzDecoder;

pub mod tar;

use tar::Entries;

/// What the trailer starts with.
pub const MAGIC: &[u8; 8] = b"BSPSETUP";
/// The trailer's length: the magic and 16 hex digits.
pub const TRAILER_LEN: u64 = 24;

/// Where a file of the payload goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// A file of the base, at the top of the install folder.
    Base(String),
    /// A file of the add-on `id`: its path below `addons2\<id>\`.
    Addon { id: String, file: PathBuf },
}

impl Place {
    /// The place of the archive path `path`, or why it may not stand in a payload.
    pub fn of(path: &str) -> io::Result<Self> {
        let parts: Vec<&str> = path.split('/').collect();
        let bad = |why: &str| {
            let words = t!("payload.path", path = format!("{path:?}"), why);
            io::Error::new(io::ErrorKind::InvalidData, words)
        };
        if parts.iter().any(|part| !is_plain_name(part)) {
            return Err(bad(t!("payload.plain_names")));
        }
        match parts.as_slice() {
            [file] if *file != SHIPPED_FOLDER => Ok(Self::Base((*file).to_owned())),
            [SHIPPED_FOLDER, id, file @ ..] if is_id(id) && !file.is_empty() => {
                Ok(Self::Addon { id: (*id).to_owned(), file: file.iter().collect() })
            }
            _ => Err(bad(t!("payload.other_files"))),
        }
    }

    /// The path below the install folder.
    pub fn relative(&self) -> PathBuf {
        match self {
            Self::Base(file) => PathBuf::from(file),
            Self::Addon { id, file } => Path::new(SHIPPED_FOLDER).join(id).join(file),
        }
    }
}

/// A name without separators, drive colons or the dot names.
fn is_plain_name(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
}

/// What a payload holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    /// The base's files.
    pub base: Vec<String>,
    /// The add-ons, by id.
    pub addons: BTreeSet<String>,
    /// The size of all files, for the progress.
    pub bytes: u64,
}

/// The payload of a setup file.
#[derive(Clone, Debug)]
pub struct Payload {
    file: PathBuf,
    offset: u64,
    len: u64,
}

impl Payload {
    /// The payload on `file`'s tail; `None` when it has no trailer (a setup built without one).
    pub fn of_file(file: &Path) -> io::Result<Option<Self>> {
        let mut handle = File::open(file)?;
        let size = handle.metadata()?.len();
        let Some(start) = size.checked_sub(TRAILER_LEN) else { return Ok(None) };
        handle.seek(SeekFrom::Start(start))?;
        let mut trailer = [0_u8; 24];
        handle.read_exact(&mut trailer)?;
        let (magic, digits) = trailer.split_at(MAGIC.len());
        if magic != MAGIC {
            return Ok(None);
        }
        let len = std::str::from_utf8(digits)
            .ok()
            .and_then(|digits| u64::from_str_radix(digits, 16).ok())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, t!("payload.trailer_length"))
            })?;
        let offset = start.checked_sub(len).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, t!("payload.trailer_too_long"))
        })?;
        Ok(Some(Self { file: file.to_owned(), offset, len }))
    }

    /// The file the payload lives in.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The archive's files, read from the start.
    pub fn entries(&self) -> io::Result<Entries<GzDecoder<Take<BufReader<File>>>>> {
        let mut file = File::open(&self.file)?;
        file.seek(SeekFrom::Start(self.offset))?;
        Ok(Entries::new(GzDecoder::new(BufReader::new(file).take(self.len))))
    }

    /// Reads the whole payload once: its base files, its add-ons, and whether its checksum holds.
    pub fn contents(&self) -> io::Result<Contents> {
        let mut entries = self.entries()?;
        let mut contents = Contents::default();
        let mut described = BTreeSet::new();
        while let Some(header) = entries.next_file()? {
            contents.bytes += header.size;
            match Place::of(&header.path)? {
                Place::Base(file) => contents.base.push(file),
                Place::Addon { id, file } => {
                    if file == Path::new(PACKAGE_FILE) {
                        described.insert(id.clone());
                    }
                    contents.addons.insert(id);
                }
            }
        }
        entries.finish()?;
        if let Some(id) = contents.addons.difference(&described).next() {
            let words = t!("payload.no_manifest", id, file = PACKAGE_FILE);
            return Err(io::Error::new(io::ErrorKind::InvalidData, words));
        }
        Ok(contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_base_files_and_add_on_files_have_a_place() {
        assert_eq!(Place::of("Backspin.exe").unwrap(), Place::Base("Backspin.exe".into()));
        assert_eq!(
            Place::of("addons2/cs2/game/icon.png").unwrap().relative(),
            Path::new(r"addons2\cs2\game\icon.png")
        );
        for bad in [
            "../evil.exe",
            "addons2/x/../../evil.exe",
            "addons2/Bad Id/addon.json",
            "addons2/x",
            "addons2",
            "other/x/file",
            "C:/Windows/evil.exe",
            "a\\b.exe",
            "",
        ] {
            assert!(Place::of(bad).is_err(), "{bad} was accepted");
        }
    }
}
