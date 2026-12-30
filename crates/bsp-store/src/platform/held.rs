//! A file's name and its end, changed through the handle that has it open
//! (`SetFileInformationByHandle`): they happen to the very file that was opened, whatever lies at
//! its path by then (`crate::library::HeldFile`).

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::mem::offset_of;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Component, Path, Prefix};

use windows::Win32::Foundation::{
    ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_DO_NOT_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FILE_DISPOSITION_INFO_EX_FLAGS,
    FILE_INFO_BY_HANDLE_CLASS, FILE_RENAME_INFO, FileDispositionInfo, FileDispositionInfoEx,
    FileRenameInfo, SetFileInformationByHandle,
};

/// Gives the open `file` the name `to` on its own volume, and fails with `AlreadyExists` when
/// another file has it.
pub(crate) fn rename_held(file: &File, to: &Path) -> io::Result<()> {
    let name = verbatim(to)?;
    let length = u32::try_from(name.len() * size_of::<u16>());
    let length = length.map_err(|_| io::Error::from(io::ErrorKind::InvalidFilename))?;
    // `FILE_RENAME_INFO` in units of UTF-16. The zeros say that nothing is replaced and that the name
    // is a whole path.
    let mut own = vec![0_u16; offset_of!(FILE_RENAME_INFO, FileNameLength) / size_of::<u16>()];
    own.extend(length.to_ne_bytes().as_chunks::<2>().0.iter().copied().map(u16::from_ne_bytes));
    own.extend(name);
    own.push(0);
    // The structure's alignment.
    let own: Vec<u64> = own
        .chunks(4)
        .map(|units| units.iter().rev().fold(0, |all, unit| all << 16 | u64::from(*unit)))
        .collect();
    set(file, FileRenameInfo, own.as_ptr().cast(), size_of_val(own.as_slice()))
}

/// The name stands right behind its length, which is where [`rename_held`] writes it.
const _: () = assert!(
    offset_of!(FILE_RENAME_INFO, FileName)
        == offset_of!(FILE_RENAME_INFO, FileNameLength) + size_of::<u32>()
);

/// Marks the open `file` to go with its last handle, or takes the mark back. Where the file system
/// can, the name goes with this handle, whoever else has the file open; and a file that is only to
/// be read goes too, as `std::fs::remove_file` has it.
pub(crate) fn set_doomed(file: &File, is_doomed: bool) -> io::Result<()> {
    let flags = if is_doomed {
        FILE_DISPOSITION_FLAG_DELETE.0
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0
    } else {
        FILE_DISPOSITION_FLAG_DO_NOT_DELETE.0
    };
    let own = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_INFO_EX_FLAGS(flags) };
    let done = set(file, FileDispositionInfoEx, (&raw const own).cast(), size_of_val(&own));
    // A file system that does not know the call, such as FAT or a network share's
    // [docs: `FILE_DISPOSITION_INFO_EX`].
    let is_unknown = |error: &io::Error| {
        let code = error.raw_os_error().map(i32::cast_unsigned);
        [ERROR_NOT_SUPPORTED, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER]
            .iter()
            .any(|own| code == Some(own.0))
    };
    match done {
        Err(error) if is_unknown(&error) => {
            let own = FILE_DISPOSITION_INFO { DeleteFile: is_doomed };
            set(file, FileDispositionInfo, (&raw const own).cast(), size_of_val(&own))
        }
        done => done,
    }
}

/// Sets what `info`, `size` bytes of the kind `class`, says of the open `file`.
fn set(
    file: &File,
    class: FILE_INFO_BY_HANDLE_CLASS,
    info: *const c_void,
    size: usize,
) -> io::Result<()> {
    let size = u32::try_from(size).map_err(io::Error::other)?;
    // SAFETY: the handle is the open file's, alive for the call; every caller above hands `info` as a
    // live structure of its `class` with `size` bytes.
    unsafe { SetFileInformationByHandle(HANDLE(file.as_raw_handle()), class, info, size) }
        .map_err(|error| super::to_io(&error))
}

/// `path` whole and as Windows takes one longer than 260 characters [docs: Maximum Path Length
/// Limitation].
fn verbatim(path: &Path) -> io::Result<Vec<u16>> {
    let whole = std::path::absolute(path)?;
    let (head, skipped) = match whole.components().next() {
        Some(Component::Prefix(own)) => match own.kind() {
            Prefix::Disk(_) => (r"\\?\", 0),
            // `\\server\share` becomes `\\?\UNC\server\share`.
            Prefix::UNC(..) => (r"\\?\UNC\", 2),
            _ => ("", 0),
        },
        _ => ("", 0),
    };
    Ok(head.encode_utf16().chain(whole.as_os_str().encode_wide().skip(skipped)).collect())
}
