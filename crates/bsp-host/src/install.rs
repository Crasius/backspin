//! Puts a package into the user's add-ons ([`install`]): from a folder, or from one file of ours
//! (`.bspaddon`).
//!
//! - **It is judged before it takes its place.** It is put beside the others, read there as everybody
//!   will read it, and only then swapped in, so the version that is there works on when the new one
//!   does not. A link inside it is not followed. A PC that goes down between the two moves of the swap
//!   has the version before back with the next start of the host ([`put_back`]).
//! - **A file of ours** is a zip with the package and its proof (`bsp_store::packages::proof`). The
//!   signature comes first: nothing of a file without one that counts is unpacked, and of one with it
//!   the files the proof names, none longer than it says.
//! - **Our ids are for what we signed**, and one of ours is taken only when it is newer than the
//!   version that is there: an old version with an old fault is no update, whoever offers it. The one
//!   way back is to the version that came with Backspin (`crate::core`).
//! - **What it wants to do beyond the one before is asked first** while that one is on
//!   ([`Refused::WantsMore`]). Nothing is changed until the user said yes.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use backspin_contract::package::{Package, Permission, is_id};
use bsp_i18n::t;
use bsp_store::AppPaths;
use bsp_store::packages::proof::{Keys, MOST_FILES, MOST_PROOF, PROOF_FILE, SIGNATURE_FILE};
use bsp_store::packages::{self, Found, Lies, PACKAGE_FILE};
use zip::ZipArchive;

/// What a file with a package of ours ends in.
const PACKED: &str = "bspaddon";
/// What the version before is called while the new one is swapped in.
const BEFORE: &str = "before~";
/// The most bytes a package holds, and the largest file with one (ours).
const MOST_IN_ALL: u64 = 64 << 20;

/// What the core knows of an add-on that is there, for work beside its thread.
pub(crate) struct There {
    /// The version of one of ours.
    pub(crate) ours: Option<String>,
    /// What it may do, while it is on.
    pub(crate) may: Option<Vec<Permission>>,
}

/// Why a package did not take its place.
#[derive(Debug)]
pub(crate) enum Refused {
    /// In words for the user.
    Because(String),
    /// It wants to do this too, and nobody agreed to it.
    WantsMore(Box<Package>, Vec<Permission>),
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self::Because(why)
    }
}

