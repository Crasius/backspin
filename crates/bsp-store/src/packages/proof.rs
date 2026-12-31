//! Our signature on a package (`super`): who has it is ours, wherever it lies. What is signed, and
//! by which keys, says the crate `bsp_signed`.
//!
//! - **What it gives.** A package whose proof holds is ours as those that came with Backspin are: it
//!   may have one of our ids, and take the place of the shipped add-on when it is newer
//!   (`super::find`). It brings no machine code all the same (`bsp_host`'s `runner::code`).
//! - **A proof that does not hold** makes a package nobody can use ([`Refusal`]): a file that is
//!   another one, is missing or came to it, a link, a key that is not ours or counts no more. A
//!   package without [`PROOF_FILE`] is a stranger's.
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
//! - **What was called back** is kept on this PC for good ([`AppPaths::called_back_file`]). While
//!   nobody can read that file, no package counts that the daily key signed.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use bsp_i18n::t;
use bsp_signed::{
    CalledBack, Item, Keys, MOST_PROOF, PROOF_FILE, Proof, Refusal, SIGNATURE_FILE, Signed,
    bounded, signable,
};

use super::{FNV, MOST_DESCRIPTION, PACKAGE_FILE, mixed};
use crate::{AppPaths, json_file};

#[cfg(test)]
#[path = "proof_measure.rs"]
mod measure;
#[cfg(test)]
#[path = "proof_tests.rs"]
mod tests;

/// The keys that count on this PC (module doc).
pub fn keys(paths: &AppPaths) -> Keys {
    let gone = json_file::read_json::<CalledBack>(&paths.called_back_file());
    if let Err(error) = &gone {
        tracing::error!("the daily key does not count, for what was called back: {error}");
    }
    Keys::without(gone.map(Option::unwrap_or_default).ok().as_ref())
}

/// Keeps for good that the keys in `gone` count no more; whether that is news here. Only what the
/// reserve key signed says so (`bsp_signed::List`), so it is written over a file nobody can read.
pub fn call_back(paths: &AppPaths, gone: &CalledBack) -> io::Result<bool> {
    if gone.is_empty() {
        return Ok(false);
    }
    let file = paths.called_back_file();
    let before = json_file::read_json::<CalledBack>(&file).ok().flatten();
    let mut all = before.clone().unwrap_or_default();
    let is_new = |own: &&String| !all.keys.contains(own);
    let new: Vec<String> = gone.keys.iter().filter(is_new).cloned().collect();
    all.keys.extend(new);
    if before.as_ref() == Some(&all) {
        return Ok(false);
    }
    json_file::save_json(&file, &all).map(|()| true)
}

/// Why a proof does not hold, for the user, with what they can do.
pub fn why(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Damaged => t!("package.changed"),
        Refusal::Unknown => t!("package.unknown"),
        Refusal::CalledBack => t!("package.called_back"),
        Refusal::Newer => t!("package.newer"),
    }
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
        proof.holds(folder, &files).map_err(damaged)?;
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
    let sum = keys.print().fold(sum, mixed);
    files.iter().fold(sum, |sum, own| {
        let sum = mixed(mixed(sum, own.path.as_bytes()), &own.bytes.to_le_bytes());
        mixed(sum, &own.time.to_le_bytes())
    })
}
