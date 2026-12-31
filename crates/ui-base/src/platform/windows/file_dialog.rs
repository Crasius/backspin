//! The shell's file dialogs, each an `IFileOpenDialog`: the folder picker, the program picker, the
//! picture picker and the picker for an add-on.
//!
//! - **Folder picker** ([`pick_folder`]): `FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM |
//!   FOS_PATHMUSTEXIST`, so the user picks an existing folder of the file system, never a library
//!   or a virtual folder. It starts in the folder in use (`SetFolder`), not in the folder the shell
//!   remembers.
//! - **Program picker** ([`pick_exe`]), for adding a game by its program file: one existing file of
//!   the file system (`FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM`) under the filter "Programs
//!   (*.exe)"; a shortcut resolves to its target, as the shell does by default. It starts in the
//!   folder the user last picked a program from, which the shell keeps under the picker's own
//!   client GUID (`SetClientGuid`), and in Program Files the first time (`SetDefaultFolder`).
//!   `FOS_DONTADDTORECENT` keeps the pick out of the user's recent files.
//! - **Picture picker** ([`pick_picture`]), for a game's own picture: one existing file under the
//!   filter "Pictures (*.jpg, *.jpeg, *.png)", with the program picker's options. It starts in the
//!   folder the user last picked a picture from (its own client GUID), and in the Pictures folder
//!   the first time.
//! - **Add-on picker** ([`pick_package`]): one existing file under the filter "Add-ons (*.bspaddon,
//!   addon.json)", so a package in one file and the description in a package's folder, with the
//!   program picker's options. It starts where the user last picked one (its own client GUID), and
//!   in the Downloads folder the first time.
//! - **Its own thread.** A dialog is modal and runs its own message loop until the user answers. On
//!   the UI thread that loop would stop egui's frames, so each dialog shows on a fresh thread that
//!   enters a single-threaded apartment (the shell's dialogs need one \[docs\]) and leaves it
//!   again, and the answer comes back over a channel with a repaint.
//! - **Owned by the app window.** The owner is the window active on the calling thread, the app
//!   window the click came from: the dialog stays in front of it and the window takes no input
//!   until the dialog closes, as with any modal dialog.

#![expect(
    unsafe_code,
    reason = "COM calls of the shell's file dialog; each unsafe block makes one call"
)]

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use ::windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx,
};
use ::windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use ::windows::Win32::UI::Shell::{
    FILEOPENDIALOGOPTIONS, FOLDERID_Downloads, FOLDERID_Pictures, FOLDERID_ProgramFiles,
    FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST,
    FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, KF_FLAG_DEFAULT,
    SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN_FILESYSPATH,
};
use ::windows::core::{GUID, HSTRING, PCWSTR, w};
use bsp_i18n::t;

use crate::platform::{PickedExe, PickedFolder, PickedPackage, PickedPicture};

/// The program picker's own client GUID, under which the shell keeps its last folder (module
/// doc, Program picker).
const EXE_PICKER: GUID = GUID::from_u128(0x6b1f_3c2a_9d4e_4f7b_8a15_2c9e_7d0b_5a31);
/// The picture picker's own client GUID (module doc, Picture picker).
const PICTURE_PICKER: GUID = GUID::from_u128(0x2d8e_51a7_c3f0_4b96_9e2d_7a41_b8c6_0f53);
/// The add-on picker's own client GUID (module doc, Add-on picker).
const PACKAGE_PICKER: GUID = GUID::from_u128(0x91c4_07de_5a62_4e3b_b7f8_16d9_e0a5_38c2);

/// Which dialog to show.
enum Dialog {
    /// The folder picker, starting in this folder.
    Folder(PathBuf),
    /// The program picker.
    Exe,
    /// The picture picker.
    Picture,
    /// The add-on picker.
    Package,
}

/// What a dialog answered: the chosen path, `None` when the user cancelled it, or the system's
/// reason why it did not open.
type Answer = Result<Option<PathBuf>, String>;

/// Shows the folder picker on a thread of its own, starting in `start`, and returns where its
/// answer arrives; `ctx` repaints once it is there (module doc).
pub fn pick_folder(start: &Path, ctx: &egui::Context) -> Receiver<PickedFolder> {
    on_own_thread(Dialog::Folder(start.to_path_buf()), ctx, |answer| match answer {
        Ok(Some(folder)) => PickedFolder::Chosen(folder),
        Ok(None) => PickedFolder::Cancelled,
        Err(reason) => PickedFolder::Failed(reason),
    })
}

/// Shows the program picker on a thread of its own and returns where its answer arrives; `ctx`
/// repaints once it is there (module doc).
pub fn pick_exe(ctx: &egui::Context) -> Receiver<PickedExe> {
    on_own_thread(Dialog::Exe, ctx, |answer| match answer {
        Ok(Some(program)) => PickedExe::Chosen(program),
        Ok(None) => PickedExe::Cancelled,
        Err(reason) => PickedExe::Failed(reason),
    })
}