/// Puts the package at `from` into the user's add-ons, beside those that are `there`; the user
/// `agreed` to these permissions. It copies files, so it is work for a thread of its own.
pub(crate) fn install(
    from: &Path,
    agreed: &[Permission],
    there: &HashMap<String, There>,
    paths: &AppPaths,
) -> Result<Found, Refused> {
    // One after another: two of the same id would meet on their way.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let keys = Keys::of(paths);
    let file = from.file_stem().unwrap_or_default().to_string_lossy();
    let on_its_way = OnItsWay::new(paths).map_err(|error| not_copied(&file, &error))?;
    let is_packed = from.extension().is_some_and(|own| own.eq_ignore_ascii_case(PACKED));
    let unpacked = on_its_way.0.join("unpacked~");
    let from = if is_packed {
        unpack((from, &file), &keys, &unpacked)?;
        &unpacked
    } else if from.ends_with(PACKAGE_FILE) {
        // The picker may name the file inside.
        from.parent().unwrap_or(from)
    } else {
        from
    };
    let package = packages::described(from).ok_or_else(|| t!("install.none").to_owned())??;
    let id = package.id;
    if !is_id(&id) {
        return Err(t!("install.no_id").to_owned().into());
    }
    let to = paths.user_packages_dir().join(&id);
    let judged = |folder: &Path| {
        let found = packages::read(folder, Lies::WithUser(&keys));
        let found = found.ok_or_else(|| t!("install.none").to_owned())?;
        found.problem.clone().map_or(Ok(found), |problem| Err(Refused::Because(problem)))
    };
    let failed = |error: io::Error| not_copied(&package.name, &error);
    let mut room = Room { files: MOST_FILES, bytes: MOST_IN_ALL };
    // A developer builds right into its place; what is in it has the same bounds.
    let is_there =
        fs::canonicalize(&to).is_ok_and(|to| fs::canonicalize(from).is_ok_and(|own| own == to));
    if is_there {
        walk(from, None, &mut room).map_err(failed)?;
        return judged(&to);
    }
    let new = on_its_way.0.join(&id);
    if is_packed {
        fs::rename(&unpacked, &new).map_err(failed)?;
    } else {
        walk(from, Some(&new), &mut room).map_err(failed)?;
    }
    let found = judged(&new)?;
    let before = there.get(&id);
    // Of two that were asked for at once the core knew neither: what lies there now counts too.
    let placed = packages::read(&to, Lies::WithUser(&keys));
    let placed = placed.filter(|own| own.is_ours && own.problem.is_none());
    let placed = placed.map(|own| own.package.version);
    let mut ours = before.and_then(|own| own.ours.as_ref()).into_iter().chain(&placed).peekable();
    if packages::is_reserved(&id) || (ours.peek().is_some() && !found.is_ours) {
        return Err(t!("install.shipped", name = package.name.as_str()).into());
    }
    if let Some(ours) = ours.find(|version| !found.is_newer_than(version)) {
        let (name, version) = (package.name.as_str(), found.package.version.as_str());
        return Err(t!("install.not_newer", name, version, there = ours.as_str()).into());
    }
    let more = beyond(&found.package, before.and_then(|own| own.may.as_deref()), agreed);
    if !more.is_empty() {
        return Err(Refused::WantsMore(Box::new(found.package), more));
    }
    swap(&new, &to, &on_its_way.0.join(BEFORE)).map_err(failed)?;
    Ok(Found { folder: to, ..found })
}

/// What `package` wants to do beyond what the version that is on may, without a yes.
fn beyond(package: &Package, may: Option<&[Permission]>, agreed: &[Permission]) -> Vec<Permission> {
    let Some(may) = may else { return Vec::new() };
    let wishes = package.setup.permissions.iter().map(|wish| &wish.permission);
    wishes.filter(|own| !may.contains(own) && !agreed.contains(own)).cloned().collect()
}

/// `name` is the add-on's, or its file's.
fn not_copied(name: &str, error: &io::Error) -> Refused {
    tracing::error!("{name} was not installed: {error}");
    Refused::Because(match error.kind() {
        io::ErrorKind::FileTooLarge => t!("install.too_large", name),
        _ => t!("install.not_copied", name),
    })
}

/// Unpacks the package of ours in `file`, which the user reads as `name`, into the new folder `to`
/// (module doc).
fn unpack((file, name): (&Path, &str), keys: &Keys, to: &Path) -> Result<(), Refused> {
    let failed = |error: io::Error| not_copied(name, &error);
    let not_ours = |why: String| {
        tracing::warn!("{} is no package of ours: {why}", file.display());
        Refused::Because(t!("install.not_ours").to_owned())
    };
    let source = fs::File::open(file).map_err(failed)?;
    if source.metadata().map_err(failed)?.len() > MOST_IN_ALL {
        return Err(failed(io::ErrorKind::FileTooLarge.into()));
    }
    let zip = ZipArchive::new(io::BufReader::new(source));
    let mut zip = zip.map_err(|error| not_ours(error.to_string()))?;
    let mut read = |name: &str, most: u64| -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let own = zip.by_name(name).map_err(io::Error::other)?;
        let length = own.take(most.saturating_add(1)).read_to_end(&mut bytes)?;
        let is_too_long = u64::try_from(length).is_ok_and(|length| length > most);
        if is_too_long { Err(io::ErrorKind::FileTooLarge.into()) } else { Ok(bytes) }
    };
    let mut part = |name: &str| read(name, MOST_PROOF).map_err(|error| not_ours(error.to_string()));
    let (proof, signature) = (part(PROOF_FILE)?, part(SIGNATURE_FILE)?);
    let signed = keys.proof(&proof, &signature).map_err(not_ours)?;
    let bytes = signed.files.values().map(|own| own.bytes);
    if signed.files.len() > MOST_FILES || bytes.fold(0, u64::saturating_add) > MOST_IN_ALL {
        return Err(failed(io::ErrorKind::FileTooLarge.into()));
    }
    let put = |name: &str, bytes: &[u8]| -> io::Result<()> {
        let file = to.join(name);
        file.parent().map_or(Ok(()), fs::create_dir_all)?;
        fs::write(file, bytes)
    };
    for (name, own) in &signed.files {
        let is_below =
            Path::new(name).components().all(|part| matches!(part, Component::Normal(_)));
        if !is_below || name.contains([':', '\\']) {
            return Err(not_ours(format!("`{name}` leads out of it")));
        }
        let bytes =
            read(name, own.bytes).map_err(|error| not_ours(format!("`{name}`: {error}")))?;
        put(name, &bytes).map_err(failed)?;
    }
    put(PROOF_FILE, &proof).and_then(|()| put(SIGNATURE_FILE, &signature)).map_err(failed)
}

