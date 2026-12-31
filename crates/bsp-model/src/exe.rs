//! The file names the executables ship under. Each process finds the others by their
//! names in its own folder, and the game watcher never takes one of them for a game.
//!
//! Every program of ours but the app starts with [`PREFIX`], those of the add-ons before Backspin 2
//! too, so the game watcher knows each of them without a list.
//!
//! Cargo cannot build the names with a space: rustc takes a binary's target name as its crate
//! name, which allows none. So the packages build `backspin.exe`, `backspin-recorder.exe` and
//! so on, and the ship copies them to `dist/` under these names (rule `rust`, Ship). The app's `backspin.exe`
//! differs from [`APP`] only in case, which Windows ignores, so the copy only gives it the
//! shipped spelling; a process started from `target/` finds none of the programs with a space.

/// The app: the library, the editor and the settings (`bsp-app`).
pub const APP: &str = "Backspin.exe";
/// The recorder: the tray, the hotkeys and the replay buffer (`bsp-recorder`).
pub const RECORDER: &str = "Backspin Recorder.exe";
/// The add-on host (`bsp-host`), which runs the add-ons of the platform.
pub const HOST: &str = "Backspin Host.exe";
/// Compiles an add-on's code for the host (`bsp-addon-compile`).
pub const ADDON_COMPILER: &str = "Backspin Add-on Compiler.exe";
/// The setup, whose copy stays beside the programs it installed; the portable folder has none.
pub const SETUP: &str = "Backspin Setup.exe";
/// What the file name of every program of ours but [`APP`] starts with.
pub const PREFIX: &str = "Backspin ";
