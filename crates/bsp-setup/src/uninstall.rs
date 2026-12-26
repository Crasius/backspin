//! Uninstall: the programs stop, every file the setup placed is renamed out of the
//! install folder in one swap ([`crate::swap`]) and then deleted, the folder goes when nothing
//! else is left in it, and the Uninstall entry, the recorder's autostart value and the Start menu
//! shortcut go. The user's settings, library data and clips live in their data folders and the
//! clips folder (rule `desktop`), never here, and are not touched.
//!
//! Only names the setup knows are removed: the base's files, the setup's copy, the add-on
//! folders with a manifest, and what is left of an add-on the app uninstalled. A file someone put into the folder keeps it, and the folder, alive.
//!
//! The running setup is never the copy in the folder: a start of that copy hands over to a copy in
//! the temp folder first ([`crate::handover`]), so every file here can go.

use std::fs;
use std::io;
use std::path::Path;

use crate::host::Host;
use crate::install::addon_programs;
use crate::layout::{ADDONS_DIR, Places, SETUP_EXE};
use crate::plan;
use crate::programs;
use crate::registry;
use crate::swap::{self, Swap};

/// The base's files every version of the setup placed.
const KNOWN_BASE: &[&str] =
    &[bsp_model::exe::APP, bsp_model::exe::RECORDER, "THIRD-PARTY-NOTICES.txt"];
/// Removes the install in `dir`; `base` names the base's files of the running setup's payload.
pub fn run(dir: &Path, base: &[String], (host, places): (&dyn Host, &Places)) -> io::Result<()> {
    let dir = &std::path::absolute(dir)?;
    let installed = plan::installed_addons(dir)?;
    programs::stop(host, dir, &addon_programs(dir, &installed)?)?;
    let mut swap = Swap::begin(dir)?;
    // A file in use leaves the install whole; the entries go before the folder does, so whoever
    // waits for the folder to vanish finds them gone too.
    let removed = retire_all(&mut swap, base, &installed)
        .and_then(|()| registry::remove(host.registry(), places, dir))
        .and_then(|()| places.shortcut().map_or(Ok(()), |link| remove_file(&link)));
    if let Err(error) = removed {
        let _kept_in_setup_old = swap.roll_back();
        return Err(error);
    }
    swap.commit()?;
    bsp_store::addons::sweep(dir);
    remove_if_empty(&dir.join(ADDONS_DIR))?;
    remove_if_empty(dir)
}

/// Deletes `file`; a missing one is no error.
fn remove_file(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn retire_all(
    swap: &mut Swap,
    base: &[String],
    installed: &std::collections::BTreeSet<String>,
) -> io::Result<()> {
    let mut names: Vec<&str> = KNOWN_BASE.to_vec();
    names.extend(base.iter().map(String::as_str).filter(|name| !KNOWN_BASE.contains(name)));
    names.push(SETUP_EXE);
    for name in names {
        swap.retire(Path::new(name))?;
    }
    for id in installed {
        swap.retire(&Path::new(ADDONS_DIR).join(id))?;
    }
    Ok(())
}

/// Removes `dir` if it exists and holds nothing.
fn remove_if_empty(dir: &Path) -> io::Result<()> {
    let Ok(mut read) = fs::read_dir(dir) else { return Ok(()) };
    if read.next().is_none() { swap::remove_tree(dir) } else { Ok(()) }
}
