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
//! The user picks the add-ons that keep clips elsewhere ([`Contents::addons`]). The others (the
//! games, the collections, the input overlays) are part of Backspin and count as its base.
//!
//! Deflate, not zstd: the workspace already links flate2's pure-Rust decoder, a shell packs it
//! with `gzip` alone, and the decode of the whole payload takes a fraction of a second; the
//! sizes are in `docs/release.md`, Packages. gzip's CRC-32 is checked at the end of every read
//! ([`tar::Entries::finish`]), so a damaged download fails before anything is swapped
//! in.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Take};
use std::path::{Path, PathBuf};

use backspin_contract::CONTRACT;
use backspin_contract::package::{PACKAGE_FILE, Package, is_id};
use backspin_contract::place::Place as At;
use bsp_i18n::{language, t};
use bsp_store::packages::MOST_DESCRIPTION;
use flate2::read::GzDecoder;

pub mod tar;

use crate::layout::ADDONS_DIR;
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
            [file] if *file != ADDONS_DIR => Ok(Self::Base((*file).to_owned())),
            [ADDONS_DIR, id, file @ ..] if is_id(id) && !file.is_empty() => {
                Ok(Self::Addon { id: (*id).to_owned(), file: file.iter().collect() })
            }
            _ => Err(bad(t!("payload.other_files"))),
        }
    }

    /// The path below the install folder.
    pub fn relative(&self) -> PathBuf {
        match self {
            Self::Base(file) => PathBuf::from(file),
            Self::Addon { id, file } => Path::new(ADDONS_DIR).join(id).join(file),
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

/// One add-on the payload carries and the user picks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonPackage {
    pub id: String,
    pub name: String,
    /// One line about it for the setup's list (module [`describe`]).
    pub line: String,
    pub version: String,
    /// Its files' bytes, for the progress and the estimated size.
    pub bytes: u64,
}

/// What a payload holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    /// The base's files at the top of the folder, and the size of everything always installed.
    pub base: Vec<String>,
    pub base_bytes: u64,
    /// The add-ons that are always installed.
    pub always: BTreeSet<String>,
    /// The add-ons the user picks, by id.
    pub addons: BTreeMap<String, AddonPackage>,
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

    /// Reads the whole payload once: its base files, its add-ons with their manifests, and
    /// whether its checksum holds.
    pub fn contents(&self) -> io::Result<Contents> {
        let mut entries = self.entries()?;
        let mut contents = Contents::default();
        let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
        while let Some(header) = entries.next_file()? {
            match Place::of(&header.path)? {
                Place::Base(file) => {
                    contents.base.push(file);
                    contents.base_bytes += header.size;
                }
                Place::Addon { id, file } => {
                    *sizes.entry(id.clone()).or_default() += header.size;
                    if file == Path::new(PACKAGE_FILE) {
                        let bytes = entries.read_body(MOST_DESCRIPTION)?;
                        match describe(&id, &bytes)? {
                            Some(package) => {
                                contents.addons.insert(id, package);
                            }
                            None => {
                                contents.always.insert(id);
                            }
                        }
                    }
                }
            }
        }
        entries.finish()?;
        for (id, bytes) in sizes {
            if contents.always.contains(&id) {
                contents.base_bytes += bytes;
            } else if let Some(package) = contents.addons.get_mut(&id) {
                package.bytes = bytes;
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    t!("payload.no_manifest", id = &id, file = PACKAGE_FILE),
                ));
            }
        }
        Ok(contents)
    }
}

/// The add-on `id` from its package's description `bytes`, named by its `name` and described by its
/// optional `description`; without one, by the places it offers. Its words are the ones of the
/// language in use, where the package brings them. `None` for one that is always installed.
pub fn describe(id: &str, bytes: &[u8]) -> io::Result<Option<AddonPackage>> {
    let invalid = |why: String| {
        let words = t!("payload.manifest", id, file = PACKAGE_FILE, why);
        io::Error::new(io::ErrorKind::InvalidData, words)
    };
    let package: Package =
        serde_json::from_slice(bytes).map_err(|error| invalid(error.to_string()))?;
    if package.id != id {
        return Err(invalid(format!("id {:?}", package.id)));
    }
    if package.contract != CONTRACT {
        return Err(invalid(format!("contract {}", package.contract)));
    }
    if !package.setup.is_storage() {
        return Ok(None);
    }
    let package = package.in_language(language().tag);
    let line = match package.description.trim() {
        "" => places_line(&package),
        line => line.to_owned(),
    };
    let Package { name, version, .. } = package;
    Ok(Some(AddonPackage { id: id.to_owned(), name, line, version, bytes: 0 }))
}

