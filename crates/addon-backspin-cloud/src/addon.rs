//! The add-on `backspin-cloud`: its manifest, the one the program was built with, and its words.
//!
//! The base reads the file `addons\backspin-cloud\addon.json` beside it ([`MANIFEST_JSON`],
//! shipped from this crate's folder) before it starts the program, and `Hello`'s answer repeats
//! it: the program reads the same file ([`manifest`]).

use bsp_addon::manifest::Manifest;
use bsp_addon_kit::copies::Words;
use bsp_i18n::{t, text};
use bsp_model::addon::AddonId;

/// The add-on's id.
pub const BACKSPIN_CLOUD: &str = "backspin-cloud";
/// The manifest as the package ships it (module doc).
pub const MANIFEST_JSON: &str = include_str!("../addon.json");
/// The program's file name in the package; the ship renames cargo's
/// `backspin-addon-backspin-cloud.exe` to it. `Backspin S3 Storage.exe` is the S3 add-on's.
pub const EXE: &str = "Backspin Cloud Storage.exe";
/// The settings page's view id.
pub const SETTINGS_VIEW: &str = bsp_addon_kit::copies::front::SETTINGS_VIEW;
/// The place's name in the library, on the cards and in the manifest.
pub(crate) const LABEL: &str = "Backspin Cloud";

/// What the add-on says about the place.
pub(crate) const WORDS: Words = Words {
    addon: text!("words.addon"),
    place: text!("words.place"),
    place_first: text!("words.place"),
    at: text!("words.at"),
    send: |place| t!("menu.send", place),
    icon: "cloud",
    stop: text!("menu.stop"),
    going: |place| t!("card.going", place),
    went: |place| t!("card.went", place),
    no_delete: text!("words.no_delete"),
};

/// [`BACKSPIN_CLOUD`] as an id.
pub(crate) fn addon_id() -> AddonId {
    AddonId::new(BACKSPIN_CLOUD).expect("BACKSPIN_CLOUD is spelt as an add-on id")
}

/// The manifest the program was built with (module doc).
pub fn manifest() -> Manifest {
    serde_json::from_str(MANIFEST_JSON).expect("the shipped addon.json is a manifest")
}

#[cfg(test)]
mod tests {
    use bsp_addon::manifest::Hosts;

    use super::*;
    use crate::hosts::{SERVICE, STORES};

    /// The manifest names the hosts the program dials and no other.
    #[test]
    fn the_shipped_manifest_names_the_hosts_the_program_dials() {
        let stores = STORES.iter().flat_map(|store| [(*store).to_owned(), format!("*.{store}")]);
        let hosts = std::iter::once(SERVICE.to_owned()).chain(stores).collect();
        assert_eq!(manifest().hosts, Hosts::List { hosts });
    }
}
