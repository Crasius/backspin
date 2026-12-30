//! Our signature on a package (`super`): who has it is ours, wherever it lies.
//!
//! - **What is signed.** [`PROOF_FILE`] names the oldest Backspin that takes the package and every
//!   file of it with its length and SHA-256, `addon.json` with the id and the version among them.
//!   [`SIGNATURE_FILE`] is the Ed25519 signature over the bytes of that file.
//! - **What it gives.** A package whose proof holds is ours as those that came with Backspin are: it
//!   may have one of our ids, and take the place of the shipped add-on when it is newer
//!   (`super::find`). It brings no machine code all the same (`bsp_host`'s `runner::code`).
//! - **A proof that does not hold** makes a package nobody can use ([`Refusal`]): a file that is
//!   another one, is missing or came to it, a link, a key that is not ours or counts no more. A
//!   package without [`PROOF_FILE`] is a stranger's.
//! - **The names in it** lead to one file each inside the package, on Windows too ([`is_name`]), and
//!   it holds no more than a package may ([`Room`]). Nothing else is signed, and what says something
//!   else was signed for a later Backspin.
//! - **Checked at every read**, by each program for itself: nothing on the disk can say that it was
//!   checked. The answer stands in memory while the proof and the length and time of every file are
//!   the same. Bound: one answer per folder of the user's add-ons. An update costs 2 ms the first
//!   time, and 1 ms with all its files found as they were (`measure`). The description is read once:
//!   the bytes that were checked are the ones that are understood.
//! - **It is about the moment of that read.** Code, pictures and words are opened later, and a
//!   program that changes them in between runs as the user, as one that changes Backspin's own files
//!   does: against it nothing here helps.
//! - **The shipped ones have none.** They lie beside the programs, and whoever changes something
//!   there can change Backspin itself.
//! - **Two keys** ([`Keys`]). The pipeline signs with the one; the other lies with the owner for the
//!   day the first is lost or stolen. Only the second can say that the first counts no more, so a
//!   thief of the first cannot take the second from us. While nobody can read what it said, the
//!   first does not count.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use bsp_i18n::t;
use ring::digest::{SHA256, digest};
use ring::signature::{ED25519, UnparsedPublicKey};
use semver::Version;
use serde::{Deserialize, Serialize};

use super::{FNV, MOST_DESCRIPTION, PACKAGE_FILE, mixed};
use crate::paths::is_device_name;
use crate::{AppPaths, json_file};

#[cfg(test)]
#[path = "proof_measure.rs"]
mod measure;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
#[path = "proof_tests.rs"]
mod tests;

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

    /// Whether it names the files of one package (module doc); else why not.
    fn is_sound(&self) -> Result<(), String> {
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
fn is_name(path: &str) -> bool {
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

/// Why a proof does not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A file is not as it was signed.
    Damaged,
    /// No key this Backspin knows signed it.
    Unknown,
    /// The key that signed it counts no more.
    CalledBack,
    /// It says something this Backspin does not take.
    Newer,
}

impl Refusal {
    /// What the user reads, with what they can do.
    pub fn text(self) -> &'static str {
        match self {
            Self::Damaged => t!("package.changed"),
            Self::Unknown => t!("package.unknown"),
            Self::CalledBack => t!("package.called_back"),
            Self::Newer => t!("package.newer"),
        }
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
    fn of(bytes: &[u8]) -> Self {
        Self { bytes: bytes.len() as u64, sha256: hex(digest(&SHA256, bytes).as_ref()) }
    }
}

/// An Ed25519 public key: the last 32 bytes of what `openssl pkey -pubout -outform DER` writes.
type Key = [u8; 32];

/// The key the pipeline signs with; none until the owner has made it.
const DAILY: Option<Key> = None;
/// The key that lies with the owner; none until they have made it.
const RESERVE: Option<Key> = None;

/// The keys on this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    /// Their signature counts.
    count: Vec<Key>,
    called_back: Vec<Key>,
}

/// What the reserve key said of the other one, on this PC for good
/// ([`AppPaths::called_back_file`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct CalledBack {
    /// In hex digits. A later Backspin with another daily key has nothing to do with it.
    keys: Vec<String>,
}

impl Keys {
    /// The keys of this Backspin, by what is known of those that were called back (module doc).
    pub fn of(paths: &AppPaths) -> Self {
        let gone = json_file::read_json::<CalledBack>(&paths.called_back_file());
        if let Err(error) = &gone {
            tracing::error!("the daily key does not count, for what was called back: {error}");
        }
        let is_gone = |key: &Key| {
            gone.as_ref().map_or(true, |gone| {
                let mut gone = gone.iter().flat_map(|own| &own.keys);
                gone.any(|own| own.eq_ignore_ascii_case(&hex(key)))
            })
        };
        let (called_back, mut count): (Vec<Key>, Vec<Key>) = daily().partition(is_gone);
        count.extend(RESERVE);
        Self { count, called_back }
    }

    /// The proof in `bytes`, when `signature` over them is of a key that counts.
    pub fn proof(&self, bytes: &[u8], signature: &[u8]) -> Result<Proof, Refusal> {
        let is_by =
            |key: &Key| UnparsedPublicKey::new(&ED25519, key).verify(bytes, signature).is_ok();
        if !self.count.iter().any(is_by) {
            let is_gone = self.called_back.iter().any(is_by);
            return Err(if is_gone { Refusal::CalledBack } else { Refusal::Unknown });
        }
        let later = |why: String| {
            tracing::warn!("a package is signed for a later Backspin: {why}");
            Refusal::Newer
        };
        let proof: Proof =
            serde_json::from_slice(bytes).map_err(|error| later(error.to_string()))?;
        if proof.signs != PACKAGE {
            return Err(later("it signs something else".to_owned()));
        }
        proof.is_sound().map_err(later)?;
        Ok(proof)
    }
}

