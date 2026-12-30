//! Puts a package into the user's add-ons: from a folder, or from one file of ours (`.bspaddon`).
//!
//! - **It is judged before it takes its place.** [`bring`] puts it beside the others, on a thread of
//!   its own, and reads it there as everybody will read it. Only then [`place`] swaps it in, so the
//!   version that is there works on when the new one does not
//!   (`bsp_store::packages::arriving`). A link inside it is not followed. Every file is on the disk
//!   before that, so a PC that loses its power then has one whole version or the other.
//! - **The last word falls on the core's thread** ([`place`]), one package after the other, by what
//!   lies on the disk and what the user has switched at that moment: nothing can come between the
//!   word and the start of the add-on.
//! - **A file of ours** is a zip with the package and its proof (`bsp_store::packages::proof`). The
//!   signature comes first: nothing of a file without one that counts is unpacked, and of one with it
//!   the files the proof names, none longer than it says.
//! - **Our ids are for what we signed**, and one of ours is taken only when it is newer than the
//!   version that works there: an old version with an old fault is no update, whoever offers it. The
//!   one way back is to the version that came with Backspin (`crate::core`).
//! - **What it wants beyond the one before is asked first** ([`Refused::WantsMore`]), whenever it
//!   is on once it is there: its permissions, and what Backspin itself opens for its games
//!   (`packages::opens`). Whether it is on is what the user chose, also where the one before is
//!   damaged or gone; what it says of that itself does not count. A yes is to one package
//!   ([`Agreed`]), and another one at the same path is asked about again.
//! - **A developer builds right into its place.** The same is asked and refused of that; only the swap
//!   falls away, and what is refused then lies there and is not taken in.

use std::fs;
use std::io::{self, Read, Write as _};
use std::path::Path;

use backspin_contract::link::Agreed;
use backspin_contract::package::{Opening, Package, Permission, is_id};
use bsp_i18n::t;
use bsp_store::AppPaths;
use bsp_store::packages::arriving::Arriving;
use bsp_store::packages::proof::{self, Keys, MOST_IN_ALL, MOST_PROOF, PROOF_FILE, SIGNATURE_FILE};
use bsp_store::packages::{self, Choice, Found, Lies, PACKAGE_FILE};
use zip::ZipArchive;

/// What a file with a package of ours ends in.
const PACKED: &str = "bspaddon";

/// A package that can be used and has not taken its place yet.
#[derive(Debug)]
pub(crate) struct Arrived {
    found: Found,
    /// What a yes to it is about (`packages::proof::sum`).
    sum: String,
    /// Where it lies meanwhile; none for one that was built right in its place.
    on_its_way: Option<Arriving>,
}

impl Arrived {
    pub(crate) fn id(&self) -> &str {
        &self.found.package.id
    }
}

/// What the core knows of the add-on before.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Before<'a> {
    pub(crate) choice: &'a Choice,
    /// The package that is there: what it may do needs no other yes. None that cannot be used, for
    /// it did nothing of what it asks for.
    pub(crate) package: Option<&'a Package>,
}

/// What a package wants beyond the one before.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct More {
    pub(crate) permissions: Vec<Permission>,
    /// What Backspin would open for its games.
    pub(crate) opens: Vec<Opening>,
}

impl More {
    /// All that `package` wants.
    fn all_of(package: &Package) -> Self {
        let permissions = package.setup.permissions.iter().map(|wish| wish.permission.clone());
        Self { permissions: permissions.collect(), opens: packages::opens(package) }
    }

    fn is_nothing(&self) -> bool {
        self.permissions.is_empty() && self.opens.is_empty()
    }
}

/// Why a package did not take its place.
#[derive(Debug)]
pub(crate) enum Refused {
    /// In words for the user.
    Because(String),
    /// It wants to do this too, and nobody agreed to it.
    WantsMore { package: Box<Package>, sum: String, more: More },
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self::Because(why)
    }
}

/// Gets the package at `from` ready to take its place, or says why it cannot, in words for the user.
/// It copies files, so it is work for a thread of its own.
pub(crate) fn bring(from: &Path, paths: &AppPaths) -> Result<Arrived, String> {
    let keys = Keys::of(paths);
    let file = from.file_stem().unwrap_or_default().to_string_lossy();
    let on_its_way = Arriving::new(paths).map_err(|error| not_copied(&file, &error))?;
    let is_packed = from.extension().is_some_and(|own| own.eq_ignore_ascii_case(PACKED));
    let unpacked = on_its_way.folder().join("unpacked~");
    let from = if is_packed {
        unpack((from, &file), &keys, &unpacked)?;
        &unpacked
    } else if from.ends_with(PACKAGE_FILE) {
        // The picker may name the file inside.
        from.parent().unwrap_or(from)
    } else {
        from
    };
    let Package { id, name, .. } =
        packages::described(from).ok_or_else(|| t!("install.none").to_owned())??;
    if !is_id(&id) {
        return Err(t!("install.no_id", id));
    }
    let failed = |error: io::Error| not_copied(&name, &error);
    let to = paths.user_packages_dir().join(&id);
    let is_there =
        fs::canonicalize(&to).is_ok_and(|to| fs::canonicalize(from).is_ok_and(|own| own == to));
    let new = if is_there { to } else { on_its_way.folder().join(&id) };
    if is_packed {
        fs::rename(&unpacked, &new).map_err(failed)?;
    } else {
        // What is built in its place has the same bounds.
        let files = proof::listed(from).map_err(failed)?;
        for own in files.iter().filter(|own| !own.is_link && !is_there) {
            let read = fs::File::open(from.join(&own.path));
            read.and_then(|mut read| put(&new.join(&own.path), &mut read)).map_err(failed)?;
        }
    }
    let found = packages::read(&new, Lies::WithUser(&keys));
    let found = found.ok_or_else(|| t!("install.none").to_owned())?;
    if let Some(problem) = found.problem {
        return Err(problem);
    }
    let sum = proof::sum(&new).map_err(failed)?;
    Ok(Arrived { found, sum, on_its_way: (!is_there).then_some(on_its_way) })
}

