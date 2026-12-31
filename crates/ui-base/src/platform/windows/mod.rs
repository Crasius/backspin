//! Windows: the integrated title bar ([`caption`] the window procedure, [`title_bar`] the page
//! head as the caption, [`caption_buttons`] the drawn buttons, [`hit_test`], [`geometry`]),
//! window placement ([`placement`]), the window's style at start, and the system settings the UI
//! follows: reduced motion, text scale, the monitor's refresh rate, the time zone and the
//! priority of the UI's worker threads.
#![expect(
    unsafe_code,
    reason = "Win32 queries; each unsafe block makes one call and names what keeps it sound"
)]

pub mod caption;
pub mod caption_buttons;
pub mod explorer;
pub mod file_dialog;
mod geometry;
pub mod hit_test;
pub mod placement;
pub mod title_bar;

use egui::ViewportBuilder;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// A Win32 struct's size as the `cbSize` field wants it.
fn struct_size<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

/// The window keeps its native frame ([`caption::integrate`] takes the caption off once it
/// exists) and never takes the foreground on its own (UI-11): it is shown after the first
/// frame with `SW_SHOWNOACTIVATE`, behind the foreground window, also while a game runs.
pub fn viewport(builder: ViewportBuilder) -> ViewportBuilder {
    builder.with_active(false)
}

/// "Animation effects" is off (Settings › Accessibility › Visual effects).
pub fn prefers_reduced_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut animations_enabled: i32 = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL into the local i32, alive for the call.
    let is_read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&raw mut animations_enabled).cast(),
            0,
        )
    } != 0;
    is_read && animations_enabled == 0
}

/// Windows' text size (Settings › Accessibility › Text size) as a factor from 1.0 to 2.25; 1.0
/// when it was never changed. The app multiplies its zoom by it.
pub fn text_scale() -> f32 {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let key: Vec<u16> = "Software\\Microsoft\\Accessibility\0".encode_utf16().collect();
    let value: Vec<u16> = "TextScaleFactor\0".encode_utf16().collect();
    let mut percent: u32 = 100;
    let mut size = struct_size::<u32>();
    // SAFETY: both names are NUL-terminated UTF-16 that live for the call; the DWORD and its
    // size are locals the call writes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut percent).cast(),
            &raw mut size,
        )
    };
    let percent = if status == 0 { percent.clamp(100, 225) } else { 100 };
    f32::from(u8::try_from(percent - 100).unwrap_or(0)) / 100.0 + 1.0
}

/// The local time's offset from UTC now, in minutes (+60 in Central Europe in winter), for dates
/// shown to the user.
pub fn utc_offset_minutes() -> i32 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    /// `TIME_ZONE_ID_DAYLIGHT`: daylight saving time is in effect.
    const DAYLIGHT: u32 = 2;
    /// `TIME_ZONE_ID_INVALID`.
    const INVALID: u32 = u32::MAX;
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: fills the local struct, which lives for the call.
    let kind = unsafe { GetTimeZoneInformation(&raw mut zone) };
    match kind {
        INVALID => 0,
        DAYLIGHT => -(zone.Bias + zone.DaylightBias),
        _ => -(zone.Bias + zone.StandardBias),
    }
}

/// Lowers the calling thread below normal priority: the UI's workers never compete with the
/// game or the recorder for a core.
pub fn lower_thread_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: changes the priority of the calling thread only. A failure leaves it at normal.
    unsafe { SetThreadPriority(thread, THREAD_PRIORITY_BELOW_NORMAL) };
}

/// Puts the calling thread in background mode, or takes it out again: its work on the disk waits
/// for everybody else's \[docs: `SetThreadPriority`, `THREAD_MODE_BACKGROUND_BEGIN`\], for hundreds
/// of MB that are copied beside a game.
pub fn work_in_background(is_on: bool) {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        THREAD_MODE_BACKGROUND_END,
    };
    // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
    let thread = unsafe { GetCurrentThread() };
    let mode = if is_on { THREAD_MODE_BACKGROUND_BEGIN } else { THREAD_MODE_BACKGROUND_END };
    // SAFETY: changes the calling thread only, the one thread these modes take. A failure leaves it
    // as it was.
    unsafe { SetThreadPriority(thread, mode) };
}