/// "Keeps copies of your clips on S3-compatible storage." from the places a package offers.
fn places_line(package: &Package) -> String {
    let own = package.setup.contributions.iter().filter(|own| own.place == At::Storage);
    let labels = own.map(|own| own.title.clone()).filter(|title| !title.is_empty());
    match labels.reduce(|first, second| t!("payload.and", first, second)) {
        Some(places) => t!("payload.keeps", places),
        None => t!("payload.adds", name = &package.name),
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::place::Contribution;
    use bsp_i18n::{LANGUAGES, set_language};

    use super::*;

    #[test]
    fn only_base_files_and_add_on_files_have_a_place() {
        assert_eq!(Place::of("Backspin.exe").unwrap(), Place::Base("Backspin.exe".into()));
        assert_eq!(
            Place::of("addons2/s3-storage/pictures/icon.png").unwrap(),
            Place::Addon { id: "s3-storage".into(), file: "pictures/icon.png".into() }
        );
        for bad in [
            "../evil.exe",
            "addons2/x/../../evil.exe",
            "addons2/Bad Id/addon.json",
            "addons/x/file",
            "addons2/x",
            "addons2",
            "C:/Windows/evil.exe",
            "a\\b.exe",
            "",
        ] {
            assert!(Place::of(bad).is_err(), "{bad} was accepted");
        }
    }

    /// The package `id` with `more` in its description.
    fn package(id: &str, more: &str) -> Vec<u8> {
        format!(r#"{{"id":"{id}","version":"0.1.0","contract":{CONTRACT},{more}}}"#).into_bytes()
    }

    /// The package's one contribution: a place that keeps clips, called `title`.
    fn place(title: &str) -> String {
        let place = Contribution::new("storage", At::Storage, title);
        format!(r#""contributions":[{}]"#, serde_json::to_string(&place).unwrap())
    }

    /// The share as it ships, with `more` in its description.
    fn share(more: &str) -> Vec<u8> {
        let nas = place("Network share");
        let words = r#""name":"Network share (NAS)","description":"Moves old clips to your NAS.""#;
        package("network-share", &format!("{words},{nas}{more}"))
    }

    #[test]
    fn an_add_on_is_described_by_its_description_or_else_by_its_targets() {
        let with = describe("network-share", &share("")).unwrap().unwrap();
        assert_eq!(with.line, "Moves old clips to your NAS.");
        let bucket = place("S3-compatible storage");
        let without = package("s3-storage", &format!(r#""name":"Private Cloud",{bucket}"#));
        let package = describe("s3-storage", &without).unwrap().unwrap();
        assert_eq!(package.name, "Private Cloud");
        assert_eq!(package.line, "Keeps copies of your clips on S3-compatible storage.");
    }

    #[test]
    fn an_add_on_is_described_in_the_language_in_use_where_its_manifest_brings_it() {
        let with = share(
            r#","translations":{"de":{"name":"Netzwerkfreigabe (NAS)",
            "description":"Verschiebt alte Clips auf dein NAS."}}"#,
        );
        let told = || {
            let package = describe("network-share", &with).unwrap().unwrap();
            (package.name, package.line)
        };
        let [english, german, ..] = &LANGUAGES;
        set_language(german);
        let translated = told();
        set_language(english);
        let of = |name: &str, line: &str| (name.to_owned(), line.to_owned());
        assert_eq!(translated, of("Netzwerkfreigabe (NAS)", "Verschiebt alte Clips auf dein NAS."));
        assert_eq!(told(), of("Network share (NAS)", "Moves old clips to your NAS."));
    }

    #[test]
    fn a_manifest_whose_id_is_not_its_folder_is_refused() {
        assert!(describe("network-share", &package("other", r#""name":"X""#)).is_err());
    }

    /// The user is asked about places for clips alone: a game or the collections are Backspin's
    /// own.
    #[test]
    fn an_add_on_that_keeps_no_clips_is_always_installed() {
        assert_eq!(describe("cs2", &package("cs2", r#""name":"Counter-Strike 2""#)).unwrap(), None);
    }
}
