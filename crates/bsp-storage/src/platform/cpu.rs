//! Where a storage's work threads run (PL-07; `docs/architecture.md`, Cloud, While a game
//! runs): [`NetworkThreads`] keeps a thread that talks to the storage's remote side (a fetch for
//! the player, an upload) below normal priority and, while the recorder reports a game, on the
//! processors the recorder uses, so the work never takes a core the game runs on.
//!
//! - **The recorder's processors** are those of the one rule (`bsp_process::choose_cpu_sets`), read
//!   from the topology once.
//! - **Per thread, on change.** The thread asks before each block
//!   ([`NetworkThreads::place_current`]); the priority is set once and the CPU sets
//!   (`SetThreadSelectedCpuSets`) only when the game's state changed since its last ask, so
//!   the ask costs one atomic load otherwise. Without a game the thread runs anywhere again.
//! - A call that fails leaves the thread where it was: placement is a courtesy to the game,
//!   never a condition of the work.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadSelectedCpuSets};

thread_local! {
    /// The game state this thread was placed for last; `None` before its first ask.
    static PLACED_FOR: Cell<Option<bool>> = const { Cell::new(None) };
}

/// The placement of a storage's work threads (module doc).
#[derive(Debug, Default)]
pub struct NetworkThreads {
    game: AtomicBool,
    /// The CPU set ids of the recorder's processors; empty where it runs unrestricted.
    recorder_sets: OnceLock<Vec<u32>>,
}

impl NetworkThreads {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the recorder reports a game now; the storage tells it on every report.
    pub fn set_game(&self, running: bool) {
        self.game.store(running, Ordering::Relaxed);
    }

    /// Places the calling thread (module doc, Per thread, on change).
    pub fn place_current(&self) {
        self.place(|sets| {
            // A thread that could not be placed stays where it was (module doc).
            let _unplaced = select_cpu_sets(sets);
        });
    }

    /// The game state the calling thread was placed for last.
    #[cfg(test)]
    pub fn placed_for() -> Option<bool> {
        PLACED_FOR.get()
    }

    /// [`Self::place_current`]; `select` takes the CPU sets the thread gets, none for anywhere.
    fn place(&self, select: impl FnOnce(&[u32])) {
        let game = self.game.load(Ordering::Relaxed);
        let placed_for = PLACED_FOR.get();
        if placed_for == Some(game) {
            return;
        }
        if placed_for.is_none()
            && let Err(error) = super::lower_thread_priority()
        {
            tracing::debug!("a work thread keeps its priority: {error}");
        }
        let sets = self.recorder_sets.get_or_init(recorder_sets);
        // A thread that was never restricted has nothing to lift.
        if game && !sets.is_empty() {
            select(sets);
        } else if placed_for == Some(true) {
            select(&[]);
        }
        PLACED_FOR.set(Some(game));
    }
}

/// The recorder's processors (module doc); empty for no restriction, also where Windows does not
/// tell.
fn recorder_sets() -> Vec<u32> {
    let processors = bsp_process::Processors::read();
    processors.map(|own| own.ids().to_vec()).unwrap_or_default()
}

/// Selects `ids` for the calling thread; none lifts the selection.
fn select_cpu_sets(ids: &[u32]) -> std::io::Result<()> {
    // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
    let thread = unsafe { GetCurrentThread() };
    let count = u32::try_from(ids.len()).unwrap_or(0);
    let first = if ids.is_empty() { std::ptr::null() } else { ids.as_ptr() };
    // SAFETY: `first` points to `count` ids that live through the call, or is null with a
    // count of 0, which the call documents as "lift the selection"; it changes the calling
    // thread only.
    let selected = unsafe { SetThreadSelectedCpuSets(thread, first, count) };
    if selected == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Threading::{GetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

    use super::*;

    /// Checks what the thread asks of Windows and that Windows takes it, not what is selected
    /// afterwards: a host tool that places threads itself may change that at any moment.
    #[test]
    fn a_network_thread_runs_below_normal_and_on_the_recorders_processors_while_a_game_runs() {
        let threads = NetworkThreads::new();
        let on_recorder = recorder_sets();
        println!("observed: {} CPU sets are the recorder's", on_recorder.len());
        // The CPU sets one ask selects; `None` when it leaves them alone.
        let ask = || {
            let mut asked = None;
            threads.place(|sets| {
                select_cpu_sets(sets).expect("Windows takes the CPU sets");
                asked = Some(sets.to_vec());
            });
            asked
        };
        // Where every processor is the recorder's there is nothing to select.
        let restricted = !on_recorder.is_empty();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert_eq!(ask(), None, "no game: anywhere");
                // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
                let thread = unsafe { GetCurrentThread() };
                // SAFETY: reads the priority of the calling thread.
                let priority = unsafe { GetThreadPriority(thread) };
                assert_eq!(priority, THREAD_PRIORITY_BELOW_NORMAL);
                threads.set_game(true);
                let on_game = restricted.then(|| on_recorder.clone());
                assert_eq!(ask(), on_game, "a game: the recorder's processors");
                assert_eq!(ask(), None, "placed already");
                threads.set_game(false);
                assert_eq!(ask(), Some(Vec::new()), "the game ended: anywhere again");
            });
        });
    }
}
