//! Process images for the game watcher (rule `anticheat`, AC-02).
//!
//! - **The image path without a handle.** `NtQuerySystemInformation` with
//!   `SystemProcessIdInformation` (class 88) reads the image name of one pid from the kernel's
//!   process table: it opens no process, so a game's anti-cheat sees no handle to it
//!   (`tools/ac-proof` counts the handles). The struct is `{ HANDLE ProcessId; UNICODE_STRING
//!   ImageName }` with our buffer in the string; the name comes as an NT path
//!   (`\Device\HarddiskVolume3\...`), which [`dos_path`] turns into a drive path through the DOS
//!   device names (`QueryDosDeviceW`, read once and again when a device is not among them). The
//!   class is undocumented but answered the same since Windows Vista \[docs: System Informer,
//!   `phnt`\]; when it fails or the device has no drive letter, the limited open below runs.
//! - **The limited open, the fallback.** A `PROCESS_QUERY_LIMITED_INFORMATION` handle, opened,
//!   read and closed in one call.
//! - **The process list** for the processes that deny even that: a Toolhelp process snapshot,
//!   which opens no process and walks no modules or threads.
//!
//! The path is only read, never opened: no file of the game is touched.

use std::sync::Mutex;

use windows::Wdk::System::SystemInformation::{
    self as system_information, SYSTEM_INFORMATION_CLASS,
};
use windows::Win32::Foundation::{E_ACCESSDENIED, HANDLE, UNICODE_STRING};
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    self as threading, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{Owned, PCWSTR, PWSTR};

/// `SystemProcessIdInformation` (module doc).
const PROCESS_ID_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(88);
/// The longest image name read, in UTF-16 units (our own bound; NT paths stay far below it).
const NAME_UNITS: usize = 1024;

/// The input and output of class 88.
#[repr(C)]
struct ProcessIdInformation {
    pid: HANDLE,
    name: UNICODE_STRING,
}

/// What the image queries found out about a process.
pub(crate) enum ImageQuery {
    /// The full image path (`D:\SteamLibrary\steamapps\common\...\cs2.exe`); the watcher reads
    /// the store folder from it (`crate::discovery`).
    Path(String),
    /// The process denies even `PROCESS_QUERY_LIMITED_INFORMATION`.
    Denied,
    /// The process ended, or the query failed for another reason.
    Failed,
}

/// The image path of process `pid` (module doc): from the process table, else through the
/// limited open.
pub(crate) fn image_path(pid: u32) -> ImageQuery {
    match table_path(pid).as_deref().and_then(dos_path) {
        Some(path) => ImageQuery::Path(path),
        None => opened_path(pid),
    }
}

/// The NT image path of `pid` from the kernel's process table; `None` when the call fails.
pub(crate) fn table_path(pid: u32) -> Option<String> {
    let mut units = [0_u16; NAME_UNITS];
    let bytes = u16::try_from(NAME_UNITS * 2).ok()?;
    let id = usize::try_from(pid).ok()?;
    let mut info = ProcessIdInformation {
        pid: HANDLE(std::ptr::without_provenance_mut(id)),
        name: UNICODE_STRING { Length: 0, MaximumLength: bytes, Buffer: PWSTR(units.as_mut_ptr()) },
    };
    let size = u32::try_from(size_of::<ProcessIdInformation>()).ok()?;
    // SAFETY: `info` is a valid local of `size` bytes; the call writes the name into `units`, at
    // most `MaximumLength` bytes, and its length into the string.
    let status = unsafe {
        // repo-lint: expect(RL016) SystemProcessIdInformation only, one pid's image name (AC-02)
        system_information::NtQuerySystemInformation(
            PROCESS_ID_INFORMATION,
            (&raw mut info).cast(),
            size,
            std::ptr::null_mut(),
        )
    };
    if status.is_err() {
        return None;
    }
    let len = usize::from(info.name.Length) / 2;
    units.get(..len).map(String::from_utf16_lossy).filter(|path| !path.is_empty())
}

/// The drive letters with the NT devices they name (`C:`, `\Device\HarddiskVolume3`), read when
/// first needed.
static DEVICES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// `nt` (`\Device\HarddiskVolume3\Games\x.exe`) as a drive path (`C:\Games\x.exe`); `None` for a
/// device without a drive letter.
pub(crate) fn dos_path(nt: &str) -> Option<String> {
    let mut devices = DEVICES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    resolve(&mut devices, nt, drive_device, drive_devices)
}

/// `nt` through the cached `devices`: a hit counts once its drive still names the same device
/// (`one`); otherwise, and on a miss, the cache is read again (`all`), so a remapped drive letter
/// never names a wrong path.
pub(crate) fn resolve(
    devices: &mut Vec<(String, String)>,
    nt: &str,
    one: impl Fn(&str) -> Option<String>,
    all: impl FnOnce() -> Vec<(String, String)>,
) -> Option<String> {
    if let Some((drive, device)) = device_of(devices, nt)
        && one(drive).as_ref() == Some(device)
    {
        return map_device(devices, nt);
    }
    *devices = all();
    map_device(devices, nt)
}

