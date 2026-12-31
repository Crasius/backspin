//! The proof of a package: our signature on what it holds.
//!
//! - **What is signed.** [`PROOF_FILE`] names the oldest Backspin that takes the package and every
//!   file of it with its length and SHA-256, `addon.json` with the id and the version among them.
//!   [`SIGNATURE_FILE`] is the Ed25519 signature over the bytes of that file.
//! - **The names in it** lead to one file each inside the package, on Windows too (`is_name`), and
//!   it holds no more than a package may ([`Room`]). Nothing else is signed, and what says something
//!   else was signed for a later Backspin.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

use backspin_contract::package::is_device_name;
use ring::digest::{SHA256, digest};
use semver::Version;
use serde::{Deserialize, Serialize};

use super::{Signable, bounded, hex};

/// What a file with a package and its proof ends in.
pub const PACKED: &str = "bspaddon";
pub const PROOF_FILE: &str = "proof.json";
pub const SIGNATURE_FILE: &str = "proof.sig";
/// The largest proof (ours): the names and hashes of [`MOST_FILES`] files.
pub const MOST_PROOF: u64 = 256 << 10;
/// The most files a package has beside its proof, and the most folders (ours).
pub const MOST_FILES: usize = 500;
/// The most bytes all of them hold (ours).
pub const MOST_IN_ALL: u64 = 64 << 20;

/// What the signature of a package is about, so nothing else we sign ever passes for one.
const PACKAGE: &str = "backspin add-on";

/// What our signature says of a package (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    signs: String,
    /// The oldest Backspin that takes it.
    pub backspin: Version,
    /// Every file beside the proof itself, by its path in the package with `/`.
    pub files: BTreeMap<String, Signed>,
}

impl Proof {
    /// The proof of the package that lies in `folder`, for every Backspin from `backspin` on, as it
    /// is signed.
    pub fn of(folder: &Path, backspin: Version) -> io::Result<Vec<u8>> {
        let files = signable(folder)?.into_iter().map(|own| {
            let bytes = bounded(&folder.join(&own.path), own.bytes)?;
            Ok((own.path, Signed::of(&bytes)))
        });
        let files = files.collect::<io::Result<_>>()?;
        let proof = Self { signs: PACKAGE.to_owned(), backspin, files };
        proof.is_sound().map_err(io::Error::other)?;
        Ok(serde_json::to_vec_pretty(&proof)?)
    }

    /// Whether `files` in `folder` are the ones it names, each as it was signed; else why not.
    pub fn holds(&self, folder: &Path, files: &[Item]) -> Result<(), String> {
        if let Some(added) = files.iter().find(|own| !self.files.contains_key(&own.path)) {
            return Err(format!("`{}` was not signed", added.path));
        }
        for (path, signed) in &self.files {
            let there = files.iter().find(|own| own.path == *path);
            if there.is_none_or(|own| own.bytes != signed.bytes) {
                return Err(format!("`{path}` is missing or has another length"));
            }
            let read = bounded(&folder.join(path), signed.bytes);
            if read.map(|bytes| Signed::of(&bytes)).ok().as_ref() != Some(signed) {
                return Err(format!("`{path}` is another file"));
            }
        }
        Ok(())
    }
}

impl Signable for Proof {
    /// Whether it names the files of one package (module doc).
    fn is_sound(&self) -> Result<(), String> {
        if self.signs != PACKAGE {
            return Err("it signs something else".to_owned());
        }
        let (mut names, mut room) = (BTreeSet::new(), Room::default());
        for (path, own) in &self.files {
            if !is_name(path) || is_of_the_proof(path) {
                return Err(format!("`{path}` is no name for a file of a package"));
            }
            if !names.insert(path.to_lowercase()) {
                return Err(format!("`{path}` is there twice"));
            }
            room.takes(own.bytes).map_err(|_full| "it is too large".to_owned())?;
        }
        Ok(())
    }
}

/// Whether `path`, with `/`, names one file inside a folder and nothing else on Windows, which drops
/// dots and spaces at the end of a name and opens a device for some.
pub(super) fn is_name(path: &str) -> bool {
    path.split('/').all(|part| {
        let stem = part.split('.').next().unwrap_or_default();
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(|c: char| c.is_control() || r#"\:*?"<>|"#.contains(c))
            && !is_device_name(stem.trim_end())
    })
}

fn is_of_the_proof(path: &str) -> bool {
    [PROOF_FILE, SIGNATURE_FILE].iter().any(|own| own.eq_ignore_ascii_case(path))
}

/// What a package may still hold, counted the same way wherever one is signed, checked or copied.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    files: usize,
    folders: usize,
    bytes: u64,
}

