//! Unpacks an add-on in one file, a zip with its package (`backspin pack`).
//!
//! **Anybody may have made it.** So nothing in it decides where a file lands ([`is_name`]) or how much
//! there is: what comes out is counted, whatever the zip says of its sizes ([`Room`]).

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, BufReader, Read as _};
use std::path::Path;

use bsp_i18n::t;
use bsp_store::packages::files::{Room, is_name};
use zip::ZipArchive;

use super::{not_copied, put};

/// Unpacks the package in `file` into the new folder `to`, or says why not, in words for the user.
pub(super) fn unpack(file: &Path, to: &Path) -> Result<(), String> {
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let failed = |error: io::Error| not_copied(&name, &error);
    let damaged = |why: String| {
        tracing::warn!("{} is no add-on in one file: {why}", file.display());
        t!("install.damaged", name = &*name)
    };
    let source = fs::File::open(file).map_err(failed)?;
    let (mut room, mut folders) = (Room::ALL, BTreeSet::new());
    if source.metadata().map_err(failed)?.len() > room.left() {
        return Err(failed(io::ErrorKind::FileTooLarge.into()));
    }
    let zip = ZipArchive::new(BufReader::new(source));
    let mut zip = zip.map_err(|error| damaged(error.to_string()))?;
    for at in 0..zip.len() {
        let own = zip.by_index(at).map_err(|error| damaged(error.to_string()))?;
        if own.is_dir() {
            continue;
        }
        let path = own.name().map_err(|error| damaged(error.to_string()))?.into_owned();
        if !is_name(&path) {
            return Err(damaged(format!("`{path}` is no name of a file in it")));
        }
        for folder in Path::new(&path).ancestors().skip(1) {
            if folders.insert(folder.to_owned()) {
                room.takes_folder().map_err(failed)?;
            }
        }
        let mut bytes = Vec::new();
        let read = own.take(room.left().saturating_add(1)).read_to_end(&mut bytes);
        read.map_err(|error| damaged(format!("`{path}`: {error}")))?;
        room.takes(bytes.len() as u64).map_err(failed)?;
        put(&to.join(path), &mut &bytes[..]).map_err(failed)?;
    }
    Ok(())
}