/// Shows the picture picker on a thread of its own and returns where its answer arrives; `ctx`
/// repaints once it is there (module doc).
pub fn pick_picture(ctx: &egui::Context) -> Receiver<PickedPicture> {
    on_own_thread(Dialog::Picture, ctx, |answer| match answer {
        Ok(Some(picture)) => PickedPicture::Chosen(picture),
        Ok(None) => PickedPicture::Cancelled,
        Err(reason) => PickedPicture::Failed(reason),
    })
}

/// Shows the add-on picker on a thread of its own and returns where its answer arrives; `ctx`
/// repaints once it is there (module doc).
pub fn pick_package(ctx: &egui::Context) -> Receiver<PickedPackage> {
    on_own_thread(Dialog::Package, ctx, |answer| match answer {
        Ok(Some(file)) => PickedPackage::Chosen(file),
        Ok(None) => PickedPackage::Cancelled,
        Err(reason) => PickedPackage::Failed(reason),
    })
}

/// Shows `dialog` on a fresh thread and sends its answer, as `answer` makes it, over the
/// returned channel (module doc, Its own thread).
fn on_own_thread<T: Send + 'static>(
    dialog: Dialog,
    ctx: &egui::Context,
    answer: fn(Answer) -> T,
) -> Receiver<T> {
    // SAFETY: GetActiveWindow only reads this thread's state; a null window means no owner.
    let owner = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() }
        .expose_provenance();
    let (sender, answered) = mpsc::sync_channel(1);
    let ctx = ctx.clone();
    let failed = sender.clone();
    let spawned = thread::Builder::new().name("ui-base file dialog".to_owned()).spawn(move || {
        if sender.send(answer(in_apartment(&dialog, owner))).is_ok() {
            ctx.request_repaint();
        }
    });
    if let Err(error) = spawned {
        // The channel holds one answer and nothing else sent: this one is never refused.
        failed.send(answer(Err(error.to_string()))).ok();
    }
    answered
}

fn in_apartment(dialog: &Dialog, owner: usize) -> Answer {
    // SAFETY: this fresh thread enters a single-threaded apartment and leaves it below.
    let entered =
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    entered.ok().map_err(|error| error.message())?;
    let answer = show(dialog, owner).map_err(|error| error.message());
    // SAFETY: balances the successful CoInitializeEx above on the same thread; `show` released
    // every COM object it made.
    unsafe { CoUninitialize() };
    answer
}

/// The folder picker's options besides the shell's defaults (module doc).
const fn folder_options() -> FILEOPENDIALOGOPTIONS {
    FILEOPENDIALOGOPTIONS(FOS_PICKFOLDERS.0 | FOS_FORCEFILESYSTEM.0 | FOS_PATHMUSTEXIST.0)
}

/// The options of the pickers for one file besides the shell's defaults (module doc).
const fn exe_options() -> FILEOPENDIALOGOPTIONS {
    FILEOPENDIALOGOPTIONS(
        FOS_FILEMUSTEXIST.0 | FOS_PATHMUSTEXIST.0 | FOS_FORCEFILESYSTEM.0 | FOS_DONTADDTORECENT.0,
    )
}

