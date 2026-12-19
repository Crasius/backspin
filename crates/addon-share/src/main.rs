//! `Backspin Share.exe`: the network share add-on's program ([`addon_share::run`]). It has
//! no window and no tray icon; what it does shows in the app, and its log lies under the local
//! folder.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    addon_share::run()
}
