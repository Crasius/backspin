//! An install and an update are one operation: the programs of the folder stop
//! ([`crate::programs`]), the new files are unpacked into the staging folder, the swap renames
//! them in ([`crate::swap`]) and what they replace out, and only then do the registry entry and the shortcut follow. A
//! failure before the swap's end leaves the folder as it was; the recorder starts again in every
//! case if it ran.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use bsp_store::packages::SHIPPED_FOLDER;

use crate::host::Host;
use crate::layout::{OLD_ADDONS_DIR, Places, SETUP_EXE};
use crate::payload::{Contents, Payload, Place};
use crate::plan;
use crate::programs;
use crate::registry;
use crate::swap::{self, Swap};

/// The one add-on that not every setup carries (`docs/release.md`, Without and with Backspin Cloud).
const NOT_IN_EVERY_SETUP: &str = "backspin-cloud";

/// What an operation is doing, for the progress view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    /// Closing the running programs.
    Stopping,
    /// Unpacking: the fraction of the bytes done.
    Copying(f32),
    /// Moving the files into place and writing the entries.
    Finishing,
}

/// Installs Backspin from `payload` (whose `contents` were read) into `dir`, or updates it there.
pub fn run(
    payload: &Payload,
    contents: &Contents,
    dir: &Path,
    (host, places): (&dyn Host, &Places),
    progress: &mut dyn FnMut(Progress),
) -> io::Result<()> {
    // The entry, the shortcut and the next run read the folder back: always a full path.
    let dir = &std::path::absolute(dir)?;
    plan::check_folder(dir).map_err(|refusal| io::Error::other(refusal.to_string()))?;
    let old = plan::old_addons(dir)?;
    fs::create_dir_all(dir)?;
    progress(Progress::Stopping);
    let stopped = programs::stop(host, dir, &programs_in(dir, &old)?)?;
    let swapped = place(payload, contents, (dir, &old), progress);
    let restarted = programs::restart(host, dir, stopped);
    swapped?;
    let bytes = folder_bytes(dir)?;
    let version = env!("CARGO_PKG_VERSION");
    registry::write_entry(host.registry(), places, &registry::entry(dir, version, bytes))?;
    if let Some(link) = places.shortcut() {
        host.write_shortcut(&link, &dir.join(bsp_model::exe::APP))?;
    }
    restarted
}

/// Unpacks and swaps in everything, and takes the `old` add-ons out.
fn place(
    payload: &Payload,
    contents: &Contents,
    (dir, old): (&Path, &[PathBuf]),
    progress: &mut dyn FnMut(Progress),
) -> io::Result<()> {
    let mut swap = Swap::begin(dir)?;
    let result = stage(payload, contents, swap.staging(), progress)
        .and_then(|()| keep_installed(contents, dir, swap.staging()))
        .and_then(|()| swap_in(&mut swap, contents, old));
    progress(Progress::Finishing);
    match result {
        Ok(()) => {
            // The install is complete; a retired file that cannot be deleted yet is removed by
            // the next run (`Swap::begin`), so its failure is not the install's.
            let _leftover_removed_next_run = swap.commit();
            swap::remove_if_empty(&dir.join(OLD_ADDONS_DIR))
        }
        Err(error) => {
            let _kept_in_setup_old = swap.roll_back();
            Err(error)
        }
    }
}

/// Unpacks everything into `staging`, and copies the setup itself there (it never runs from the
/// install folder, `crate::handover`).
fn stage(
    payload: &Payload,
    contents: &Contents,
    staging: &Path,
    progress: &mut dyn FnMut(Progress),
) -> io::Result<()> {
    let mut done = 0_u64;
    let mut entries = payload.entries()?;
    while let Some(header) = entries.next_file()? {
        let target = staging.join(Place::of(&header.path)?.relative());
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = BufWriter::new(File::create(&target)?);
        done += entries.copy_body(&mut out)?;
        out.flush()?;
        #[expect(clippy::cast_precision_loss, reason = "a progress fraction")]
        let fraction = if contents.bytes == 0 { 1.0 } else { done as f32 / contents.bytes as f32 };
        progress(Progress::Copying(fraction.min(1.0)));
    }
    entries.finish()?;
    fs::copy(payload.file(), staging.join(SETUP_EXE))?;
    Ok(())
}

/// Stages the installed Backspin Cloud where `contents` lacks it: the clips of whoever uses it lie
/// there, and only the setup that carries it can update it.
fn keep_installed(contents: &Contents, dir: &Path, staging: &Path) -> io::Result<()> {
    let own = Path::new(SHIPPED_FOLDER).join(NOT_IN_EVERY_SETUP);
    if contents.addons.contains(NOT_IN_EVERY_SETUP) || !dir.join(&own).is_dir() {
        return Ok(());
    }
    copy_tree(&dir.join(&own), &staging.join(&own))
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Renames the staged items in, and what they replace and the `old` add-ons out. The add-ons go
/// as one folder, so none that this version lacks stays behind.
fn swap_in(swap: &mut Swap, contents: &Contents, old: &[PathBuf]) -> io::Result<()> {
    let mut items: Vec<&str> = contents.base.iter().map(String::as_str).collect();
    items.push(SETUP_EXE);
    for item in items {
        swap.retire(Path::new(item))?;
        swap.bring_in(Path::new(item))?;
    }
    swap.retire(Path::new(SHIPPED_FOLDER))?;
    if swap.staging().join(SHIPPED_FOLDER).is_dir() {
        swap.bring_in(Path::new(SHIPPED_FOLDER))?;
    }
    for folder in old {
        swap.retire(folder)?;
    }
    Ok(())
}

/// The programs in the `folders` of `dir`: every `.exe` in them.
pub fn programs_in(dir: &Path, folders: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    let mut programs = Vec::new();
    for folder in folders {
        for entry in fs::read_dir(dir.join(folder))? {
            let path = entry?.path();
            if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("exe")) {
                programs.push(path);
            }
        }
    }
    Ok(programs)
}

/// The bytes of every file under `dir`, for the entry's estimated size.
fn folder_bytes(dir: &Path) -> io::Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        total += if kind.is_dir() { folder_bytes(&entry.path())? } else { entry.metadata()?.len() };
    }
    Ok(total)
}