/// The folder of a package that is not judged yet, beside the user's add-ons so that a move is
/// enough. What is in it goes with this.
struct OnItsWay(PathBuf);

impl OnItsWay {
    fn new(paths: &AppPaths) -> io::Result<Self> {
        let folder = put_back(paths)?;
        fs::create_dir_all(paths.user_packages_dir())?;
        fs::create_dir_all(&folder)?;
        Ok(Self(folder))
    }
}

impl Drop for OnItsWay {
    fn drop(&mut self) {
        if let Err(error) = remove(&self.0) {
            tracing::warn!("what was left of an installation stays: {error}");
        }
    }
}

/// Ends what an installation left behind when the PC or the host went down in it: a version that was
/// moved away and has no other in its place comes back, everything else goes. Gives the folder all of
/// it was in.
pub(crate) fn put_back(paths: &AppPaths) -> io::Result<PathBuf> {
    let folder = paths.user_packages_dir().with_extension("new");
    let before = folder.join(BEFORE);
    if let Some(Ok(package)) = packages::described(&before)
        && is_id(&package.id)
    {
        let to = paths.user_packages_dir().join(&package.id);
        if !to.exists() {
            fs::rename(&before, to)?;
            tracing::warn!("{} is back from an installation that did not end", package.id);
        }
    }
    remove(&folder)?;
    Ok(folder)
}

/// Puts the folder `new` in the place of `to`, which goes to `before`, or leaves `to` as it is.
fn swap(new: &Path, to: &Path, before: &Path) -> io::Result<()> {
    let had_one = to.exists();
    if had_one {
        fs::rename(to, before)?;
    }
    fs::rename(new, to).inspect_err(|_| {
        if had_one && let Err(error) = fs::rename(before, to) {
            tracing::error!("the version before did not come back: {error}");
        }
    })?;
    // Nobody finds it any more, also when Windows still holds a file of it ([`put_back`]).
    match packages::uninstall(before) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            tracing::warn!("the version before stays until the next start: {error}");
        }
        _ => {}
    }
    Ok(())
}

fn remove(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// What a package may still hold.
struct Room {
    files: usize,
    bytes: u64,
}

/// Goes through all of a package while there is room for it, and copies it to `to`, if anywhere.
fn walk(from: &Path, to: Option<&Path>, room: &mut Room) -> io::Result<()> {
    let full = || io::Error::from(io::ErrorKind::FileTooLarge);
    to.map_or(Ok(()), fs::create_dir_all)?;
    for item in fs::read_dir(from)? {
        let item = item?;
        room.files = room.files.checked_sub(1).ok_or_else(full)?;
        let (kind, to) = (item.file_type()?, to.map(|to| to.join(item.file_name())));
        if kind.is_dir() {
            walk(&item.path(), to.as_deref(), room)?;
        } else if kind.is_file() {
            room.bytes = room.bytes.checked_sub(item.metadata()?.len()).ok_or_else(full)?;
            to.map_or(Ok(0), |to| fs::copy(item.path(), to))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
