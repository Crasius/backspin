//! The HKCU registry behind `crate::registry::Registry`: string and DWORD values of keys under
//! HKCU, and the deletion of a value or a key tree. Nothing machine-wide (rule `desktop`).

use std::io;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteKeyW,
    RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::PCWSTR;

use super::wide;
use crate::registry::{Registry, Value};

/// The current user's registry.
#[derive(Default)]
pub struct User;

fn check(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status.0.cast_signed()))
    }
}

impl Registry for User {
    fn text(&self, key: &str, name: &str) -> io::Result<Option<String>> {
        let (key, value) = (wide(key), wide(name));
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
        let end = text.iter().position(|&unit| unit == 0).unwrap_or(text.len());
        Ok(Some(String::from_utf16_lossy(text.get(..end).unwrap_or_default())))
    }

    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()> {
        let (key, name) = (wide(key), wide(name));
        let too_long = || io::Error::new(io::ErrorKind::InvalidInput, "the value is too long");
        let (kind, data): (u32, Vec<u8>) = match value {
            Value::Text(text) => {
                (REG_SZ.0, wide(text).iter().flat_map(|unit| unit.to_le_bytes()).collect())
            }
            Value::Number(number) => (REG_DWORD.0, number.to_le_bytes().to_vec()),
        };
        let bytes = u32::try_from(data.len()).map_err(|_| too_long())?;
        // SAFETY: the names are NUL-terminated and outlive the call; `data` holds `bytes` bytes
        // of the value in the form its type names (REG_SZ with its NUL).
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
                kind,
                Some(data.as_ptr().cast()),
                bytes,
            )
        };
        check(status)
    }

    fn delete_value(&self, key: &str, name: &str) -> io::Result<()> {
        let (key, name) = (wide(key), wide(name));
        // SAFETY: both names are NUL-terminated and outlive the call.
        let status = unsafe {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()))
        };
        if status == ERROR_FILE_NOT_FOUND { Ok(()) } else { check(status) }
    }

    fn delete_key(&self, key: &str) -> io::Result<()> {
        let key = wide(key);
        // SAFETY: the name is NUL-terminated and outlives the call.
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr())) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        check(status)?;
        // Whether RegDeleteTreeW takes the named key itself or only what is under it, the key
        // must be gone afterwards; an already deleted one is no error.
        // SAFETY: the name is NUL-terminated and outlives the call.
        let status = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr())) };
        if status == ERROR_FILE_NOT_FOUND { Ok(()) } else { check(status) }
    }
}
