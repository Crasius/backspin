//! The file names the executables ship under. Each process finds the others by their
//! names in its own folder, and the game watcher never takes one of them for a game.
//!
//! An add-on's program is named by its manifest and always starts with [`ADDON_PREFIX`],
//! so the game watcher knows every one of them without a list.
//!
//! Cargo cannot build the names with a space: rustc takes a binary's target name as its crate
//! name, which allows none. So the packages build `backspin.exe`, `backspin-recorder.exe` and,
//! for the add-ons, `backspin-addon-<id>.exe`, and the ship copies them to `dist/` under these
//! names and the names their manifests give (rule `rust`, Ship). The app's `backspin.exe`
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
/// What the file name of every add-on's program starts with (`bsp_addon::manifest::EXE_PREFIX`).
pub const ADDON_PREFIX: &str = bsp_addon::manifest::EXE_PREFIX;
