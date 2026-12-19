//! Undo and redo of an overlay editing visit: one rule for the whole editor is that a change
//! applies at once and is saved when the pointer comes up, so taking a change back is Ctrl+Z (and
//! the head's Undo), not a Cancel.
//!
//! - **One step per gesture.** The caller hands [`History::track`] what it edits as it was at the
//!   frame's start and as it is now, and whether a pointer button is down. The first frame that
//!   changes something opens a step with the state before it; the step closes when the pointer
//!   is up, so a drag, a slider's pull or a scrub of the backdrop's strip is one step however
//!   many frames it lasts, and a click or a key press is one step at once.
//! - **Bounded.** At most [`MOST`] steps are kept (ours); the oldest goes first. A new step
//!   drops what could be redone.
//! - **Whose state.** The caller chooses `S`: the settings' page keeps the overlays and the
//!   backdrops, so a backdrop's choice is taken back like a part's move.

use std::collections::VecDeque;

/// The most steps kept (ours: a visit's worth of edits, a few overlays' size).
pub const MOST: usize = 50;

/// The steps of one visit (module doc).
#[derive(Clone, Debug)]
pub struct History<S> {
    undo: VecDeque<S>,
    redo: Vec<S>,
    /// The state before the gesture that is still going on.
    open: Option<S>,
}

impl<S> Default for History<S> {
    fn default() -> Self {
        Self { undo: VecDeque::new(), redo: Vec::new(), open: None }
    }
}

impl<S: Clone + PartialEq> History<S> {
    /// Notes one frame: `start` as the frame began, `now` as it ends, `is_held` while a pointer
    /// button is down (module doc, One step per gesture).
    pub fn track(&mut self, start: &S, now: &S, is_held: bool) {
        if self.open.is_none() && start != now {
            self.open = Some(start.clone());
        }
        if is_held {
            return;
        }
        if let Some(open) = self.open.take()
            && open != *now
        {
            self.push(open);
            self.redo.clear();
        }
    }

    /// Takes the last step back: the state to show in place of `now`, which redo brings back.
    pub fn undo(&mut self, now: S) -> Option<S> {
        let back = self.undo.pop_back()?;
        self.redo.push(now);
        Some(back)
    }

    /// Does the step taken back last again: the state to show in place of `now`.
    pub fn redo(&mut self, now: S) -> Option<S> {
        let again = self.redo.pop()?;
        self.push(now);
        Some(again)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn push(&mut self, step: S) {
        if self.undo.len() == MOST {
            self.undo.pop_front();
        }
        self.undo.push_back(step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drag over three frames is one step; a click is one at once; undo and redo walk them.
    #[test]
    fn a_gesture_is_one_step_and_undo_and_redo_walk_the_steps() {
        let mut history = History::default();
        history.track(&0, &1, true);
        history.track(&1, &2, true);
        history.track(&2, &3, false);
        history.track(&3, &4, false);
        assert!(history.can_undo() && !history.can_redo());
        assert_eq!(history.undo(4), Some(3), "the click");
        assert_eq!(history.undo(3), Some(0), "the whole drag");
        assert_eq!(history.undo(0), None);
        assert_eq!(history.redo(0), Some(3));
        assert_eq!(history.redo(3), Some(4));
        assert!(!history.can_redo());
    }

    /// A new step drops what could be redone; a gesture that ends where it began is no step.
    #[test]
    fn a_new_step_drops_the_redo_and_a_round_trip_is_none() {
        let mut history = History::default();
        history.track(&0, &1, false);
        assert_eq!(history.undo(1), Some(0));
        history.track(&0, &5, false);
        assert!(!history.can_redo(), "the step taken back is gone");
        history.track(&5, &6, true);
        history.track(&6, &5, false);
        assert_eq!(history.undo(5), Some(0), "the drag back to 5 left no step");
    }

    /// At most [`MOST`] steps stay; the oldest goes first.
    #[test]
    fn the_list_is_bounded() {
        let mut history = History::default();
        let last = u32::try_from(MOST).unwrap() + 10;
        for value in 0..last {
            history.track(&value, &(value + 1), false);
        }
        let mut now = last;
        let mut taken = 0;
        while let Some(back) = history.undo(now) {
            now = back;
            taken += 1;
        }
        assert_eq!(taken, MOST);
        assert_eq!(now, 10, "the ten oldest steps went");
    }
}
