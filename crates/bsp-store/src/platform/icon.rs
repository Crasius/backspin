//! A program file's icon (`crate::game_picture`, 3.): the shell's `SHDefExtractIconW` takes the
//! file's first icon at the size asked for out of the file on the disk, the way Explorer shows
//! it, and WIC turns the icon handle into RGBA with its transparency (`CreateBitmapFromHICON`).
//! No process is opened and no library is loaded by this code (rule `anticheat`; repo-lint RL016,
//! RL018): the shell reads the file's resources itself.

use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;

use windows::Win32::Foundation::S_OK;
use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::Win32::UI::Shell::SHDefExtractIconW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::{Interface as _, PCWSTR};

use super::jpeg::{Apartment, Rgba, factory, rgba_of, wic};
use super::to_io;

/// The first icon of the program file `exe` at `size` pixels square (the shell scales the
/// nearest one it holds); an error when the file is gone or holds no icon.
pub(crate) fn program_icon(exe: &Path, size: u32) -> io::Result<Rgba> {
    let wide: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let mut icon = HICON::default();
    // SAFETY: the path is NUL-terminated and outlives the call; one large icon is asked for and
    // written to a valid local; no small one. The low word of the size is the large icon's.
    let found =
        unsafe { SHDefExtractIconW(PCWSTR(wide.as_ptr()), 0, 0, Some(&raw mut icon), None, size) };
    if found != S_OK || icon.is_invalid() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "the program file has no icon"));
    }
    let read = pixels(icon);
    // SAFETY: the icon came from SHDefExtractIconW above and is destroyed once, after its read.
    unsafe { DestroyIcon(icon) }.map_err(|error| to_io(&error))?;
    read
}

/// The pixels of `icon`.
fn pixels(icon: HICON) -> io::Result<Rgba> {
    let _apartment = Apartment::enter()?;
    let factory = factory()?;
    // SAFETY: `icon` is a live icon handle; WIC copies its pixels.
    let bitmap = wic(unsafe { factory.CreateBitmapFromHICON(icon) })?;
    let (mut width, mut height) = (0_u32, 0_u32);
    // SAFETY: valid out values.
    wic(unsafe { bitmap.GetSize(&raw mut width, &raw mut height) })?;
    let source: IWICBitmapSource = bitmap.cast().map_err(|error| to_io(&error))?;
    rgba_of(&factory, &source, (width, height))
}
