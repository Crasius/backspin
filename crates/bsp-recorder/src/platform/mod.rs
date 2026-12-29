//! The Win32 side of the recorder process: the hidden window with its hotkeys, Raw Input and
//! tray icon, the tray menu's own window drawn with `Direct2D` and `DirectWrite`, the HID
//! collection of a keyboard with analog keys, the clip sound, process priority, CPU sets and
//! `EcoQoS`, the `Run` value, the start of the app, of the add-ons and of the codec checks, and the names in a
//! program file's version resource. Every unsafe call of the crate
//! lives here behind a safe function; window, icon and menu handles never leave the module.
//!
//! Anti-cheat (rule `anticheat`): nothing here touches another process. Input comes from
//! `RegisterHotKey` and Raw Input only (AC-03), the mouse movement and the keys of the input
//! overlay from the same Raw Input reports (`crate::input`); the press depth of those
//! keys from the keyboard's own vendor-defined HID collection, opened for reading only, and
//! nothing is ever sent to an input device (submodule `hid`); which program is in front
//! comes from `GetForegroundWindow` (submodule `input`); the hidden window is never shown, the
//! tray menu shows only on the user's click, topmost only while it is open, and neither is
//! `WS_EX_LAYERED` or `WS_EX_TRANSPARENT` (AC-05); the menu tells accessibility clients, Windows'
//! overflow flyout among them, that it is a menu (`NotifyWinEvent`, an event of its own window
//! and no hook) and reads for the log which window is in front (submodule `menu`); the process
//! asks for no rights (AC-07).
#![expect(
    unsafe_code,
    reason = "Win32 window, input, HID, shell, drawing, sound and process calls; one call per block"
)]

mod hid;
mod input;
mod launch;
mod menu;
mod process;
mod raw;
mod registry;
mod sound;
mod timer;
mod tray;
mod version;
mod window;

pub(crate) use hid::WinHid;
pub(crate) use input::{
    RawInputUse, foreground_pid, register_hotkey, set_raw_input, unregister_hotkey,
};
pub(crate) use launch::{open_app, start_addon, start_codec_check, start_host};
pub(crate) use menu::MenuWindow;
pub(crate) use process::{
    cpu_sets, l3_caches, process_end, set_below_normal_priority, set_default_cpu_sets, set_eco_qos,
    thread_cpu,
};
pub(crate) use registry::{delete_run_value, run_value, set_run_value};
pub(crate) use sound::play_wav_async;
#[cfg(test)]
pub(crate) use timer::PeriodTimer;
pub(crate) use tray::{Icon, NotifyIcon, set_dpi_awareness, system_dpi};
pub(crate) use version::{ProgramNames, program_names};
pub(crate) use window::{HiddenWindow, WindowEvent, WindowHandle};

/// A kernel handle one of these modules opened; closed when dropped.
struct OwnedHandle(windows::Win32::Foundation::HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by this module and is closed once, here.
        if let Err(e) = unsafe { windows::Win32::Foundation::CloseHandle(self.0) } {
            tracing::debug!("a handle did not close: {e}");
        }
    }
}

/// A Win32 error as an `io::Error` that keeps its code.
fn to_io(error: &windows::core::Error) -> std::io::Error {
    match windows::Win32::Foundation::WIN32_ERROR::from_error(error) {
        Some(code) => std::io::Error::from_raw_os_error(code.0.cast_signed()),
        None => std::io::Error::other(error.message()),
    }
}

/// `text` as a NUL-terminated UTF-16 string for a `PCWSTR` parameter.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The size of `T` as the `u32` Win32 structure sizes take; every structure here is far below
/// 4 GiB.
fn size_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}
