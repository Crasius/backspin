//! Whether the user brought the pointer to where it stands (UM-02).
//!
//! Windows tells a window where the pointer is as soon as the window comes to lie under it: at a
//! start, or when a window that covered it goes. Nobody moved the pointer then, yet egui has a
//! position, and a tile there would count a rest: its clip loads ahead and its preview plays, which
//! opens two decoders (about 480 MB of private bytes while they live) for a clip nobody looked at.
//! So the library counts a rest only once the pointer has come by the user's hand: it moved,
//! pressed or scrolled since egui first saw it. A pointer that leaves the window starts over.

use egui::{Context, Vec2};

/// One pass of pointer input, as [`PointerWatch`] reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Seen {
    /// The pointer is over the window.
    is_there: bool,
    /// It moved since the pass before. The first position after it was gone is no move.
    has_moved: bool,
    /// A button is down or the wheel turned.
    is_used: bool,
}

/// The pointer's state across passes (module doc).
#[derive(Debug, Default)]
pub(super) struct PointerWatch {
    has_come: bool,
}

impl PointerWatch {
    /// Whether the user brought the pointer to where it stands, as of the last pass.
    pub(super) fn has_come(&self) -> bool {
        self.has_come
    }

    /// Takes this pass's input, once per pass.
    pub(super) fn update(&mut self, ctx: &Context) {
        let seen = ctx.input(|input| {
            let pointer = &input.pointer;
            Seen {
                is_there: pointer.latest_pos().is_some(),
                has_moved: pointer.delta() != Vec2::ZERO,
                is_used: pointer.any_down() || input.smooth_scroll_delta != Vec2::ZERO,
            }
        });
        self.observe(seen);
    }

    fn observe(&mut self, seen: Seen) -> bool {
        self.has_come = seen.is_there && (self.has_come || seen.has_moved || seen.is_used);
        self.has_come
    }
}

#[cfg(test)]
mod tests {
    use super::{PointerWatch, Seen};

    #[test]
    fn a_pointer_counts_once_it_moved_pressed_or_scrolled_and_starts_over_when_it_left() {
        let there = Seen { is_there: true, ..Seen::default() };
        let moved = Seen { has_moved: true, ..there };
        let used = Seen { is_used: true, ..there };
        let mut watch = PointerWatch::default();
        assert!(!watch.observe(Seen::default()), "no pointer");
        assert!(!watch.observe(there), "the window came to lie under it");
        assert!(!watch.observe(there), "and it still has not moved");
        assert!(watch.observe(moved));
        assert!(watch.observe(there), "a pointer that came stays so while it rests");
        assert!(!watch.observe(Seen::default()), "it left the window");
        assert!(!watch.observe(there), "and starts over");
        assert!(watch.observe(used), "a press or the wheel is the user's hand too");
        assert!(!watch.observe(Seen { is_there: false, ..moved }), "gone in the pass it moved");
    }
}
