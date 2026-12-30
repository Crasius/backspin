//! The user's multi-selection on the Clips page: the clips chosen for an action on all of them, and
//! the anchor a range starts from. Pure data over the grid's order; no egui.
//!
//! - **Toggle** (Ctrl+click, the card's check, Space) adds or drops one clip and makes it the
//!   anchor.
//! - **Range** (Shift+click, Shift+arrows) selects every clip from the anchor to the clip in the
//!   order the user sees: that of the wall, which is the grid's sort and filter, each day's best clip
//!   first where it stands big (the wall's `Layout::reading_order`), or that of the lines an add-on
//!   shows ([`super::lines`]); it replaces the selection, or adds to it with Ctrl. The anchor stays,
//!   so a second Shift+click moves the range's far end.
//! - **What is shown decides:** [`Selection::keep_shown`] drops each clip the order no longer holds
//!   (deleted, gone from the disk, filtered out), so an action never reaches a clip the user cannot
//!   see. Clips that stay shown stay selected through a scroll, a refresh or a filter change.

use std::collections::BTreeSet;

use bsp_model::ids::ClipId;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    chosen: BTreeSet<ClipId>,
    anchor: Option<ClipId>,
    revision: u64,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.chosen.is_empty()
    }

    pub fn len(&self) -> usize {
        self.chosen.len()
    }

    pub fn contains(&self, clip: ClipId) -> bool {
        self.chosen.contains(&clip)
    }

    /// The clip a range starts from.
    pub fn anchor(&self) -> Option<ClipId> {
        self.anchor
    }

    /// Rises with every change of the chosen clips.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The chosen clips in `order`'s order.
    pub fn in_order<'o>(&'o self, order: &'o [ClipId]) -> impl Iterator<Item = ClipId> + 'o {
        order.iter().copied().filter(|clip| self.chosen.contains(clip))
    }

    /// Adds or drops `clip`; it becomes the anchor.
    pub fn toggle(&mut self, clip: ClipId) {
        if !self.chosen.remove(&clip) {
            self.chosen.insert(clip);
        }
        self.anchor = Some(clip);
        self.revision += 1;
    }

    /// Selects the clips from the anchor to `to` in `order` (module doc): instead of the
    /// selection, or added to it. Without an anchor in `order`, `to` is the anchor.
    pub fn range(&mut self, order: &[ClipId], to: ClipId, is_added: bool) {
        let Some(end) = order.iter().position(|clip| *clip == to) else {
            return;
        };
        let start = self
            .anchor
            .and_then(|anchor| order.iter().position(|clip| *clip == anchor))
            .unwrap_or(end);
        if !is_added {
            self.chosen.clear();
        }
        let (low, high) = (start.min(end), start.max(end));
        self.chosen.extend(order.iter().skip(low).take(high - low + 1).copied());
        if self.anchor.is_none_or(|anchor| !order.contains(&anchor)) {
            self.anchor = Some(to);
        }
        self.revision += 1;
    }

    /// Shift+arrow from `from` to `to`: the range from the anchor, or from `from` when there is
    /// none yet, replaces the selection.
    pub fn extend(&mut self, order: &[ClipId], from: ClipId, to: ClipId) {
        if self.anchor.is_none_or(|anchor| !order.contains(&anchor)) {
            self.anchor = Some(from);
        }
        self.range(order, to, false);
    }

    /// Every clip in `order`.
    pub fn all(&mut self, order: &[ClipId]) {
        self.chosen.extend(order.iter().copied());
        self.revision += 1;
    }

    pub fn clear(&mut self) {
        self.chosen.clear();
        self.anchor = None;
        self.revision += 1;
    }

    /// Drops every clip that `is_shown` says is not (module doc).
    pub fn keep_shown(&mut self, is_shown: impl Fn(ClipId) -> bool) {
        let before = self.chosen.len();
        self.chosen.retain(|clip| is_shown(*clip));
        self.revision += u64::from(self.chosen.len() != before);
        if self.chosen.is_empty() {
            self.anchor = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clips(ids: &[u128]) -> Vec<ClipId> {
        ids.iter().map(|id| ClipId::from_u128(*id)).collect()
    }

    fn chosen(selection: &Selection, order: &[ClipId]) -> Vec<ClipId> {
        selection.in_order(order).collect()
    }

    #[test]
    fn a_range_runs_from_the_anchor_in_the_order_shown() {
        // The order shown, newest first and filtered: 5 3 9 1 7.
        let order = clips(&[5, 3, 9, 1, 7]);
        let mut selection = Selection::default();
        selection.toggle(ClipId::from_u128(3));
        selection.range(&order, ClipId::from_u128(1), false);
        assert_eq!(chosen(&selection, &order), clips(&[3, 9, 1]));
        selection.range(&order, ClipId::from_u128(5), false);
        assert_eq!(
            chosen(&selection, &order),
            clips(&[5, 3]),
            "the far end moves, the anchor stays"
        );
        selection.toggle(ClipId::from_u128(7));
        selection.range(&order, ClipId::from_u128(9), true);
        assert_eq!(chosen(&selection, &order), clips(&[5, 3, 9, 1, 7]), "Ctrl adds the range");
    }

    #[test]
    fn a_range_without_an_anchor_starts_at_its_clip() {
        let order = clips(&[1, 2, 3]);
        let mut selection = Selection::default();
        selection.range(&order, ClipId::from_u128(2), false);
        assert_eq!(chosen(&selection, &order), clips(&[2]));
        selection.range(&order, ClipId::from_u128(3), false);
        assert_eq!(chosen(&selection, &order), clips(&[2, 3]));
    }
}
