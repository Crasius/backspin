//! What the board, the folders and the montage have in common: what is picked in a list, and
//! putting things in another place of it.

use backspin::prelude::*;

/// The ids that are picked, as in a file manager: a click picks one, Ctrl adds or takes away one,
/// Shift picks everything up to there.
#[derive(Clone, Default)]
pub struct Selection {
    pub ids: Vec<String>,
    /// Where a click with Shift starts from: the last one that was clicked without it.
    anchor: Option<String>,
}

impl Selection {
    pub fn only(id: &str) -> Self {
        Self { ids: vec![id.to_owned()], anchor: Some(id.to_owned()) }
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|picked_id| picked_id == id)
    }

    pub fn toggle(&mut self, id: &str) {
        if self.contains(id) {
            self.remove(id);
        } else {
            self.ids.push(id.to_owned());
        }
        self.anchor = Some(id.to_owned());
    }

    /// Picks everything between the anchor and `id`. `ids_in_order` is the whole list as it stands.
    pub fn extend_to(&mut self, id: &str, ids_in_order: &[String]) {
        let position_of = |wanted: &str| ids_in_order.iter().position(|id| id == wanted);
        let anchor = self.anchor.as_deref().unwrap_or(id);
        let from = position_of(anchor).unwrap_or(0);
        let to = position_of(id).unwrap_or(from);
        self.ids = ids_in_order[from.min(to)..=from.max(to)].to_vec();
    }

    pub fn remove(&mut self, id: &str) {
        self.ids.retain(|picked_id| picked_id != id);
    }
}

pub fn is_carried(carried: &Carried, id: &str) -> bool {
    carried.all().any(|carried_id| carried_id == id)
}

/// Puts `moved` before or after the target, as `spot` says; last when there is no target.
pub fn insert_beside<T>(
    list: &mut Vec<T>,
    moved: Vec<T>,
    spot: Spot,
    is_target: impl Fn(&T) -> bool,
) {
    let position = match list.iter().position(is_target) {
        Some(target) if spot == Spot::After => target + 1,
        Some(target) => target,
        None => list.len(),
    };
    list.splice(position..position, moved);
}
