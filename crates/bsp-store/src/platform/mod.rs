//! The Windows calls of the store: known folders, JPEG through WIC, a program file's icon, files
//! on the clipboard and dragged out as files, the Steam folder from the registry, a drive's free space, whether it is an
//! SSD, which volume a folder is on, one file put in another's place, a file renamed and deleted through
//! the handle that holds it, a name's capitals and how the disk spells it, the clip's lock across processes and the event that wakes the catalogue's
//! readers.
//! Every unsafe call of the crate lives here behind a safe function.
#![expect(
    unsafe_code,
    reason = "shell, COM, clipboard, registry, volume and mutex calls for known folders, WIC, a \
              program's icon, Copy file, the file drag, the Steam folder, a drive's free space, its SSD check, \
              the file replace, a held file's name and end, a name's capitals and spelling, the \
              names that begin alike, the \
              clip's lock, a volume's number and the readers' event"
)]

mod bell;
mod clip_lock;
mod clipboard;
mod drag;
mod facts;
mod held;
mod icon;
mod jpeg;
mod known_folder;
mod registry;
mod replace;
mod volume;

pub(crate) use bell::{End, NamedEvent, set_named};
pub(crate) use clip_lock::HeldMutex;
pub(crate) use clipboard::copy_files;
pub(crate) use drag::drag_files;
pub(crate) use facts::{
    FileFacts, file_facts, has_lasting_numbers, names_from, open_to_ask, spelled, upper,
    volume_serial,
};
pub(crate) use held::{rename_held, set_doomed};
pub(crate) use icon::program_icon;
pub(crate) use jpeg::{
    Rgba, decode as decode_jpeg, encode as encode_jpeg, size as size_of_picture,
};
pub(crate) use known_folder::{KnownFolder, known_folder};
pub(crate) use registry::steam_path;
pub(crate) use replace::{rename_new, replace_file};
pub use volume::free_space;
pub use volume::is_on_ssd;
pub(crate) use volume::ssd_check;

/// The window `owner` (an `HWND` as the UI hands it over) as the calls take it.
fn window(owner: std::num::NonZeroIsize) -> windows::Win32::Foundation::HWND {
    windows::Win32::Foundation::HWND(std::ptr::with_exposed_provenance_mut::<std::ffi::c_void>(
        owner.get().cast_unsigned(),
    ))
}

/// A shell error as an `io::Error` that keeps the Win32 code when there is one.
fn to_io(error: &windows::core::Error) -> std::io::Error {
    match windows::Win32::Foundation::WIN32_ERROR::from_error(error) {
        Some(code) => std::io::Error::from_raw_os_error(code.0.cast_signed()),
        None => std::io::Error::other(error.message()),
    }
}
