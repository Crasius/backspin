//! Pictures of a kittest harness (rule ui, Acceptance): when the variable [`VAR`] names a folder,
//! [`save`] draws the harness's last frame with the window's own painter (`ui_shell`) on Windows'
//! software renderer and writes it there as `<name>.png`; without it, [`save`] does nothing, so the
//! tests that call it run as usual. Shots are for people to look at; kittest's assertions stay the
//! proof of behaviour, and the shots go to `tmp/`, never into the repository.
//!
//! ```text
//! BSP_SHOTS=$PWD/tmp/shots cargo test -p ui-widgets gallery
//! ```
//!
//! The harness's pixels per point stay as built (1 by default), so a harness of 1440 by 900 gives a
//! PNG of 1440 by 900: the page head is the window's title bar, so a page draws from the window's
//! top. No graphics card takes part, so the pictures are the same on every PC and tests draw them
//! beside each other.

use std::path::{Path, PathBuf};

use egui_kittest::Harness;

/// The variable that switches the shots on: the folder they go to.
pub const VAR: &str = "BSP_SHOTS";

/// Draws `harness`'s last frame to `<BSP_SHOTS>/<name>.png`: its path, or `None` when [`VAR`] is
/// not set.
///
/// # Errors
///
/// Why the folder could not be made, the frame not drawn or the file not written.
pub fn save<S>(harness: &Harness<'_, S>, name: &str) -> Result<Option<PathBuf>, String> {
    let Some(folder) = std::env::var_os(VAR) else { return Ok(None) };
    write(harness, Path::new(&folder), name).map(Some)
}

/// Draws `harness`'s last frame to `<folder>/<name>.png`; its path. The harness's context was set up
/// with [`super::install`].
///
/// # Errors
///
/// Why the folder could not be made, the frame not drawn or the file not written.
pub fn write<S>(harness: &Harness<'_, S>, folder: &Path, name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("make the shots folder {}: {error}", folder.display()))?;
    let shot = ui_shell::test_support::shot(harness)
        .map_err(|error| format!("draw the shot {name}: {error}"))?;
    let path = folder.join(format!("{name}.png"));
    let [width, height] = shot.size;
    image::save_buffer(&path, &shot.pixels, width, height, image::ColorType::Rgba8)
        .map_err(|error| format!("write {}: {error}", path.display()))?;
    Ok(path)
}
