//! Which volume a folder is on (`GetFileInformationByHandle`), so a drive swapped for another one
//! under the same letter is told from the one before (`crate::library::catalogue`, A look); and which
//! file an open one is, whatever has its name by now.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
};

/// The serial number of the volume the folder `dir` is on, which formatting gave it. Fails when
/// the folder is not there.
pub(crate) fn volume_serial(dir: &Path) -> io::Result<u32> {
    // No access rights: the question needs none, and it stands in nobody's way. The flag lets a
    // folder be opened [docs: `CreateFileW`, Directories].
    let folder =
        OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(dir)?;
    Ok(information(&folder)?.dwVolumeSerialNumber)
}

/// What tells the open `file` from every other: its volume and its index there, which is no other
/// file's while this one is open [docs: `BY_HANDLE_FILE_INFORMATION`].
pub(crate) fn file_id(file: &File) -> io::Result<(u32, u64)> {
    let own = information(file)?;
    let index = u64::from(own.nFileIndexHigh) << 32 | u64::from(own.nFileIndexLow);
    Ok((own.dwVolumeSerialNumber, index))
}

fn information(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut own = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is the open file's, alive for the call, which fills `own`.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &raw mut own) }
        .map_err(|error| super::to_io(&error))?;
    Ok(own)
}
