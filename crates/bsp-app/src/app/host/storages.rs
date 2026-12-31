//! The add-ons of the host that keep clips elsewhere, for the rest of the app
//! (`crate::app::addons`): whether each is on, has a place and runs.

use backspin_contract::link::{AddonState, Condition};

use crate::app::App;
use crate::app::addons::{Standing, Storage};

/// Hands on the storages once the host told of them.
pub(super) fn follow(app: &mut App) {
    if !app.host.places.is_known() {
        return;
    }
    let storages = app.host.places.addons().iter().filter_map(storage).collect();
    app.follow_storages(storages);
}

fn storage(addon: &AddonState) -> Option<Storage> {
    let standing = match (&addon.condition, addon.is_on) {
        // Nobody can switch it on: it is no place to pick.
        (Condition::Cannot(_), false) => return None,
        (_, false) => Standing::Off,
        // Its engine goes on while the add-on rests, so the clips there still play.
        (_, true) if addon.storage.is_some() && addon.rests.is_some() => Standing::On,
        (Condition::Cannot(_), true) => Standing::Broken,
        (_, true) if addon.storage.is_some() => Standing::On,
        (_, true) => Standing::Unset,
    };
    Storage::of(&addon.package, standing)
}
