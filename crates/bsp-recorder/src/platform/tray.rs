//! The notification-area icon (`Shell_NotifyIconW`, version 4) and its icons. The content comes
//! from [`crate::tray`]; the icon's menu is the recorder's own window (submodule `menu` of the
//! parent).

use std::ffi::c_void;
use std::io;

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HBITMAP, HGDIOBJ,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_NONE, NIIF_WARNING, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFY_ICON_MESSAGE, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO};

use super::window::{HiddenWindow, WM_APP_TRAY};
use super::{size_u32, to_io};
use crate::tray::{Balloon, MAX_BALLOON_TEXT_UNITS, MAX_BALLOON_TITLE_UNITS, MAX_TOOLTIP_UNITS};

/// The process draws its tray menu and icon sizes for the real DPI, per monitor. The recorder
/// shows no window but the menu, so this only makes the tray icon and the menu sharp. A manifest that already set an
/// awareness makes the call fail, which changes nothing.
pub(crate) fn set_dpi_awareness() {
    // SAFETY: a constant context value; no pointer is passed.
    let set = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if let Err(e) = set {
        tracing::debug!("DPI awareness unchanged: {e}");
    }
}

pub(crate) fn system_dpi() -> u32 {
    // SAFETY: no arguments.
    unsafe { GetDpiForSystem() }
}

/// An icon handle, destroyed on drop.
pub(crate) struct Icon(HICON);

impl Icon {
    /// An icon from `size` x `size` BGRA pixels with straight alpha, rows top-down: a 32-bit
    /// DIB section as the colour bitmap (device-independent, so the alpha channel survives any
    /// display depth) and an all-clear mask, joined by `CreateIconIndirect`, which copies both.
    pub(crate) fn from_bgra(pixels: &[u8], size: u32) -> io::Result<Self> {
        let width =
            i32::try_from(size).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let rows =
            usize::try_from(size).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        if pixels.len() != rows * rows * 4 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "wrong pixel count"));
        }
        let header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_u32::<BITMAPINFOHEADER>(),
                biWidth: width,
                // Negative: rows top-down, as `pixels` holds them.
                biHeight: -width,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: `header` describes a 32-bit top-down DIB and outlives the call; `bits` is a
        // writable local that receives the address of the section's pixels.
        let color = unsafe {
            CreateDIBSection(None, &raw const header, DIB_RGB_COLORS, &raw mut bits, None, 0)
        }
        .map(Bitmap)
        .map_err(|e| to_io(&e))?;
        if bits.is_null() {
            return Err(io::Error::other("the icon bitmap has no pixels"));
        }
        // SAFETY: the section holds `size * size` 32-bit pixels at `bits` (the header above),
        // exactly `pixels.len()` bytes (checked above); nothing else touches it yet, and GDI has
        // not drawn into it, so no flush is due.
        unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len()) };
        // The mask: one bit per pixel, rows padded to 16 bits, all clear (alpha decides).
        let mask_bits = vec![0_u8; rows.div_ceil(16) * 2 * rows];
        // SAFETY: `mask_bits` holds a `size` square at 1 bit per pixel in WORD-aligned rows and
        // outlives the call, which copies it.
        let mask =
            Bitmap(unsafe { CreateBitmap(width, width, 1, 1, Some(mask_bits.as_ptr().cast())) });
        if mask.0.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask.0,
            hbmColor: color.0,
        };
        // SAFETY: `info` names two live bitmaps of the same size; the call copies them, and
        // both are deleted when this function returns.
        let icon = unsafe { CreateIconIndirect(&raw const info) }.map_err(|e| to_io(&e))?;
        Ok(Self(icon))
    }
}

/// A GDI bitmap, deleted on drop.
struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: the bitmap was created above, is selected into no device context and is
        // deleted once, here.
        if !unsafe { DeleteObject(HGDIOBJ::from(self.0)) }.as_bool() {
            tracing::debug!("an icon bitmap was not deleted");
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the icon was created by CreateIconIndirect and is destroyed once, here.
        if let Err(e) = unsafe { DestroyIcon(self.0) } {
            tracing::debug!("an icon was not destroyed: {e}");
        }
    }
}

/// The one notification icon of the window.
pub(crate) struct NotifyIcon {
    added: bool,
}

const ICON_ID: u32 = 1;

impl NotifyIcon {
    pub(crate) fn new() -> Self {
        Self { added: false }
    }

    /// Shows `icon` with `tooltip`; adds the icon first when it is not there (at start, after
    /// Explorer restarted). False when the shell refused (Explorer is not running yet).
    pub(crate) fn show(&mut self, window: &HiddenWindow, icon: &Icon, tooltip: &str) -> bool {
        let mut data = notify_data(window);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = WM_APP_TRAY;
        data.hIcon = icon.0;
        copy_units(&mut data.szTip, tooltip, MAX_TOOLTIP_UNITS);
        if self.added && notify(NIM_MODIFY, &data) {
            return true;
        }
        self.added = notify(NIM_ADD, &data);
        if self.added {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            if !notify(NIM_SETVERSION, &data) {
                tracing::warn!("the tray icon kept the old callback version");
            }
        }
        self.added
    }

    /// Shows `balloon` at the icon (a notification on Windows 10 and 11); false when the icon
    /// is not there or the shell refused.
    pub(crate) fn balloon(&self, window: &HiddenWindow, balloon: &Balloon) -> bool {
        if !self.added {
            return false;
        }
        let mut data = notify_data(window);
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = if balloon.is_warning { NIIF_WARNING } else { NIIF_NONE };
        copy_units(&mut data.szInfoTitle, &balloon.title, MAX_BALLOON_TITLE_UNITS);
        copy_units(&mut data.szInfo, &balloon.text, MAX_BALLOON_TEXT_UNITS);
        notify(NIM_MODIFY, &data)
    }

    /// Explorer restarted: the icon is gone and must be added again.
    pub(crate) fn forget(&mut self) {
        self.added = false;
    }

    pub(crate) fn remove(&mut self, window: &HiddenWindow) {
        if self.added && !notify(NIM_DELETE, &notify_data(window)) {
            tracing::debug!("the tray icon was already gone");
        }
        self.added = false;
    }
}

fn notify_data(window: &HiddenWindow) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_u32::<NOTIFYICONDATAW>(),
        hWnd: window.hwnd(),
        uID: ICON_ID,
        ..NOTIFYICONDATAW::default()
    }
}

/// `text` into a zeroed UTF-16 field, at most `max` units, so its NUL stays.
fn copy_units(field: &mut [u16], text: &str, max: usize) {
    for (slot, unit) in field.iter_mut().zip(text.encode_utf16().take(max)) {
        *slot = unit;
    }
}

fn notify(message: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> bool {
    // SAFETY: `data` is a complete NOTIFYICONDATAW with its size set; the call copies it.
    unsafe { Shell_NotifyIconW(message, data) }.as_bool()
}
