//! The mark a file goes by (`crate::unfinished`), set through the handle that has it open
//! (`SetFileInformationByHandle`): it is on the very file that was opened, whatever lies at its path by
//! then.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle as _;

use windows_sys::Win32::Foundation::{
    ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_DO_NOT_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FILE_INFO_BY_HANDLE_CLASS,
    FileDispositionInfo, FileDispositionInfoEx, SetFileInformationByHandle,
};

/// Marks the open `file` to go with its last handle, or takes the mark back; it has to be open with
/// the right to delete it. Where the file system can, the name goes with this handle, whoever else has
/// the file open; and a file that is only to be read goes too, as `std::fs::remove_file` has it.
pub fn set_doomed(file: &File, is_doomed: bool) -> io::Result<()> {
    let flags = if is_doomed {
        FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE
    } else {
        FILE_DISPOSITION_FLAG_DO_NOT_DELETE
    };
    let own = FILE_DISPOSITION_INFO_EX { Flags: flags };
    let done = set(file, FileDispositionInfoEx, (&raw const own).cast(), size_of_val(&own));
    // A file system that does not know the call, such as FAT or a network share's
    // [docs: `FILE_DISPOSITION_INFO_EX`].
    let is_unknown = |error: &io::Error| {
        let code = error.raw_os_error().map(i32::cast_unsigned);
        [ERROR_NOT_SUPPORTED, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER]
            .iter()
            .any(|own| code == Some(*own))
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
    // SAFETY: the handle is the open file's, alive for the call; the caller above hands `info` as a
    // live structure of its `class` with `size` bytes.
    let is_set = unsafe { SetFileInformationByHandle(file.as_raw_handle(), class, info, size) };
    if is_set == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
