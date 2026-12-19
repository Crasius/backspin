//! One read of the registry: the Steam client's folder, `HKCU\Software\Valve\Steam\SteamPath`,
//! the location Valve's GSI page names (module `steam`). Read only, the current user's hive only.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::PCWSTR;

/// `HKCU\Software\Valve\Steam\SteamPath`, or `None` when Steam never ran for this user.
pub(crate) fn steam_path() -> Option<PathBuf> {
    let key = wide(r"Software\Valve\Steam");
    let value = wide("SteamPath");
    // The value can change between the size query and the read; retry a few times.
    for _ in 0..3 {
        let mut bytes = 0_u32;
        // SAFETY: key and value are NUL-terminated UTF-16 strings that outlive the call; no data
        // buffer asks only for the size, which the call writes to the valid local `bytes`.
        let status = unsafe {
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
        if status != ERROR_SUCCESS {
            return None;
        }
        let mut buf = vec![0_u16; usize::try_from(bytes).ok()?.div_ceil(2) + 1];
        let mut size = u32::try_from(buf.len() * 2).ok()?;
        // SAFETY: as above; `buf` is a writable buffer of `size` bytes that outlives the call,
        // and RRF_RT_REG_SZ makes the call NUL-terminate what it writes or fail.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&raw mut size),
            )
        };
        match status {
            ERROR_SUCCESS => {
                let len = buf.iter().position(|&unit| unit == 0).unwrap_or(buf.len());
                let path = PathBuf::from(OsString::from_wide(buf.get(..len)?));
                return (!path.as_os_str().is_empty()).then_some(path);
            }
            ERROR_MORE_DATA => {}
            _ => return None,
        }
    }
    None
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
