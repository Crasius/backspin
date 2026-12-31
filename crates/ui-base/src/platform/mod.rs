//! The Windows glue behind one surface; feature code calls `platform::...` and never Win32. All
//! `unsafe` of the UI lives under this folder (RS-DONT-03), each block one call with its
//! `SAFETY:` note, behind safe functions.
//!
//! - Start: [`viewport`] (native frame, never activates, UI-11), [`integrate_caption`] and
//!   [`title_bar`] (the page head as the window's caption, UL-18), [`PlacedWindow`] (placement
//!   restore).
//! - System settings: [`prefers_reduced_motion`], [`text_scale`], [`monitor_refresh_hz`], [`main_refresh_hz`],
//!   [`utc_offset_minutes`]; the PC itself ([`Machine`]).
//! - Memory: [`heap`], the counting global allocator.
//! - Explorer: [`open_folder`], [`show_in_folder`], [`show_selected`], through the shell's own
//!   calls; [`open_folder_action`], a toast's Open folder.
//! - Threads: [`lower_thread_priority`], [`work_in_background`]. The base runs no network thread: a
//!   clip from a bucket is fetched by its add-on's program, which places its own threads.
//! - Dialogs: [`pick_folder`], [`pick_exe`], [`pick_picture`] and [`pick_package`], the shell's
//!   folder, program, picture and add-on pickers, each on a thread of its own.
//!
//! The keys table, the pointer rules and the caption facts the widgets read are `ui-theme`'s;
//! [`title_bar`] writes the facts every pass.
//!
//! Nothing here reaches into another process, hooks input or reads game memory (rule
//! `anticheat`): the caption subclasses the app's own window only.

pub mod heap;
mod windows;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use bsp_i18n::text;
use serde::{Deserialize, Serialize};
use ui_theme::theme::icons;
use ui_theme::toasts::ToastAction;

pub use windows::caption::integrate as integrate_caption;
#[cfg(any(test, feature = "test-support"))]
pub use windows::caption::press as press_caption;
#[cfg(any(test, feature = "test-support"))]
pub use windows::caption::published as published_caption;
pub use windows::file_dialog::{pick_exe, pick_folder, pick_package, pick_picture};
pub use windows::hit_test;
pub use windows::placement::PlacedWindow;
pub use windows::title_bar;
pub use windows::{
    lower_thread_priority, main_refresh_hz, monitor_refresh_hz, prefers_reduced_motion, text_scale,
    utc_offset_minutes, viewport, work_in_background,
};

/// What this PC is, for what the setup recommends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    pub processor: Option<String>,
    /// The RAM built in, in bytes.
    pub memory: Option<u64>,
    /// The main monitor's refresh rate.
    pub refresh_hz: Option<u32>,
}

impl Machine {
    /// This PC, as Windows describes it.
    pub fn read() -> Self {
        Self {
            processor: windows::processor_name(),
            memory: windows::installed_memory(),
            refresh_hz: main_refresh_hz(),
        }
    }
}

/// Where the main window was when it closed, in physical screen pixels: its restored rect and
/// whether it was maximized. The app keeps it in its settings and hands it to
/// [`PlacedWindow::restore`] at the next start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_maximized: bool,
}

/// What the folder picker answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickedFolder {
    Chosen(std::path::PathBuf),
    Cancelled,
    /// The picker did not open, with the system's reason.
    Failed(String),
}

/// Opens a folder picker starting in a folder; the answer arrives on the receiver and repaints
/// the context. The app passes [`pick_folder`]; tests pass a fake, so no dialog opens in a test.
pub type PickFolder = Box<dyn Fn(&Path, &egui::Context) -> std::sync::mpsc::Receiver<PickedFolder>>;

/// What the program picker answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickedExe {
    /// The full path of the program file the user picked.
    Chosen(std::path::PathBuf),
    Cancelled,
    /// The picker did not open, with the system's reason.
    Failed(String),
}

/// Opens the program picker, for adding a game by its program file; it starts in the folder the
/// user last picked a program from, in Program Files the first time. The answer arrives on the
/// receiver and repaints the context. The app passes [`pick_exe`]; tests pass a fake, so no dialog
/// opens in a test.
pub type PickExe = Box<dyn Fn(&egui::Context) -> std::sync::mpsc::Receiver<PickedExe>>;

/// What the picture picker answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickedPicture {
    /// The full path of the picture file the user picked.
    Chosen(std::path::PathBuf),
    Cancelled,
    /// The picker did not open, with the system's reason.
    Failed(String),
}

/// Opens the picture picker, for a game's own picture and one over a clip (JPEG or PNG). The answer arrives on the
/// receiver and repaints the context. The app passes [`pick_picture`]; tests pass a fake, so no
/// dialog opens in a test.
pub type PickPicture = Rc<dyn Fn(&egui::Context) -> std::sync::mpsc::Receiver<PickedPicture>>;

/// What the add-on picker answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickedPackage {
    /// The full path of the file: a package in one file, or the description in a package's folder.
    Chosen(std::path::PathBuf),
    Cancelled,
    /// The picker did not open, with the system's reason.
    Failed(String),
}

/// Opens the add-on picker. The answer arrives on the receiver and repaints the context. The app
/// passes [`pick_package`]; tests pass a fake, so no dialog opens in a test.
pub type PickPackage = Box<dyn Fn(&egui::Context) -> std::sync::mpsc::Receiver<PickedPackage>>;

/// Whether the window is focused and shown; unknown counts as active.
pub fn is_window_active(viewport: &egui::ViewportInfo) -> bool {
    viewport.focused.unwrap_or(true) && viewport.visible().unwrap_or(true)
}

/// Opens `folder` in Explorer through the shell (`windows::explorer`); fails at once when the
/// folder is gone. Nothing waits for Explorer.
pub fn open_folder(folder: &Path) -> std::io::Result<()> {
    windows::explorer::open(folder)
}

/// Opens the web page `address` in the default browser through the shell
/// (`windows::explorer::open_link`); fails at once for anything but a plain `https://` address.
/// Nothing waits for the browser, and the app itself sends nothing.
///
/// In a test build (`test-support`) no browser opens: a plain address is kept on the calling
/// thread instead (`opened_links`; the walkthroughs drive the app on the test's thread), or
/// refused while `refuse_links` says so.
pub fn open_link(address: &str) -> std::io::Result<()> {
    windows::explorer::open_link(address)
}

#[cfg(any(test, feature = "test-support"))]
pub use windows::explorer::{opened_links, refuse_links};

/// A toast's "Open folder": opens `folder` in Explorer ([`open_folder`]) when the user takes it,
/// and fails then when the folder is gone. The toasts' model makes no system call itself, so the
/// action is built here.
pub fn open_folder_action(folder: impl Into<PathBuf>) -> ToastAction {
    let folder = folder.into();
    ToastAction::fallible(icons::FOLDER_OPEN, text!("open_folder"), move |_| open_folder(&folder))
}

/// Opens the folder of `file` in Explorer with the file selected ("Show in folder"), through the
/// shell (`windows::explorer`); fails at once when the file is gone.
pub fn show_in_folder(file: &Path) -> std::io::Result<()> {
    windows::explorer::show(file)
}

/// Opens `folder` in one Explorer window with every one of `files` that stands in it selected (a
/// batch of exports), through the shell (`windows::explorer`); fails at once when the folder is
/// gone or none of the files is in it.
pub fn show_selected(folder: &Path, files: &[PathBuf]) -> std::io::Result<()> {
    windows::explorer::show_selected(folder, files)
}