/// The processor as Windows names it (`HARDWARE\DESCRIPTION`), without the marks and the words
/// that say nothing to a user ([`plain_processor`]).
pub fn processor_name() -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let key: Vec<u16> =
        "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0\0".encode_utf16().collect();
    let value: Vec<u16> = "ProcessorNameString\0".encode_utf16().collect();
    let mut name = [0_u16; 128];
    let mut size = u32::try_from(size_of_val(&name)).unwrap_or(0);
    // SAFETY: both names are NUL-terminated UTF-16 that live for the call; the buffer is a local
    // of `size` bytes, which the call does not write past.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            name.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    let end = name.iter().position(|unit| *unit == 0).unwrap_or(name.len());
    let name = plain_processor(&String::from_utf16_lossy(name.get(..end)?));
    (status == 0 && !name.is_empty()).then_some(name)
}

/// "Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz" as "Intel Core i7-9700K".
fn plain_processor(name: &str) -> String {
    let name = name.split(" @ ").next().unwrap_or(name).replace("(R)", "").replace("(TM)", "");
    let is_said = |word: &&str| !matches!(*word, "CPU" | "Processor") && !word.ends_with("-Core");
    name.split_whitespace().filter(is_said).collect::<Vec<_>>().join(" ")
}

/// The RAM built into the PC, in bytes.
pub fn installed_memory() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory;
    let mut kib = 0_u64;
    // SAFETY: writes the local, which lives for the call.
    let is_read = unsafe { GetPhysicallyInstalledSystemMemory(&raw mut kib) } != 0;
    is_read.then(|| kib.saturating_mul(1024))
}

/// Refresh rate of the main monitor, where games open, as the display settings report it.
pub fn main_refresh_hz() -> Option<u32> {
    use windows_sys::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW,
    };
    let mode_size = u16::try_from(size_of::<DEVMODEW>()).unwrap_or(u16::MAX);
    let mut mode = DEVMODEW { dmSize: mode_size, ..Default::default() };
    // SAFETY: no name means the main display; `mode` carries its size and lives for the call.
    let is_read =
        unsafe { EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &raw mut mode) }
            != 0;
    // 0 and 1 mean "the hardware default", not a rate.
    (is_read && mode.dmDisplayFrequency > 1).then_some(mode.dmDisplayFrequency)
}

/// Refresh rate of the monitor the window is on, as the display settings report it.
pub fn monitor_refresh_hz(window: &impl HasWindowHandle) -> Option<u32> {
    use windows_sys::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW,
        MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
    };
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = struct_size::<MONITORINFOEXW>();
    let mode_size = u16::try_from(size_of::<DEVMODEW>()).unwrap_or(u16::MAX);
    let mut mode = DEVMODEW { dmSize: mode_size, ..Default::default() };
    let hwnd = handle.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    // SAFETY: the handle is this app's live window.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    // SAFETY: `info` carries its size as the API requires and lives for the call.
    let has_info = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) } != 0;
    let is_read = has_info
        // SAFETY: `szDevice` is the NUL-terminated name GetMonitorInfoW wrote; `mode` carries
        // its size.
        && unsafe {
            EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &raw mut mode)
        } != 0;
    // 0 and 1 mean "the hardware default", not a rate.
    (is_read && mode.dmDisplayFrequency > 1).then_some(mode.dmDisplayFrequency)
}

#[cfg(test)]
mod tests {
    use super::plain_processor;

    #[test]
    fn a_processor_reads_without_its_marks() {
        for (named, plain) in [
            ("Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz", "Intel Core i7-9700K"),
            ("13th Gen Intel(R) Core(TM) i5-13400F", "13th Gen Intel Core i5-13400F"),
            ("AMD Ryzen 7 5800X 8-Core Processor             ", "AMD Ryzen 7 5800X"),
        ] {
            assert_eq!(plain_processor(named), plain);
        }
    }
}
