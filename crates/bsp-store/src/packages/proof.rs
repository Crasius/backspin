//! Our signature on a package (`super`): who has it is ours, wherever it lies.
//!
//! - **What is signed.** [`PROOF_FILE`] names the oldest Backspin that takes the package and every
//!   file of it with its length and SHA-256, `addon.json` with the id and the version among them.
//!   [`SIGNATURE_FILE`] is the Ed25519 signature over the bytes of that file.
//! - **What it gives.** A package whose proof holds is ours as those that came with Backspin are: it
//!   may have one of our ids, and take the place of the shipped add-on when it is newer
//!   (`super::find`). It brings no machine code all the same (`bsp_host`'s `runner::code`).
//! - **A proof that does not hold** makes a package nobody can use: a file that is another one, is
//!   missing or came to it, a link, a key that is not ours or counts no more. A package without
//!   [`PROOF_FILE`] is a stranger's.
//! - **Checked at every read**, by each program for itself: nothing on the disk can say that it was
//!   checked. The answer stands in memory while the proof and the length and time of every file are
//!   the same. Bound: one answer per folder of the user's add-ons. An update costs 2 ms the first
//!   time, and 1 ms with all its files found as they were (`measure`).
//! - **The shipped ones have none.** They lie beside the programs, and whoever changes something
//!   there can change Backspin itself. A program that runs as the user can do that too: against it
//!   nothing here helps.
//! - **Two keys** ([`Keys`]). The pipeline signs with the one; the other lies with the owner for the
//!   day the first is lost or stolen. Only the second can say that the first counts no more, so a
//!   thief of the first cannot take the second from us.

use std::collections::BTreeMap;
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

use super::{FNV, mixed};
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
/// The most files a package has, folders among them (ours).
pub const MOST_FILES: usize = 500;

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
        let files = listed(folder)?.into_iter().map(|own| {
            let bytes = bounded(&folder.join(&own.path), own.bytes)?;
            Ok((own.path, Signed::of(&bytes)))
        });
        let files = files.collect::<io::Result<_>>()?;
        Ok(serde_json::to_vec_pretty(&Self { signs: PACKAGE.to_owned(), backspin, files })?)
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

/// The keys whose signature counts on this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys(Vec<Key>);

/// What the reserve key said of the other one, on this PC for good
/// ([`AppPaths::called_back_file`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct CalledBack {
    /// In hex digits. A later Backspin with another daily key has nothing to do with it.
    keys: Vec<String>,
}

impl Keys {
    /// The keys of this Backspin without those that were called back.
    pub fn of(paths: &AppPaths) -> Self {
        let file = paths.called_back_file();
        let gone = json_file::read_json::<CalledBack>(&file).unwrap_or_else(|error| {
            tracing::warn!("the keys that count no more are not known: {error}");
            None
        });
        let gone = gone.unwrap_or_default().keys;
        let counts = |key: &Key| !gone.iter().any(|own| own.eq_ignore_ascii_case(&hex(key)));
        Self(daily().filter(counts).into_iter().chain(RESERVE).collect())
    }

    /// The proof in `bytes`, when `signature` over them is of one of these keys; else why not, for
    /// the log.
    pub fn proof(&self, bytes: &[u8], signature: &[u8]) -> Result<Proof, String> {
        let is_by = |key: &Key| UnparsedPublicKey::new(&ED25519, key).verify(bytes, signature);
        if !self.0.iter().any(|key| is_by(key).is_ok()) {
            return Err("no key of ours that counts signed it".to_owned());
        }
        let proof: Proof = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        let is_a_package = proof.signs == PACKAGE;
        is_a_package.then_some(proof).ok_or_else(|| "it signs something else".to_owned())
    }
}

fn daily() -> Option<Key> {
    #[cfg(any(test, feature = "test-support"))]
    let key = DAILY.or(Some(testing::PUBLISHED));
    #[cfg(not(any(test, feature = "test-support")))]
    let key = DAILY;
    key
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing into a text never fails.
        let _written = write!(text, "{byte:02x}");
        text
    })
}

/// The answers so far by the package's folder, each with what it was given for (module doc).
type Answers = BTreeMap<PathBuf, (u64, Result<Proof, String>)>;

/// Whether the proof of the package in `folder` holds with `keys`: `None` for one without a proof,
/// else what it says, or that it does not hold, in words for the user.
pub(super) fn of(folder: &Path, keys: &Keys) -> Option<Result<Proof, String>> {
    static KEPT: Mutex<Answers> = Mutex::new(Answers::new());
    let bytes = match bounded(&folder.join(PROOF_FILE), MOST_PROOF) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        read => read,
    };
    let read = bytes.and_then(|bytes| {
        let signature = bounded(&folder.join(SIGNATURE_FILE), MOST_PROOF)?;
        Ok((bytes, signature, listed(folder)?))
    });
    let (bytes, signature, files) = match read {
        Ok(read) => read,
        Err(error) => return Some(Err(refused(folder, &error.to_string()))),
    };
    let print = print(&[&bytes, &signature], &files, keys);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, answer)) = kept.get(folder).filter(|(own, _)| *own == print) {
        return Some(answer.clone());
    }
    let proof = keys.proof(&bytes, &signature);
    let proof = proof.and_then(|proof| holds(&proof, folder, &files).map(|()| proof));
    let answer = proof.map_err(|why| refused(folder, &why));
    kept.retain(|own, _| own.exists());
    kept.insert(folder.to_owned(), (print, answer.clone()));
    Some(answer)
}

fn refused(folder: &Path, why: &str) -> String {
    tracing::warn!("the proof in {} does not hold: {why}", folder.display());
    t!("package.changed").to_owned()
}

/// A file of the package, by its path with `/`.
struct Item {
    path: String,
    bytes: u64,
    /// When it was written, in nanoseconds since 1970.
    time: u128,
}

/// Every file of the package but the two of the proof, by their paths.
fn listed(folder: &Path) -> io::Result<Vec<Item>> {
    let (mut files, mut folders, mut left) = (Vec::new(), vec![String::new()], MOST_FILES);
    while let Some(inside) = folders.pop() {
        for item in fs::read_dir(folder.join(&inside))? {
            let item = item?;
            left = left.checked_sub(1).ok_or(io::ErrorKind::FileTooLarge)?;
            let name = item.file_name().into_string().map_err(|_| io::ErrorKind::InvalidData)?;
            let path = if inside.is_empty() { name } else { format!("{inside}/{name}") };
            let about = item.metadata()?;
            if about.is_dir() {
                folders.push(path);
            } else if !about.is_file() {
                return Err(io::Error::other(format!("`{path}` is a link")));
            } else if ![PROOF_FILE, SIGNATURE_FILE].contains(&path.as_str()) {
                let time = about.modified()?.duration_since(UNIX_EPOCH);
                let time = time.map_or(0, |own| own.as_nanos());
                files.push(Item { path, bytes: about.len(), time });
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// What tells one reading of a package from every other (module doc).
fn print(proof: &[&[u8]], files: &[Item], keys: &Keys) -> u64 {
    let sum = proof.iter().fold(FNV, |sum, own| mixed(sum, own));
    let sum = keys.0.iter().fold(sum, |sum, key| mixed(sum, key));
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