/// Shows `dialog`; `None` when the user cancelled it.
fn show(dialog: &Dialog, owner: usize) -> ::windows::core::Result<Option<PathBuf>> {
    let class = FileOpenDialog;
    // SAFETY: COM is initialised on this thread as an STA, which the dialog requires.
    let shown: IFileOpenDialog =
        unsafe { CoCreateInstance(&raw const class, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: `shown` is a live IFileOpenDialog of this thread.
    let defaults = unsafe { shown.GetOptions() }?;
    let options = match dialog {
        Dialog::Folder(_) => folder_options(),
        Dialog::Exe | Dialog::Picture | Dialog::Package => exe_options(),
    };
    // SAFETY: as above.
    unsafe { shown.SetOptions(FILEOPENDIALOGOPTIONS(defaults.0 | options.0)) }?;
    match dialog {
        Dialog::Folder(start) => start_in(&shown, start),
        Dialog::Exe => prepare_exe(&shown)?,
        Dialog::Picture => prepare_picture(&shown)?,
        Dialog::Package => prepare_package(&shown)?,
    }
    let window = HWND(std::ptr::with_exposed_provenance_mut(owner));
    let owner = (!window.is_invalid()).then_some(window);
    // SAFETY: as above; the owner is this app's window or none.
    match unsafe { shown.Show(owner) } {
        Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
        answered => answered?,
    }
    // SAFETY: as above; Show succeeded, so the dialog holds a result.
    let item = unsafe { shown.GetResult() }?;
    // SAFETY: `item` is a live shell item; the name is ours to free with CoTaskMemFree.
    let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }?;
    // SAFETY: GetDisplayName returned a NUL-terminated string that lives until it is freed below.
    let path = OsString::from_wide(unsafe { name.as_wide() });
    // SAFETY: frees the string GetDisplayName allocated, once, after its last read.
    unsafe { CoTaskMemFree(Some(name.0.cast_const().cast())) };
    Ok(Some(PathBuf::from(path)))
}

/// The folder picker starts in `folder` (module doc, Folder picker).
fn start_in(dialog: &IFileOpenDialog, folder: &Path) {
    if let Some(item) = shell_item(folder) {
        // SAFETY: `dialog` is a live dialog of this thread and `item` a live shell item. A start
        // folder the shell refuses only leaves the dialog where it would start anyway.
        unsafe { dialog.SetFolder(&item) }.ok();
    }
}

/// The program picker's filter, title, button and first folder (module doc, Program picker).
fn prepare_exe(dialog: &IFileOpenDialog) -> ::windows::core::Result<()> {
    let name = HSTRING::from(t!("picker.program.files"));
    let programs = [COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: w!("*.exe") }];
    // SAFETY: `dialog` is a live dialog of this thread; the filter's strings outlive the call.
    unsafe { dialog.SetFileTypes(&programs) }?;
    // SAFETY: as above; the GUID is a constant that outlives the call.
    unsafe { dialog.SetClientGuid(&EXE_PICKER) }?;
    // SAFETY: as above; the strings outlive their calls.
    unsafe { dialog.SetTitle(&HSTRING::from(t!("picker.program.title"))) }?;
    // SAFETY: as above.
    unsafe { dialog.SetOkButtonLabel(&HSTRING::from(t!("picker.program.take"))) }?;
    // SAFETY: asks for this user's Program Files folder as a shell item; no token.
    let program_files = unsafe {
        SHGetKnownFolderItem::<IShellItem>(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)
    };
    if let Ok(folder) = program_files {
        // SAFETY: as above; `folder` is a live shell item. Without it the shell picks its own
        // first folder.
        unsafe { dialog.SetDefaultFolder(&folder) }.ok();
    }
    Ok(())
}

/// The picture picker's filter, title, button and first folder (module doc, Picture picker).
fn prepare_picture(dialog: &IFileOpenDialog) -> ::windows::core::Result<()> {
    let name = HSTRING::from(t!("picker.picture.files"));
    let pictures =
        [COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: w!("*.jpg;*.jpeg;*.png") }];
    // SAFETY: `dialog` is a live dialog of this thread; the filter's strings outlive the call.
    unsafe { dialog.SetFileTypes(&pictures) }?;
    // SAFETY: as above; the GUID is a constant that outlives the call.
    unsafe { dialog.SetClientGuid(&PICTURE_PICKER) }?;
    // SAFETY: as above; the strings outlive their calls.
    unsafe { dialog.SetTitle(&HSTRING::from(t!("picker.picture.title"))) }?;
    // SAFETY: as above.
    unsafe { dialog.SetOkButtonLabel(&HSTRING::from(t!("picker.picture.take"))) }?;
    // SAFETY: asks for this user's Pictures folder as a shell item; no token.
    let folder =
        unsafe { SHGetKnownFolderItem::<IShellItem>(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None) };
    if let Ok(folder) = folder {
        // SAFETY: as above; `folder` is a live shell item. Without it the shell picks its own
        // first folder.
        unsafe { dialog.SetDefaultFolder(&folder) }.ok();
    }
    Ok(())
}

/// The add-on picker's filter, title, button and first folder (module doc, Add-on picker).
fn prepare_package(dialog: &IFileOpenDialog) -> ::windows::core::Result<()> {
    let name = HSTRING::from(t!("picker.package.files"));
    let packages = [COMDLG_FILTERSPEC {
        pszName: PCWSTR(name.as_ptr()),
        pszSpec: w!("*.bspaddon;addon.json"),
    }];
    // SAFETY: `dialog` is a live dialog of this thread; the filter's strings outlive the call.
    unsafe { dialog.SetFileTypes(&packages) }?;
    // SAFETY: as above; the GUID is a constant that outlives the call.
    unsafe { dialog.SetClientGuid(&PACKAGE_PICKER) }?;
    // SAFETY: as above; the strings outlive their calls.
    unsafe { dialog.SetTitle(&HSTRING::from(t!("picker.package.title"))) }?;
    // SAFETY: as above.
    unsafe { dialog.SetOkButtonLabel(&HSTRING::from(t!("picker.package.take"))) }?;
    // SAFETY: asks for this user's Downloads folder as a shell item; no token.
    let folder =
        unsafe { SHGetKnownFolderItem::<IShellItem>(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) };
    if let Ok(folder) = folder {
        // SAFETY: as above; `folder` is a live shell item. Without it the shell picks its own
        // first folder.
        unsafe { dialog.SetDefaultFolder(&folder) }.ok();
    }
    Ok(())
}

/// The shell item of `folder`; `None` when the shell does not know it (it was removed).
fn shell_item(folder: &Path) -> Option<IShellItem> {
    let wide: Vec<u16> = folder.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: the path is NUL-terminated and outlives the call; no bind context.
    unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None::<&IBindCtx>) }.ok()
}
