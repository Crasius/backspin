//! What left the tree the desktop composes the window of, until the desktop is done with it
//! ([`Leaving`]).
//!
//! **Why.** While a thread lets go of a chain right after the commit that took it out of the tree, the
//! desktop waits: every window of the PC. It is a fraction of a millisecond, unless the thread loses its
//! processor in the middle. Then the desktop stood for 207 ms where the processor was gone for 200, and
//! for 14 s where the thread was below all the other work of a full PC \[measured\]. So:
//!
//! - **It goes after the desktop is done** with the commit, never before.
//! - **It goes before all others get a turn** (`bsp_gpu::Turn`). Whoever has a chain last lets go of it that
//!   way, on whatever thread ([`Swift`]). Making a chain, giving it another size and the commit are done so
//!   too, as a precaution: the desktop did not wait for one of them alone where it was measured.
//! - **The window does not wait for it.** A thread of its own does, which ends with it.
//!
//! **Bound:** what left with each of the last few commits, until the desktop took them: a picture or two of the
//! display. One that is off takes none, and no frame is drawn for it either. **At rest** nothing.

use std::ops::Deref;

use bsp_gpu::Turn;

use crate::error::DrawError;

/// Who composes a tree.
pub(crate) trait Desk: Clone + Send + 'static {
    /// Lets the desktop take what changed in the tree since the last time.
    fn commit(&self) -> Result<(), DrawError>;
    /// Blocks until the desktop took the last [`Self::commit`].
    fn arrive(&self) -> Result<(), DrawError>;
}

/// What left the tree since the last commit (module doc).
pub(crate) struct Leaving<P>(Vec<P>);

impl<P> Default for Leaving<P> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<P: Send + 'static> Leaving<P> {
    /// `gone` is in the tree until the next [`Self::commit`].
    pub(crate) fn add(&mut self, gone: impl IntoIterator<Item = P>) {
        self.0.extend(gone);
    }

    /// Has `desk` take the tree, and lets go of what left it once that is done. When the desktop refuses,
    /// it stays for the next time.
    pub(crate) fn commit(&mut self, desk: &impl Desk) -> Result<(), DrawError> {
        let turn = Turn::before_others();
        desk.commit()?;
        drop(turn);
        if self.0.is_empty() {
            return Ok(());
        }
        let (gone, desk) = (std::mem::take(&mut self.0), desk.clone());
        let begun = std::thread::Builder::new()
            .name("ui-leaving".to_owned())
            .spawn(move || let_go(gone, &desk));
        if let Err(why) = begun {
            // It went with the thread's work, which nobody took.
            tracing::warn!("no thread waited for the desktop: {why}");
        }
        Ok(())
    }
}

fn let_go<P>(gone: Vec<P>, desk: &impl Desk) {
    let _turn = Turn::before_others();
    if let Err(why) = desk.arrive() {
        // Its device is gone, and with it what the desktop had of the tree.
        tracing::debug!("the desktop does not say when it is done: {why}");
    }
    drop(gone);
}

/// Something whose end the desktop may wait for: whoever has it last lets go of it before all others get
/// a turn (module doc).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Swift<T>(Option<T>);

impl<T> Swift<T> {
    pub(crate) fn new(own: T) -> Self {
        Self(Some(own))
    }
}

impl<T> Deref for Swift<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.as_ref().expect("it is there until it drops")
    }
}

impl<T> Drop for Swift<T> {
    fn drop(&mut self) {
        let _turn = Turn::before_others();
        drop(self.0.take());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};

    use super::*;

    /// `THREAD_PRIORITY_TIME_CRITICAL`.
    const FIRST: i32 = 15;

    /// What was done, and at which priority.
    type Done = (&'static str, i32);

    /// A desktop that is done with a commit when the test says so.
    #[derive(Clone)]
    struct Slow {
        tell: Sender<Done>,
        is_done: Arc<Mutex<Receiver<()>>>,
        refuses: bool,
    }

    impl Desk for Slow {
        fn commit(&self) -> Result<(), DrawError> {
            if self.refuses {
                return Err(DrawError::Missing("a desktop"));
            }
            say(&self.tell, "commit");
            Ok(())
        }

        fn arrive(&self) -> Result<(), DrawError> {
            hear(&self.is_done);
            say(&self.tell, "done");
            Ok(())
        }
    }

    struct Picture(Sender<Done>);

    impl Drop for Picture {
        fn drop(&mut self) {
            say(&self.0, "let go");
        }
    }

    fn say(tell: &Sender<Done>, what: &'static str) {
        tell.send((what, Turn::now())).expect("the test listens");
    }

    fn hear(done: &Mutex<Receiver<()>>) {
        done.lock().expect("one waits").recv().expect("the test says so");
    }

    /// Regression: the window let go of its old chain right after the commit, and every window of the PC
    /// stood still for as long as its thread got no processor.
    #[test]
    fn what_left_the_tree_goes_after_the_desktop_is_done_and_the_window_waits_for_neither() {
        let ((tell, told), (done, is_done)) = (channel(), channel());
        let is_done = Arc::new(Mutex::new(is_done));
        let desk = Slow { tell: tell.clone(), is_done, refuses: false };
        let mut leaving = Leaving::default();
        leaving.add([Picture(tell)]);
        let refused = leaving.commit(&Slow { refuses: true, ..desk.clone() });
        assert!(refused.is_err());
        assert_eq!(told.try_recv().ok(), None, "it is still in the tree the desktop has");
        leaving.commit(&desk).expect("the desktop takes it");
        // The window's thread is here again while the desktop still works on the commit.
        assert_eq!(told.recv(), Ok(("commit", FIRST)));
        assert_eq!(told.try_recv().ok(), None);
        done.send(()).expect("one waits for the desktop");
        assert_eq!([told.recv(), told.recv()], [Ok(("done", FIRST)), Ok(("let go", FIRST))]);
        assert_eq!(Turn::now(), 0, "the window's thread is where it was");
    }

    #[test]
    fn a_commit_that_nothing_left_with_needs_no_thread() {
        let ((tell, told), (_done, is_done)) = (channel(), channel::<()>());
        let desk = Slow { tell, is_done: Arc::new(Mutex::new(is_done)), refuses: false };
        Leaving::<Picture>::default().commit(&desk).expect("the desktop takes it");
        drop(desk);
        assert_eq!(told.iter().collect::<Vec<_>>(), [("commit", FIRST)]);
    }

    /// A player's thread has the chain of a film last when the page let go of it before.
    #[test]
    fn whoever_has_a_chain_last_lets_go_of_it_before_all_others() {
        let (tell, told) = channel();
        let (page, player) = {
            let own = Arc::new(Swift::new(Picture(tell)));
            (Arc::clone(&own), own)
        };
        drop(page);
        assert_eq!(told.try_recv().ok(), None);
        let thread = std::thread::spawn(move || {
            drop(player);
            Turn::now()
        });
        assert_eq!(told.recv(), Ok(("let go", FIRST)));
        assert_eq!(thread.join().ok(), Some(0));
    }
}
