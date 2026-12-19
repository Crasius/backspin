//! The per-user `Run` value ([`crate::autostart`]): read, write and delete one string value
//! under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. Nothing else in the registry is
//! touched, and nothing machine-wide (rule `desktop`).

use std::io;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::PCWSTR;

use super::wide;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn check(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status.0.cast_signed()))
    }
}

/// The value's text; `None` when it does not exist.
pub(crate) fn run_value(name: &str) -> io::Result<Option<String>> {
    let (key, value) = (wide(RUN_KEY), wide(name));
    let mut bytes = 0_u32;
    // SAFETY: a size query: both names are NUL-terminated and outlive the call; `bytes` is a
    // valid local the call writes.
    let probe = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&raw mut bytes),
        )
    };
    if probe == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(probe)?;
    let mut text = vec![0_u16; usize::try_from(bytes).unwrap_or(0).div_ceil(2)];
    // SAFETY: `text` holds `bytes` bytes; the call writes at most that many and updates
    // `bytes`; the names are as above.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&raw mut bytes),
        )
    };
    if read == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(read)?;
    let units = usize::try_from(bytes).unwrap_or(0) / 2;
    let text = text.get(..units).unwrap_or_default();
    let end = text.iter().position(|&u| u == 0).unwrap_or(text.len());
    Ok(Some(String::from_utf16_lossy(text.get(..end).unwrap_or_default())))
}

pub(crate) fn set_run_value(name: &str, command: &str) -> io::Result<()> {
    let (key, value, data) = (wide(RUN_KEY), wide(name), wide(command));
    let bytes = u32::try_from(data.len() * 2)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the command is too long"))?;
    // SAFETY: the names and the data are NUL-terminated and outlive the call; `bytes` is the
    // data's size including its NUL, as REG_SZ wants.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            bytes,
        )
    };
    check(status)
}

/// Deletes the value; a value that does not exist is not an error.
pub(crate) fn delete_run_value(name: &str) -> io::Result<()> {
    let (key, value) = (wide(RUN_KEY), wide(name));
    // SAFETY: both names are NUL-terminated and outlive the call.
    let status = unsafe {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(value.as_ptr()))
    };
    if status == ERROR_FILE_NOT_FOUND { Ok(()) } else { check(status) }
}
