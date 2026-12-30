//! Which volume a folder is on (`GetFileInformationByHandle`), so a drive swapped for another one
//! under the same letter is told from the one before (`crate::library::catalogue`, A look); what an open
//! file is, whatever has its name by now (`crate::library::FileIdentity`); how the disk spells its name,
//! however it was opened, and a name's capitals as the file system has them (`LCMapStringEx`); which names
//! in a folder begin alike (`FindFirstFileExW`), so a clip's own files are found without a look at the names
//! of all the others.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, FILETIME, HANDLE, LPARAM,
};
use windows::Win32::Globalization::{LCMAP_UPPERCASE, LCMapStringEx};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_NAME_NORMALIZED,
    FIND_FIRST_EX_FLAGS, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
    FindNextFileW, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFileInformationByHandle,
    GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, VOLUME_NAME_NONE, WIN32_FIND_DATAW,
};
use windows::core::{PCWSTR, w};

/// The file system gives a file a number it keeps for its life and no other file gets: one can be
/// opened by it (`FILE_SUPPORTS_OPEN_BY_FILE_ID`, winnt.h; NTFS and `ReFS` have it, FAT and exFAT do not).
const HAS_LASTING_NUMBERS: u32 = 0x0100_0000;

/// What Windows says of an open file.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FileFacts {
    /// The serial number of its volume.
    pub volume: u32,
    /// Its number there, which lasts where [`has_lasting_numbers`] says so.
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
    Ok(FileFacts {
        volume: own.dwVolumeSerialNumber,
        // A number that does not fit 64 bits is told as all ones [docs: `FILE_INTERNAL_INFORMATION`].
        number: (number != 0 && number != u64::MAX).then_some(number),
        len: whole(own.nFileSizeHigh, own.nFileSizeLow),
        created: ticks(own.ftCreationTime),
        written: ticks(own.ftLastWriteTime),
    })
}

/// Whether the file system of the open `file` gives lasting numbers; one that does not say so gives
/// none.
pub(crate) fn has_lasting_numbers(file: &File) -> bool {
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

/// `text` in capitals by the rules of the file system, which `LCMapStringEx` goes by unless it is
/// asked for a language's [docs: `LCMAP_LINGUISTIC_CASING`].
pub(crate) fn upper(text: &str) -> String {
    let own: Vec<u16> = text.encode_utf16().collect();
    // Capitals of these rules are as long as the letters they are of.
    let mut capitals = vec![0_u16; own.len()];
    // SAFETY: both buffers are live slices with their lengths; the locale is the invariant one, an
    // empty name, and the other parameters are reserved or left out.
    let written = unsafe {
        LCMapStringEx(w!(""), LCMAP_UPPERCASE, &own, Some(&mut capitals), None, None, LPARAM(0))
    };
    let written = usize::try_from(written).unwrap_or(0);
    // None of a text that Windows does not take; its own letters tell it from others.
    capitals
        .get(..written)
        .filter(|own| !own.is_empty())
        .map_or_else(|| text.to_uppercase(), String::from_utf16_lossy)
}

/// The path of the open `file` on its volume, each part as the disk spells it; `None` where the file
/// system does not say.
pub(crate) fn spelled(file: &File) -> Option<PathBuf> {
    let handle = HANDLE(file.as_raw_handle());
    let flags = GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_NONE.0);
    let mut path = vec![0_u16; 512];
    for _ in 0..2 {
        // SAFETY: the handle is the open file's, alive for the call; the buffer is a live slice.
        let length = unsafe { GetFinalPathNameByHandleW(handle, &mut path, flags) };
        let length = usize::try_from(length).ok()?;
        // A buffer that is too short is told how long the path is with its end.
        if length < path.len() {
            let path = path.get(..length).filter(|own| !own.is_empty())?;
            return String::from_utf16(path).ok().map(PathBuf::from);
        }
        path.resize(length, 0);
    }
    None
}

/// A search, closed with this.
struct Search(HANDLE);

impl Drop for Search {
    fn drop(&mut self) {
        // SAFETY: the handle is this search's own and closed once.
        let _closed = unsafe { FindClose(self.0) };
    }
}

/// The names in the folder `dir` that begin with `start`, in any case; `start` holds no character that
/// Windows forbids in a name.
pub(crate) fn names_from(dir: &Path, start: &str) -> io::Result<Vec<OsString>> {
    let mut pattern = super::held::verbatim(&dir.join(format!("{start}*")))?;
    pattern.push(0);
    let mut found = WIN32_FIND_DATAW::default();
    // SAFETY: `pattern` ends in a zero and outlives the call; `found` is a live structure of the kind that
    // `FindExInfoBasic` fills; the filter is left out, as the plain search demands.
    let search = unsafe {
        FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            (&raw mut found).cast(),
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_FLAGS(0),
        )
    };
    let search = match search {
        Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(Vec::new()),
        search => Search(search.map_err(|error| super::to_io(&error))?),
    };
    let mut names = Vec::new();
    loop {
        let length = found.cFileName.iter().position(|unit| *unit == 0);
        let name = found.cFileName.get(..length.unwrap_or(found.cFileName.len()));
        names.push(OsString::from_wide(name.unwrap_or_default()));
        // SAFETY: the search is open, and `found` a live structure of the call's kind.
        match unsafe { FindNextFileW(search.0, &raw mut found) } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(names),
            Err(error) => return Err(super::to_io(&error)),
        }
    }
}
