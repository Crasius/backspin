//! A delete of several clips, over the writes that carry it out one by one: which clips have not
//! settled yet and how many went. One toast says how many once none waits. A clip whose copy goes
//! first ([`crate::AddonAsk::then_delete`]) waits here from the start, so the toast counts it too;
//! a second delete meanwhile joins the first.

use bsp_i18n::t;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::library::{self, Trigger};
use ui_theme::toasts::Toasts;

use crate::logic::Model;

#[derive(Default)]
pub(super) struct Batch {
    waiting: Vec<ClipId>,
    went: usize,
}

impl Batch {
    pub fn add(&mut self, clips: Vec<ClipId>) {
        for clip in clips {
            if !self.holds(clip) {
                self.waiting.push(clip);
            }
        }
    }

    pub fn holds(&self, clip: ClipId) -> bool {
        self.waiting.contains(&clip)
    }

    /// A clip settled: it `went`, or it stayed and something said why.
    pub fn settle(&mut self, clip: ClipId, went: bool, (toasts, now): (&mut Toasts, f64)) {
        if !self.holds(clip) {
            return;
        }
        self.waiting.retain(|waiting| *waiting != clip);
        self.went += usize::from(went);
        if !self.waiting.is_empty() {
            return;
        }
        let count = std::mem::take(&mut self.went);
        if count > 0 {
            toasts.success(now, t!("deleted.many", count), None);
        }
    }
}

/// The one summary line of a selection's delete (bsp-store's module doc, Log); the clips follow one
/// by one with [`Trigger::OwnerSelection`].
pub(super) fn log(model: &Model, clips: &[ClipId]) {
    let size = clips
        .iter()
        .filter_map(|&id| model.entry(id))
        .fold(ByteSize::ZERO, |sum, entry| sum.saturating_add(entry.size));
    library::log_delete_summary(clips.len(), size, Trigger::Owner);
}
