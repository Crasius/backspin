//! Puts a package into the user's add-ons, from the folder it lies in.
//!
//! - **It is judged before it takes its place.** [`bring`] puts it beside the others, on a thread of
//!   its own, and reads it there as everybody will read it. Only then [`place`] swaps it in, so the
//!   version that is there works on when the new one does not
//!   (`bsp_store::packages::arriving`). A link inside it is not followed. Every file is on the disk
//!   before that, so a PC that loses its power then has one whole version or the other.
//! - **The last word falls on the core's thread** ([`place`]), one package after the other, by what
//!   lies on the disk and what the user has switched at that moment: nothing can come between the
//!   word and the start of the add-on. The same is asked once before ([`judge`]), so an add-on at work
//!   is held up only for a package that takes its place.
//! - **Our ids are ours** (`bsp_store::packages::is_reserved`): what comes with Backspin changes with
//!   Backspin, and nobody else gets its settings and secrets.
//! - **What it wants beyond the one before is asked first** ([`Refused::WantsMore`]), whenever it
//!   is on once it is there. Whether it is on is what the user chose, also where the one before is
//!   damaged or gone; what it says of that itself does not count. A yes is to one package
//!   ([`Agreed`]), and another one at the same path is asked about again.
//! - **A developer builds right into its place.** The same is asked and refused of that; only the swap
//!   falls away, and what is refused then lies there and is not taken in.

use std::fs;
use std::io::{self, Read, Write as _};
use std::path::Path;

use backspin_contract::link::Agreed;
use backspin_contract::package::{Package, Permission, is_id};
use bsp_i18n::t;
use bsp_store::AppPaths;
use bsp_store::packages::arriving::Arriving;
use bsp_store::packages::files::{listed, sum};
use bsp_store::packages::{self, Choice, Found, PACKAGE_FILE, SHIPPED_FOLDER};

/// A package that can be used and has not taken its place yet.
#[derive(Debug)]
pub(crate) struct Arrived {
    found: Found,
    /// What a yes to it is about (`packages::files::sum`).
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

/// Why a package did not take its place.
#[derive(Debug)]
pub(crate) enum Refused {
    /// In words for the user.
    Because(String),
    /// It wants to do `more` than the one before, and nobody agreed to it.
    WantsMore { package: Box<Package>, sum: String, more: Vec<Permission> },
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self::Because(why)
    }
}

/// Gets the package at `from` ready to take its place, or says why it cannot, in words for the user.
/// It copies files, so it is work for a thread of its own.
pub(crate) fn bring(from: &Path, paths: &AppPaths) -> Result<Arrived, String> {
    // The picker may name the file inside.
    let from = if from.ends_with(PACKAGE_FILE) { from.parent().unwrap_or(from) } else { from };
    let Package { id, name, .. } =
        packages::described(from).ok_or_else(|| t!("install.none").to_owned())??;
    if !is_id(&id) {
        return Err(t!("install.no_id", id));
    }
    let failed = |error: io::Error| not_copied(&name, &error);
    // What is built in its place has the same bounds.
    let files = listed(from).map_err(failed)?;
    let to = paths.user_packages_dir().join(&id);
    let is_there =
        fs::canonicalize(&to).is_ok_and(|to| fs::canonicalize(from).is_ok_and(|own| own == to));
    let on_its_way = if is_there { None } else { Some(Arriving::new(paths).map_err(failed)?) };
    let new = on_its_way.as_ref().map_or(to, |own| own.folder().join(&id));
    for own in files.iter().filter(|_| !is_there) {
        let read = fs::File::open(from.join(own));
        read.and_then(|mut read| put(&new.join(own), &mut read)).map_err(failed)?;
    }
    let found = packages::read(&new, false).ok_or_else(|| t!("install.none").to_owned())?;
    if let Some(problem) = found.problem {
        return Err(problem);
    }
    let sum = sum(&new).map_err(failed)?;
    Ok(Arrived { found, sum, on_its_way })
}

/// Whether `arrived` may take its place now; else why not. `agreed` is the user's yes to what it wants
/// beyond the one `before`.
pub(crate) fn judge(
    arrived: &Arrived,
    before: Before<'_>,
    agreed: Option<&Agreed>,
    programs: &Path,
) -> Result<(), Refused> {
    let Arrived { found, sum, .. } = arrived;
    let Package { id, name, .. } = &found.package;
    if programs.join(SHIPPED_FOLDER).join(id).join(PACKAGE_FILE).exists() {
        return Err(t!("install.shipped", name = name.as_str()).into());
    }
    if packages::is_reserved(id) {
        return Err(t!("install.in_setup", name = name.as_str()).into());
    }
    let more = beyond(found, sum, before.package, agreed);
    if before.choice.is_on(found) && !more.is_empty() {
        let (package, sum) = (Box::new(found.package.clone()), sum.clone());
        return Err(Refused::WantsMore { package, sum, more });
    }
    Ok(())
}

/// Puts `arrived` in its place, when it may ([`judge`]), and gives the package of its add-on that counts
/// from now on.
pub(crate) fn place(
    arrived: &Arrived,
    before: Before<'_>,
    agreed: Option<&Agreed>,
    (paths, programs): (&AppPaths, &Path),
) -> Result<Found, Refused> {
    judge(arrived, before, agreed, programs)?;
    let Package { id, name, .. } = &arrived.found.package;
    let failed = |error: io::Error| not_copied(name, &error);
    if let Some(on_its_way) = &arrived.on_its_way {
        on_its_way.take_place(id).map_err(failed)?;
    }
    packages::one(paths, programs, id)
        .filter(|own| own.problem.is_none())
        .ok_or_else(|| failed(io::ErrorKind::NotFound.into()).into())
}

/// What the package `found` wants beyond the one `before` and what the user `agreed` to.
fn beyond(
    found: &Found,
    sum: &str,
    before: Option<&Package>,
    agreed: Option<&Agreed>,
) -> Vec<Permission> {
    let Package { id, version, .. } = &found.package;
    let is_to_it =
        |own: &&Agreed| (&own.addon, &own.version, own.sum.as_str()) == (id, version, sum);
    let mut may = before.map(wishes).unwrap_or_default();
    may.extend(agreed.filter(is_to_it).iter().flat_map(|yes| yes.permissions.clone()));
    let mut more = wishes(&found.package);
    more.retain(|own| !may.contains(own));
    more
}

/// All that `package` wants to do.
fn wishes(package: &Package) -> Vec<Permission> {
    package.setup.permissions.iter().map(|wish| wish.permission.clone()).collect()
}

/// `name` is the add-on's.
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

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
