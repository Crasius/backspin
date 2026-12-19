//! What the base stores about add-ons: an add-on's id and its switch. Everything else
//! of an add-on lives with the add-on: its manifest in its package folder, its own settings
//! and state in its data folder (`bsp_store::AppPaths::addon_dir`), written only by itself.
//!
//! **Off by default.** An add-on is installed when its folder is there and enabled only when
//! the user switched it on ([`AddonSettings`], `addons.<id>.enabled` in `settings.json`). A
//! settings file without the section, every file before add-ons, reads as all of them off.
//! With every add-on off, no add-on connects.
//!
//! **A file from before add-ons** carried the cloud module's switch as `cloud.enabled`.
//! `bsp_store::settings_file` reads it as the switch of [`CLOUD_S3`], so the user's
//! uploads go on after the update; the rest of that section is the add-on's to read.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// The id of the add-on that carries what the cloud module was: S3-compatible storage. Old
/// sidecars' copies and the old settings' switch are read as this add-on's.
pub const CLOUD_S3: &str = "cloud-s3";

/// An add-on's id: the name of its folder, the key of its switch, of its entries in a
/// sidecar's copies and of its pipe. Kebab-case, as the contract spells an id
/// (`bsp_addon::is_id`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AddonId(String);

impl AddonId {
    /// The id spelt as given, or `None` when it is not spelt as an id.
    pub fn new(id: &str) -> Option<Self> {
        bsp_addon::is_id(id).then(|| Self(id.to_owned()))
    }

    /// [`CLOUD_S3`] as an id.
    pub fn cloud_s3() -> Self {
        Self(CLOUD_S3.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the id is one [`AddonId::new`] accepts: a hand-edited file may hold any text.
    pub fn is_valid(&self) -> bool {
        bsp_addon::is_id(&self.0)
    }
}

impl fmt::Display for AddonId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What the base stores about one add-on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddonSwitch {
    pub enabled: bool,
}

/// The switches of the add-ons, by id (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AddonSettings(BTreeMap<AddonId, AddonSwitch>);

impl AddonSettings {
    /// Whether the user switched the add-on `id` on.
    pub fn enabled(&self, id: &str) -> bool {
        self.0.iter().any(|(held, switch)| held.as_str() == id && switch.enabled)
    }

    /// Switches the add-on `id` on or off.
    pub fn set_enabled(&mut self, id: AddonId, enabled: bool) {
        self.0.insert(id, AddonSwitch { enabled });
    }

    /// The add-ons that are switched on, in the ids' order.
    pub fn switched_on(&self) -> impl Iterator<Item = &AddonId> {
        self.0.iter().filter(|(_, switch)| switch.enabled).map(|(id, _)| id)
    }

    /// The switches without the entries whose id is misspelt (a hand-edited file).
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.0.retain(|id, _| id.is_valid());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_add_on_is_off_until_its_switch_says_on() {
        let mut addons = AddonSettings::default();
        assert!(!addons.enabled(CLOUD_S3));
        addons.set_enabled(AddonId::cloud_s3(), true);
        addons.set_enabled(AddonId::new("share").unwrap(), false);
        assert!(addons.enabled(CLOUD_S3) && !addons.enabled("share") && !addons.enabled("x"));
        assert_eq!(addons.switched_on().map(AddonId::as_str).collect::<Vec<_>>(), [CLOUD_S3]);
        let json = serde_json::to_string(&addons).unwrap();
        assert_eq!(json, r#"{"cloud-s3":{"enabled":true},"share":{"enabled":false}}"#);
        assert_eq!(serde_json::from_str::<AddonSettings>(&json).unwrap(), addons);
    }

    #[test]
    fn a_misspelt_id_reads_and_leaves_with_the_next_save() {
        assert_eq!(AddonId::new("Cloud S3"), None);
        assert_eq!(AddonId::new("cloud-s3"), Some(AddonId::cloud_s3()));
        let hand_edited: AddonSettings =
            serde_json::from_str(r#"{"../x":{"enabled":true},"share":{}}"#).unwrap();
        assert!(hand_edited.enabled("../x"), "it reads");
        let kept = hand_edited.normalized();
        assert!(!kept.enabled("../x") && !kept.enabled("share"));
        assert_eq!(serde_json::to_string(&kept).unwrap(), r#"{"share":{"enabled":false}}"#);
    }
}