/// Puts `arrived` in its place and gives the package of its add-on that counts from now on. `agreed`
/// is the user's yes to what it wants beyond the one `before`.
pub(crate) fn place(
    arrived: Arrived,
    before: Before<'_>,
    agreed: Option<&Agreed>,
    (paths, programs): (&AppPaths, &Path),
) -> Result<Found, Refused> {
    let Arrived { found, sum, on_its_way } = arrived;
    let Package { id, name, version, .. } = &found.package;
    let there = packages::one(paths, programs, id).filter(|own| own.folder != found.folder);
    let is_ours = |own: &Found| own.is_ours && !found.is_ours;
    if packages::is_reserved(id) || there.as_ref().is_some_and(is_ours) {
        return Err(t!("install.shipped", name = name.as_str()).into());
    }
    let works = there.as_ref().filter(|own| own.is_ours && own.problem.is_none());
    if let Some(own) = works.filter(|own| !found.is_newer_than(&own.package.version)) {
        let there = own.package.version.as_str();
        let (name, version) = (name.as_str(), version.as_str());
        return Err(t!("install.not_newer", name, version, there).into());
    }
    let is_on = packages::with(paths, programs, found.clone())
        .is_some_and(|counts| before.choice.is_on(&counts));
    let more = beyond(&found, &sum, before.package, agreed);
    if is_on && !more.is_nothing() {
        return Err(Refused::WantsMore { package: Box::new(found.package), sum, more });
    }
    let failed = |error: io::Error| not_copied(name, &error);
    if let Some(on_its_way) = on_its_way {
        on_its_way.take_place(id).map_err(failed)?;
    }
    packages::one(paths, programs, id)
        .filter(|own| own.problem.is_none())
        .ok_or_else(|| failed(io::ErrorKind::NotFound.into()).into())
}

/// What the package `found` wants beyond the one `before` and what the user `agreed` to.
fn beyond(found: &Found, sum: &str, before: Option<&Package>, agreed: Option<&Agreed>) -> More {
    let Package { id, version, .. } = &found.package;
    let is_to_it =
        |own: &&Agreed| (&own.addon, &own.version, own.sum.as_str()) == (id, version, sum);
    let mut may = before.map(More::all_of).unwrap_or_default();
    if let Some(yes) = agreed.filter(is_to_it) {
        may.permissions.extend_from_slice(&yes.permissions);
        may.opens.extend_from_slice(&yes.opens);
    }
    let mut more = More::all_of(&found.package);
    more.permissions.retain(|own| !may.permissions.contains(own));
    more.opens.retain(|own| !may.opens.contains(own));
    more
}

/// `name` is the add-on's, or its file's.
fn not_copied(name: &str, error: &io::Error) -> String {
    tracing::error!("{name} was not installed: {error}");
    match error.kind() {
        io::ErrorKind::FileTooLarge => t!("install.too_large", name),
        io::ErrorKind::StorageFull => t!("install.no_room", name),
        io::ErrorKind::NotFound => t!("install.gone", name),
        _ => t!("install.not_copied", name),
    }
}

/// Writes a file of a package; it is on the disk when this is over.
fn put(to: &Path, from: &mut dyn Read) -> io::Result<()> {
    to.parent().map_or(Ok(()), fs::create_dir_all)?;
    let mut file = fs::File::create(to)?;
    io::copy(from, &mut file)?;
    file.flush()?;
    file.sync_all()
}

/// Unpacks the package of ours in `file`, which the user reads as `name`, into the new folder `to`
/// (module doc).
fn unpack((file, name): (&Path, &str), keys: &Keys, to: &Path) -> Result<(), String> {
    let failed = |error: io::Error| not_copied(name, &error);
    let damaged = |why: String| {
        tracing::warn!("{} is no whole package of ours: {why}", file.display());
        t!("install.not_ours").to_owned()
    };
    let source = fs::File::open(file).map_err(failed)?;
    if source.metadata().map_err(failed)?.len() > MOST_IN_ALL {
        return Err(failed(io::ErrorKind::FileTooLarge.into()));
    }
    let zip = ZipArchive::new(io::BufReader::new(source));
    let mut zip = zip.map_err(|error| damaged(error.to_string()))?;
    let mut read = |name: &str, most: u64| -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        let own = zip.by_name(name).map_err(|error| damaged(format!("`{name}`: {error}")))?;
        let length = own.take(most.saturating_add(1)).read_to_end(&mut bytes);
        match length.map(u64::try_from) {
            Ok(Ok(length)) if length <= most => Ok(bytes),
            Ok(_) => Err(damaged(format!("`{name}` is too long"))),
            Err(error) => Err(damaged(format!("`{name}`: {error}"))),
        }
    };
    let (proof, signature) = (read(PROOF_FILE, MOST_PROOF)?, read(SIGNATURE_FILE, MOST_PROOF)?);
    let signed = keys.proof(&proof, &signature).map_err(|why| why.text().to_owned())?;
    for (name, own) in &signed.files {
        let bytes = read(name, own.bytes)?;
        put(&to.join(name), &mut &bytes[..]).map_err(failed)?;
    }
    for (name, bytes) in [(PROOF_FILE, proof), (SIGNATURE_FILE, signature)] {
        put(&to.join(name), &mut &bytes[..]).map_err(failed)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
