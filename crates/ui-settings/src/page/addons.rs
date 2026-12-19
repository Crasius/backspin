//! The add-ons' switches, which the app's Add-ons page draws.

use bsp_model::addon::AddonId;

use super::SettingsPage;
use crate::logic::fields::Field;
use crate::save::When;

/// Switches add-on `id` on or off; saved at once, and only when it changes.
pub(super) fn set(settings: &mut SettingsPage, id: AddonId, enabled: bool, now: f64) {
    if settings.draft.addons.enabled(id.as_str()) != enabled {
        settings.draft.addons.set_enabled(id, enabled);
        settings.commit(Field::Addons, When::Now, now);
    }
}