/// The key the pipeline signs with, and in a program for tests theirs too.
fn daily() -> impl Iterator<Item = Key> {
    #[cfg(any(test, feature = "test-support"))]
    let of_the_tests = Some(testing::PUBLISHED);
    #[cfg(not(any(test, feature = "test-support")))]
    let of_the_tests = None;
    DAILY.into_iter().chain(of_the_tests)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing into a text never fails.
        let _written = write!(text, "{byte:02x}");
        text
    })
}

/// The answers so far by the package's folder, each with what it was given for (module doc).
type Answers = BTreeMap<PathBuf, (u64, Result<Proof, Refusal>)>;

/// Whether the proof of the package in `folder` holds with `keys`: `None` for one without a proof.
/// `description` is what was read as its description.
pub(super) fn of(
    folder: &Path,
    keys: &Keys,
    description: Option<&[u8]>,
) -> Option<Result<Proof, Refusal>> {
    let bytes = match bounded(&folder.join(PROOF_FILE), MOST_PROOF) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        read => read,
    };
    let damaged = |why: String| {
        tracing::warn!("the proof in {} does not hold: {why}", folder.display());
        Refusal::Damaged
    };
    let read = bytes.and_then(|bytes| {
        let signature = bounded(&folder.join(SIGNATURE_FILE), MOST_PROOF)?;
        Ok((bytes, signature, signable(folder)?))
    });
    let (bytes, signature, files) = match read {
        Ok(read) => read,
        Err(error) => return Some(Err(damaged(error.to_string()))),
    };
    let proof = kept(folder, print(&[&bytes, &signature], &files, keys), || {
        let proof = keys.proof(&bytes, &signature)?;
        holds(&proof, folder, &files).map_err(damaged)?;
        Ok(proof)
    });
    Some(proof.and_then(|proof| {
        let signed = proof.files.get(PACKAGE_FILE);
        let is_it = signed.is_some() && signed == description.map(Signed::of).as_ref();
        is_it.then_some(proof).ok_or_else(|| damaged(format!("`{PACKAGE_FILE}` is another file")))
    }))
}

/// The answer for `folder` that was given for `print`, or the one `find_out` gives now. Nobody else
/// waits while it reads.
fn kept(
    folder: &Path,
    print: u64,
    find_out: impl FnOnce() -> Result<Proof, Refusal>,
) -> Result<Proof, Refusal> {
    static KEPT: Mutex<Answers> = Mutex::new(Answers::new());
    let all = || KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, answer)) = all().get(folder).filter(|(own, _)| *own == print) {
        return answer.clone();
    }
    let answer = find_out();
    let mut all = all();
    all.retain(|own, _| own.exists());
    all.insert(folder.to_owned(), (print, answer.clone()));
    answer
}

/// A file of a package.
#[derive(Clone, Debug)]
pub struct Item {
    /// Its path in the package, with `/`.
    pub path: String,
    bytes: u64,
    /// When it was written, in nanoseconds since 1970.
    time: u128,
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

/// The files of a package our signature is about: all but the two of the proof.
fn signable(folder: &Path) -> io::Result<Vec<Item>> {
    let mut files = listed(folder)?;
    files.retain(|own| !is_of_the_proof(&own.path));
    match files.iter().find(|own| own.is_link) {
        Some(link) => Err(io::Error::other(format!("`{}` is a link", link.path))),
        None => Ok(files),
    }
}

/// What a yes to the package in `folder` is about, and to no other: the SHA-256 of its proof, or of
/// its description where it has none.
pub fn sum(folder: &Path) -> io::Result<String> {
    let bytes = match bounded(&folder.join(PROOF_FILE), MOST_PROOF) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            bounded(&folder.join(PACKAGE_FILE), MOST_DESCRIPTION)?
        }
        read => read?,
    };
    Ok(Signed::of(&bytes).sha256)
}

/// What tells one reading of a package from every other (module doc).
fn print(proof: &[&[u8]], files: &[Item], keys: &Keys) -> u64 {
    let sum = proof.iter().fold(FNV, |sum, own| mixed(sum, own));
    let sum = keys.count.iter().fold(sum, |sum, key| mixed(sum, key));
    // A key between the two lists changes the reason.
    let sum = keys.called_back.iter().fold(mixed(sum, b"called back"), |sum, key| mixed(sum, key));
    files.iter().fold(sum, |sum, own| {
        let sum = mixed(mixed(sum, own.path.as_bytes()), &own.bytes.to_le_bytes());
        mixed(sum, &own.time.to_le_bytes())
    })
}

/// Whether `files` in `folder` are the ones `proof` names, each as it was signed; else why not.
fn holds(proof: &Proof, folder: &Path, files: &[Item]) -> Result<(), String> {
    if let Some(added) = files.iter().find(|own| !proof.files.contains_key(&own.path)) {
        return Err(format!("`{}` was not signed", added.path));
    }
    for (path, signed) in &proof.files {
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

/// The bytes of a file of at most `most`.
fn bounded(file: &Path, most: u64) -> io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let read = fs::File::open(file)?.take(most.saturating_add(1)).read_to_end(&mut bytes)?;
    if read as u64 > most { Err(io::ErrorKind::FileTooLarge.into()) } else { Ok(bytes) }
}
