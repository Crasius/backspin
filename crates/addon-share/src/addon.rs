//! The add-on `share`: its manifest, the one the program was built with, and its words.
//!
//! The base reads the file `addons\share\addon.json` beside it ([`MANIFEST_JSON`], shipped from
//! this crate's folder) before it starts the program, and `Hello`'s answer repeats it: the program
//! reads the same file ([`manifest`]).

use bsp_addon::manifest::Manifest;
use bsp_addon_kit::copies::Words;
use bsp_i18n::{t, text};

/// The manifest as the package ships it (module doc).
pub const MANIFEST_JSON: &str = include_str!("../addon.json");
/// The program's file name in the package; the ship renames cargo's `backspin-addon-share.exe` to
/// it.
pub const EXE: &str = "Backspin Share.exe";
/// The settings page's view id.
pub const SETTINGS_VIEW: &str = bsp_addon_kit::copies::front::SETTINGS_VIEW;

/// What the add-on says about the share.
pub(crate) const WORDS: Words = Words {
    addon: text!("words.addon"),
    place: text!("words.place"),
    place_first: text!("words.place_first"),
    at: text!("words.at"),
    send: |place| t!("menu.send", place),
    icon: "hard_drives",
    stop: text!("menu.stop"),
    going: |place| t!("card.going", place),
    went: |place| t!("card.went", place),
    no_delete: text!("words.no_delete"),
};

/// The manifest the program was built with (module doc).
pub fn manifest() -> Manifest {
    serde_json::from_str(MANIFEST_JSON).expect("the shipped addon.json is a manifest")
}

#[cfg(test)]
mod tests {
    use bsp_addon::manifest::Capability;
    use bsp_cloud::target::Target as _;
    use bsp_cloud::target::share::ShareTarget;

    use super::*;

    /// The shipped `addon.json`'s abilities are the share target's own.
    #[test]
    fn the_shipped_manifest_says_what_the_target_can() {
        let shipped = manifest();
        let traits = ShareTarget::new(r"\\nas\clips", None).unwrap().traits();
        let Capability::Target { targets } = &shipped.capabilities[0] else { panic!() };
        let declared = targets[0].abilities;
        assert_eq!(
            (declared.reads_ranges, declared.proves_copy, declared.keeps_bytes, declared.resumes),
            (traits.reads_ranges, traits.proves_copy, traits.keeps_bytes, traits.resumes)
        );
    }
}
