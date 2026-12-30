//! What files need here that the standard library has no call for: a gap that costs nothing
//! ([`set_sparse`]), a name that is taken only when it is free ([`move_to_free`]), and when a file was
//! changed last ([`changed`]).

use std::fs::{self, File};
use std::io;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandleEx, MOVE_FILE_FLAGS, MoveFileExW,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{FILE_SET_SPARSE_BUFFER, FSCTL_SET_SPARSE};
use windows::core::HSTRING;

/// Says whether a part of `file` nobody wrote takes no room and no time \\[docs: `FSCTL_SET_SPARSE`\\].
/// A drive that knows no such files fails.
pub(crate) fn set_sparse(file: &File, is_sparse: bool) -> io::Result<()> {
    let ask = FILE_SET_SPARSE_BUFFER { SetSparse: is_sparse };
    let len = u32::try_from(size_of_val(&ask)).unwrap_or(0);
    let mut returned = 0;
    // SAFETY: the handle is of a file that outlives the call; `ask` is a live local of the stated
    // length, which the call reads; no output is asked for, and `returned` is a live local.
    let set = unsafe {
        DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            FSCTL_SET_SPARSE,
            Some((&raw const ask).cast()),
            len,
            None,
            0,
            Some(&raw mut returned),
            None,
        )
    };
    set.map_err(|error| to_io(&error))
}

/// When the open `file` was written last, and when anything of it was changed last, its name and its
/// times included: a number each, which no program sets by the way.
pub(crate) fn changed(file: &File) -> io::Result<(i64, i64)> {
    let mut own = FILE_BASIC_INFO::default();
    let len = u32::try_from(size_of_val(&own)).unwrap_or(0);
    // SAFETY: the handle is of a file that outlives the call, which fills `own`, a live local of the
    // stated length and of the kind that is asked for.
    let asked = unsafe {
        let handle = HANDLE(file.as_raw_handle());
        GetFileInformationByHandleEx(handle, FileBasicInfo, (&raw mut own).cast(), len)
    };
    asked.map_err(|error| to_io(&error))?;
    Ok((own.LastWriteTime, own.ChangeTime))
}

/// Renames `from` to `to` in the same folder; a file that has the name already keeps it, and the call
/// fails with [`io::ErrorKind::AlreadyExists`].
pub(crate) fn move_to_free(from: &Path, to: &Path) -> io::Result<()> {
    let named = |path: &Path| -> io::Result<HSTRING> {
        let not_a_file = || io::Error::from(io::ErrorKind::InvalidInput);
        let (folder, name) = path.parent().zip(path.file_name()).ok_or_else(not_a_file)?;
        // The spelling that knows no longest path.
        Ok(HSTRING::from(fs::canonicalize(folder)?.join(name).as_os_str()))
    };
    let (from, to) = (named(from)?, named(to)?);
    // SAFETY: both are NUL-terminated wide strings that outlive the call, which only reads them.
    let moved = unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) };
    moved.map_err(|error| to_io(&error))
}

fn to_io(error: &windows::core::Error) -> io::Error {
    match windows::Win32::Foundation::WIN32_ERROR::from_error(error) {
        Some(code) => io::Error::from_raw_os_error(code.0.cast_signed()),
        None => io::Error::other(error.message()),
    }
}