/// The drive and device of `devices` that `nt` starts with, compared without case and only at a
/// separator.
fn device_of<'a>(devices: &'a [(String, String)], nt: &str) -> Option<&'a (String, String)> {
    devices.iter().find(|(_, device)| {
        nt.get(..device.len()).is_some_and(|head| head.eq_ignore_ascii_case(device))
            && nt.get(device.len()..).is_some_and(|rest| rest.starts_with('\\'))
    })
}

/// `nt` with its device replaced by the drive in `devices` that names it.
pub(crate) fn map_device(devices: &[(String, String)], nt: &str) -> Option<String> {
    let (drive, device) = device_of(devices, nt)?;
    nt.get(device.len()..).map(|rest| format!("{drive}{rest}"))
}

/// Each drive letter with the NT device it names.
fn drive_devices() -> Vec<(String, String)> {
    (b'A'..=b'Z')
        .filter_map(|letter| {
            let drive = format!("{}:", char::from(letter));
            drive_device(&drive).map(|device| (drive, device))
        })
        .collect()
}

/// The NT device `drive` (`C:`) names now; `None` for a letter without one.
fn drive_device(drive: &str) -> Option<String> {
    let name: Vec<u16> = drive.encode_utf16().chain([0]).collect();
    let mut target = [0_u16; 512];
    // SAFETY: `name` is a NUL-terminated local; the call writes at most the buffer's length.
    let written = unsafe { QueryDosDeviceW(PCWSTR(name.as_ptr()), Some(&mut target)) };
    let units = usize::try_from(written).unwrap_or(0);
    let text = target.get(..units).unwrap_or_default();
    let end = text.iter().position(|&unit| unit == 0).unwrap_or(text.len());
    (end > 0).then(|| String::from_utf16_lossy(text.get(..end).unwrap_or_default()))
}

/// The image path of `pid` through a limited handle (module doc, The limited open).
fn opened_path(pid: u32) -> ImageQuery {
    // SAFETY: a plain call with a constant access mask; the handle it returns is owned below.
    // repo-lint: expect(RL016) PROCESS_QUERY_LIMITED_INFORMATION only, to read the image path (AC-02)
    let opened = unsafe { threading::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
    let handle = match opened {
        Ok(handle) => handle,
        Err(error) if error.code() == E_ACCESSDENIED => return ImageQuery::Denied,
        Err(_) => return ImageQuery::Failed,
    };
    // SAFETY: the handle was just opened for us and nothing else closes it.
    let handle = unsafe { Owned::new(handle) };
    let mut path = [0_u16; 1024];
    let mut len = u32::try_from(path.len()).unwrap_or(0);
    // SAFETY: the handle is open; the pointer and `len` describe `path` in UTF-16 units, and the
    // call writes at most that many and sets `len` to the units written.
    let read = unsafe {
        QueryFullProcessImageNameW(
            *handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &raw mut len,
        )
    };
    let written = usize::try_from(len).ok().and_then(|len| path.get(..len));
    match (read, written) {
        (Ok(()), Some(units)) => ImageQuery::Path(String::from_utf16_lossy(units)),
        (Err(error), _) if error.code() == E_ACCESSDENIED => ImageQuery::Denied,
        _ => ImageQuery::Failed,
    }
}

/// The executable file names the system's process list holds for `pids`; pids it does not list
/// are left out.
pub(crate) fn listed_names(pids: &[u32]) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    // SAFETY: a plain call; the snapshot handle it returns is owned below.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return found;
    };
    // SAFETY: the snapshot handle is ours and closed once, by `Owned`.
    let snapshot = unsafe { Owned::new(snapshot) };
    let size = u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0);
    let mut entry = PROCESSENTRY32W { dwSize: size, ..PROCESSENTRY32W::default() };
    // SAFETY: the snapshot is open and `entry` is a PROCESSENTRY32W with its size set.
    let mut more = unsafe { Process32FirstW(*snapshot, &raw mut entry) }.is_ok();
    while more {
        if pids.contains(&entry.th32ProcessID) {
            let len = entry.szExeFile.iter().position(|&unit| unit == 0).unwrap_or(260);
            let units = entry.szExeFile.get(..len).unwrap_or_default();
            found.push((entry.th32ProcessID, file_name(units)));
        }
        // SAFETY: as for Process32FirstW.
        more = unsafe { Process32NextW(*snapshot, &raw mut entry) }.is_ok();
    }
    found
}

/// The last component of a Windows path in UTF-16.
fn file_name(path: &[u16]) -> String {
    let path = String::from_utf16_lossy(path);
    path.rsplit(['\\', '/']).next().unwrap_or_default().to_owned()
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
