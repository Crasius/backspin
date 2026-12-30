//! How this program behaves beside others ([`Stance`]), by the one rule of all of Backspin's
//! (`bsp_process`): beside a game it takes no core the game runs on and never goes first.
//!
//! The whole process changes at once, and only when a game begins or ends or a window comes or goes
//! (`core::outside`): no thread has to place itself, neither an add-on's nor one that reads the
//! library. It is no efficiency mode: at rest the host uses no processor time to save, and what it
//! does unseen, as an upload, shall not take longer.

use bsp_process::Processors;

/// What the host is to others right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stance {
    /// A game runs: below normal priority, on the recorder's processors.
    BesideGame,
    /// Nobody looks: below normal priority, anywhere.
    Unseen,
    /// The user waits for what a window shows: as any program.
    Seen,
}

/// Takes the stance whenever it is another one.
pub type Behave = Box<dyn FnMut(Stance) + Send>;

/// The one of this process, which begins unseen.
pub fn of_process() -> Behave {
    let processors = Processors::read();
    if let Err(error) = &processors {
        tracing::warn!("The host runs on every processor beside a game: {error}");
    }
    let mut is_beside_game = false;
    let mut behave = move |stance| {
        if let Err(error) = bsp_process::set_priority(stance != Stance::Seen) {
            tracing::warn!("The host keeps its priority: {error}");
        }
        let was = std::mem::replace(&mut is_beside_game, stance == Stance::BesideGame);
        if was != is_beside_game
            && let Ok(own) = &processors
            && let Err(error) = own.keep_process(is_beside_game)
        {
            tracing::warn!("The host keeps its processors: {error}");
        }
    };
    behave(Stance::Unseen);
    Box::new(behave)
}
