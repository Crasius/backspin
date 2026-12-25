//! The add-on `share`: its manifest, the one the program was built with, and its words.
//!
//! The base reads the file `addons\share\addon.json` beside it ([`MANIFEST_JSON`], shipped from
//! this crate's folder) before it starts the program, and `Hello`'s answer repeats it. A test
//! holds the file and [`manifest`] to the same value, so the two never differ.

use std::collections::BTreeMap;

use bsp_addon::CONTRACT;
use bsp_addon::manifest::{
    Capability, Hosts, Manifest, ManifestWords, PagePlace, Playback, TargetAbilities, TargetDecl,
    ViewDecl, ViewKind,
};
use bsp_addon_kit::copies::Words;
use bsp_i18n::{t, text};

use crate::settings::{PLACE_ID, SHARE};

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
    let share = TargetDecl {
        id: PLACE_ID.to_owned(),
        label: "Network share".to_owned(),
        abilities: TargetAbilities {
            reads_ranges: true,
            proves_copy: true,
            keeps_bytes: true,
            resumes: true,
            needs_sign_in: false,
            daily_count: false,
        },
        playback: Playback::OneTrack,
    };
    let page = ViewKind::Page {
        title: "Network share".to_owned(),
        icon: "hard_drives".to_owned(),
        place: PagePlace::Settings,
    };
    let german = ManifestWords {
        name: Some("Netzwerkfreigabe (NAS)".to_owned()),
        description: Some(
            "Bewahrt Kopien deiner Clips auf einer Netzwerkfreigabe oder einem NAS auf.".to_owned(),
        ),
        titles: BTreeMap::from([(SETTINGS_VIEW.to_owned(), "Netzwerkfreigabe".to_owned())]),
        labels: BTreeMap::from([(PLACE_ID.to_owned(), "Netzwerkfreigabe".to_owned())]),
    };
    Manifest {
        id: SHARE.to_owned(),
        name: "Network share (NAS)".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        author: "Backspin".to_owned(),
        contract: CONTRACT,
        exe: Some(EXE.to_owned()),
        background: true,
        hosts: Hosts::Configured,
        own_window: false,
        views: vec![ViewDecl { id: SETTINGS_VIEW.to_owned(), kind: page }],
        capabilities: vec![Capability::Target { targets: vec![share] }],
        translations: BTreeMap::from([("de".to_owned(), german)]),
    }
}

#[cfg(test)]
mod tests {
    use bsp_cloud::target::Target as _;
    use bsp_cloud::target::share::ShareTarget;

    use super::*;

    /// The shipped `addon.json`'s abilities are the share target's own.
    #[test]
    fn the_shipped_manifest_says_what_the_target_can() {
        let shipped: Manifest = serde_json::from_str(MANIFEST_JSON).unwrap();
        let traits = ShareTarget::new(r"\\nas\clips", None).unwrap().traits();
        let Capability::Target { targets } = &shipped.capabilities[0] else { panic!() };
        let declared = targets[0].abilities;
        assert_eq!(
            (declared.reads_ranges, declared.proves_copy, declared.keeps_bytes, declared.resumes),
            (traits.reads_ranges, traits.proves_copy, traits.keeps_bytes, traits.resumes)
        );
    }
}
