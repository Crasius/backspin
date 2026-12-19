//! Offscreen screenshots of a kittest harness (rule ui, Acceptance): when the variable [`VAR`]
//! names a folder, [`save`] renders the harness's last frame on the GPU with egui's wgpu renderer
//! and writes it there as `<name>.png`; without it, [`save`] does nothing, so the tests that call
//! it run as usual and no ordinary test run needs a GPU. Shots are for people to look at; kittest's
//! assertions stay the proof of behaviour, and the shots go to `tmp/`, never into the repository.
//!
//! ```text
//! BSP_SHOTS=$PWD/tmp/shots cargo test -p ui-widgets gallery
//! ```
//!
//! The harness's pixels per point stay as built (1 by default), so a harness of 1440 by 900 gives a
//! PNG of 1440 by 900: the page head is the window's title bar, so a page draws from the window's
//! top. The pointer arrow kittest paints over its renders at the last pointer position is switched
//! off: a shot shows none, and a test that clicked the gear left it standing in the Settings head.
//!
//! **One renderer at a time.** Two test threads that rendered shots at once crashed the test
//! process with an access violation in wgpu, twice. A harness's renderer, once its first render
//! made it, also takes every later frame's texture uploads and frees its device when the harness
//! drops, so a lock around the render alone is not enough: the first shot a test thread takes holds
//! a process-wide lock until that thread ends, which libtest's thread per test makes the end of the
//! test, after its harnesses dropped. Shot tests of one process therefore run one after another
//! whatever `--test-threads` says; the other tests run beside them as usual, since they never
//! render.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use egui_kittest::Harness;

/// The variable that switches the shots on: the folder they go to.
pub const VAR: &str = "BSP_SHOTS";

/// The process-wide renderer lock (module doc, One renderer at a time).
static RENDERER: Mutex<()> = Mutex::new(());

thread_local! {
    /// This thread's hold on [`RENDERER`], from its first shot until the thread ends.
    static HELD: RefCell<Option<MutexGuard<'static, ()>>> = const { RefCell::new(None) };
}

/// Renders `harness`'s last frame to `<BSP_SHOTS>/<name>.png`: its path, or `None` when [`VAR`]
/// is not set.
///
/// # Errors
///
/// Why the folder could not be made, the frame not rendered or the file not written.
pub fn save<S>(harness: &mut Harness<'_, S>, name: &str) -> Result<Option<PathBuf>, String> {
    let Some(folder) = std::env::var_os(VAR) else { return Ok(None) };
    write(harness, Path::new(&folder), name).map(Some)
}

/// Renders `harness`'s last frame to `<folder>/<name>.png` without kittest's pointer arrow (module
/// doc), holding the renderer lock from then on; its path.
///
/// # Errors
///
/// Why the folder could not be made, the frame not rendered or the file not written.
pub fn write<S>(
    harness: &mut Harness<'_, S>,
    folder: &Path,
    name: &str,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("make the shots folder {}: {error}", folder.display()))?;
    hold_renderer();
    harness.set_render_cursor(false);
    let image = harness.render().map_err(|error| format!("render the shot {name}: {error}"))?;
    let path = folder.join(format!("{name}.png"));
    image.save(&path).map_err(|error| format!("write {}: {error}", path.display()))?;
    Ok(path)
}

/// Takes the renderer lock for the rest of this thread unless the thread holds it already. A
/// test that panicked while holding it poisoned nothing it guards (the lock guards no data), so
/// a poisoned lock is taken as it is.
fn hold_renderer() {
    HELD.with(|held| {
        let mut held = held.borrow_mut();
        if held.is_none() {
            *held = Some(RENDERER.lock().unwrap_or_else(PoisonError::into_inner));
        }
    });
}

#[cfg(test)]
mod tests {
    use std::sync::TryLockError;
    use std::sync::mpsc;

    use super::{RENDERER, hold_renderer};

    #[test]
    fn a_thread_holds_the_renderer_from_its_first_shot_until_it_ends() {
        let (held, wait) = mpsc::channel();
        let (finish, finished) = mpsc::channel::<()>();
        let shooter = std::thread::spawn(move || {
            hold_renderer();
            hold_renderer();
            held.send(()).expect("the test waits");
            finished.recv().expect("the test says when");
        });
        wait.recv().expect("the shooter holds the lock");
        let other =
            std::thread::spawn(|| matches!(RENDERER.try_lock(), Err(TryLockError::WouldBlock)));
        assert!(other.join().expect("no panic"), "another thread waits while the shooter lives");
        finish.send(()).expect("the shooter waits");
        shooter.join().expect("a second hold on the same thread does not deadlock");
        let after = std::thread::spawn(|| RENDERER.try_lock().is_ok());
        assert!(after.join().expect("no panic"), "the lock is free once the thread ended");
    }
}
