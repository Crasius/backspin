//! The add-on `backspin-cloud`: its manifest, the one the program was built with, and its words.
//!
//! The base reads the file `addons\backspin-cloud\addon.json` beside it ([`MANIFEST_JSON`],
//! shipped from this crate's folder) before it starts the program, and `Hello`'s answer repeats
//! it. A test holds the file and [`manifest`] to the same value, so the two never differ.

use std::collections::BTreeMap;

use bsp_addon::CONTRACT;
use bsp_addon::manifest::{
    Capability, Hosts, Manifest, ManifestWords, PagePlace, Playback, TargetAbilities, TargetDecl,
    ViewDecl, ViewKind,
};
use bsp_addon_kit::copies::Words;
use bsp_i18n::{t, text};
use bsp_model::addon::AddonId;

use crate::hosts::{SERVICE, STORES};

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
    let cloud = TargetDecl {
        id: BACKSPIN_CLOUD.to_owned(),
        label: LABEL.to_owned(),
        abilities: TargetAbilities {
            reads_ranges: true,
            proves_copy: true,
            keeps_bytes: true,
            resumes: true,
            needs_sign_in: true,
            daily_count: false,
        },
        playback: Playback::OneTrack,
    };
    let page = ViewKind::Page {
        title: LABEL.to_owned(),
        icon: WORDS.icon.to_owned(),
        place: PagePlace::Settings,
    };
    let stores = STORES.iter().flat_map(|store| [(*store).to_owned(), format!("*.{store}")]);
    let hosts = std::iter::once(SERVICE.to_owned()).chain(stores).collect();
    // Its name is the same in every language.
    let german = ManifestWords {
        description: Some(
            "Bewahrt deine Clips in Backspin Cloud auf und spielt sie von dort ab.".to_owned(),
        ),
        ..ManifestWords::default()
    };
    Manifest {
        id: BACKSPIN_CLOUD.to_owned(),
        name: LABEL.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        author: "Backspin".to_owned(),
        contract: CONTRACT,
        exe: Some(EXE.to_owned()),
        background: true,
        hosts: Hosts::List { hosts },
        own_window: false,
        views: vec![ViewDecl { id: SETTINGS_VIEW.to_owned(), kind: page }],
        capabilities: vec![Capability::Target { targets: vec![cloud] }],
        translations: BTreeMap::from([("de".to_owned(), german)]),
    }
}
