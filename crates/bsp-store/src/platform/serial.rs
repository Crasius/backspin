//! Which volume a folder is on (`GetFileInformationByHandle`), so a drive swapped for another one
//! under the same letter is told from the one before (`crate::library::catalogue`, A look); and what
//! an open file is, whatever has its name by now (`crate::library::FileIdentity`).

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;

use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
    GetVolumeInformationByHandleW,
};

/// The file system gives a file a number it keeps for its life and no other file gets: one can be
/// opened by it (`FILE_SUPPORTS_OPEN_BY_FILE_ID`, winnt.h; NTFS and `ReFS` have it, FAT and exFAT do not).
const HAS_LASTING_NUMBERS: u32 = 0x0100_0000;

/// What Windows says of an open file.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FileFacts {
    /// The serial number of its volume.
    pub volume: u32,
    /// Its number there, where numbers last ([`HAS_LASTING_NUMBERS`]).
    pub number: Option<u64>,
    pub len: u64,
    /// When it was made and last written, in the ticks of Windows.
    pub created: u64,
    pub written: u64,
}

/// The serial number of the volume the folder `dir` is on, which formatting gave it. Fails when
/// the folder is not there.
pub(crate) fn volume_serial(dir: &Path) -> io::Result<u32> {
    Ok(information(&open_to_ask(dir)?)?.dwVolumeSerialNumber)
}

/// Opens the file or folder at `path` with no access rights: a question about it needs none, and so it
/// stands in nobody's way. The flag lets a folder be opened [docs: `CreateFileW`, Directories].
pub(crate) fn open_to_ask(path: &Path) -> io::Result<File> {
    OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path)
}

/// What Windows says of the open `file`.
pub(crate) fn file_facts(file: &File) -> io::Result<FileFacts> {
    let own = information(file)?;
    let whole = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    let ticks = |own: FILETIME| whole(own.dwHighDateTime, own.dwLowDateTime);
    let number = whole(own.nFileIndexHigh, own.nFileIndexLow);
    // A number that does not fit 64 bits is told as all ones [docs: `FILE_INTERNAL_INFORMATION`].
    let is_one = number != 0 && number != u64::MAX;
    Ok(FileFacts {
        volume: own.dwVolumeSerialNumber,
        number: (is_one && has_lasting_numbers(file)).then_some(number),
        len: whole(own.nFileSizeHigh, own.nFileSizeLow),
        created: ticks(own.ftCreationTime),
        written: ticks(own.ftLastWriteTime),
    })
}

/// Whether the file system of the open `file` gives lasting numbers; one that does not say so gives
/// none.
fn has_lasting_numbers(file: &File) -> bool {
    let mut flags = 0;
    let handle = HANDLE(file.as_raw_handle());
    // SAFETY: the handle is the open file's, alive for the call, which fills `flags`; what is not
    // asked for is left out.
    let said = unsafe {
        GetVolumeInformationByHandleW(handle, None, None, None, Some(&raw mut flags), None)
    };
    said.is_ok() && flags & HAS_LASTING_NUMBERS != 0
}

fn information(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut own = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is the open file's, alive for the call, which fills `own`.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &raw mut own) }
        .map_err(|error| super::to_io(&error))?;
    Ok(own)
}