impl Default for Room {
    fn default() -> Self {
        Self { files: MOST_FILES, folders: MOST_FILES, bytes: MOST_IN_ALL }
    }
}

impl Room {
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

/// One file as it was signed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub bytes: u64,
    /// Its SHA-256 in hex digits.
    pub sha256: String,
}

impl Signed {
    pub fn of(bytes: &[u8]) -> Self {
        Self { bytes: bytes.len() as u64, sha256: hex(digest(&SHA256, bytes).as_ref()) }
    }
}

/// A file of a package.
#[derive(Clone, Debug)]
pub struct Item {
    /// Its path in the package, with `/`.
    pub path: String,
    pub bytes: u64,
    /// When it was written, in nanoseconds since 1970.
    pub time: u128,
    /// It leads elsewhere: nobody follows it.
    pub is_link: bool,
}

/// Everything in the package in `folder`, by the paths; an error when it holds more than one may
/// ([`Room`]).
pub fn listed(folder: &Path) -> io::Result<Vec<Item>> {
    let (mut files, mut folders, mut room) = (Vec::new(), vec![String::new()], Room::default());
    while let Some(inside) = folders.pop() {
        for item in fs::read_dir(folder.join(&inside))? {
            let item = item?;
            let name = item.file_name().into_string().map_err(|_| io::ErrorKind::InvalidData)?;
            let path = if inside.is_empty() { name } else { format!("{inside}/{name}") };
            let about = item.metadata()?;
            if about.is_dir() {
                room.takes_folder()?;
                folders.push(path);
                continue;
            }
            if !is_of_the_proof(&path) {
                room.takes(about.len())?;
            }
            let time = about.modified()?.duration_since(UNIX_EPOCH);
            let time = time.map_or(0, |own| own.as_nanos());
            files.push(Item { path, bytes: about.len(), time, is_link: !about.is_file() });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// The files of a package our signature is about: all but the two of the proof, and no link.
pub fn signable(folder: &Path) -> io::Result<Vec<Item>> {
    let mut files = listed(folder)?;
    files.retain(|own| !is_of_the_proof(&own.path));
    match files.iter().find(|own| own.is_link) {
        Some(link) => Err(io::Error::other(format!("`{}` is a link", link.path))),
        None => Ok(files),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::signature;
    use crate::{CalledBack, Keys, Refusal};

    /// A name leads to one file inside the package on Windows too, and only such names are signed.
    #[test]
    fn a_proof_names_files_inside_its_package_each_once_and_no_more_than_fit() {
        let keys = Keys::without(Some(&CalledBack::default()));
        let file = |bytes: u64| Signed { bytes, sha256: String::new() };
        let signed = |files: BTreeMap<String, Signed>| {
            let proof = Proof { signs: PACKAGE.to_owned(), backspin: Version::new(0, 0, 0), files };
            let bytes = serde_json::to_vec(&proof).unwrap();
            keys.proof(&bytes, &signature(&bytes)).map(|_| ())
        };
        let named = |names: &[&str]| {
            signed(names.iter().map(|name| ((*name).to_owned(), file(1))).collect())
        };
        let good = ["addon.json", "game/hud/en/a b.png", "locales/de.json", "a.b.c", "console.png"];
        assert_eq!(named(&good), Ok(()));
        let bad = [
            "",
            "/a",
            "a/",
            "a//b",
            ".",
            "..",
            "../a",
            "a/../b",
            "a/./b",
            "a\\b",
            "C:a",
            "a:b",
            "a.",
            "a ",
            "a./b",
            "a /b",
            "nul",
            "NUL.png",
            "pictures/Aux.png",
            "com1",
            "lpt9.txt",
            "con .png",
            "a?",
            "a*",
            "a<b",
            "a>b",
            "a|b",
            "a\"b",
            "a\nb",
            "proof.json",
            "PROOF.sig",
        ];
        for name in bad {
            assert_eq!(named(&[name]), Err(Refusal::Newer), "{name:?}");
        }
        assert_eq!(named(&["addon.wasm", "ADDON.wasm"]), Err(Refusal::Newer));

        let many = |count: usize, bytes: u64| {
            signed((0..count).map(|own| (own.to_string(), file(bytes))).collect())
        };
        assert_eq!(many(MOST_FILES, 1), Ok(()));
        assert_eq!(many(MOST_FILES + 1, 1), Err(Refusal::Newer));
        assert_eq!(many(2, MOST_IN_ALL / 2), Ok(()));
        assert_eq!(many(2, MOST_IN_ALL / 2 + 1), Err(Refusal::Newer));
        assert_eq!(many(2, u64::MAX), Err(Refusal::Newer));
    }
}
