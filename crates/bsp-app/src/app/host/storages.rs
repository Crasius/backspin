//! The add-ons of the host that keep clips elsewhere, for the rest of the app: each one stands
//! among the places clips can be at (`crate::app::addons`, Storages of the add-on host) for as long
//! as it is on and has a place.

use bsp_addon::CONTRACT;
use bsp_addon::manifest::{Capability, Hosts, Manifest, Playback, TargetAbilities, TargetDecl};

use crate::app::App;

/// Hands the storages that came or went to the links.
pub(super) fn follow(app: &mut App) {
    if !app.host.places.is_known() {
        return;
    }
    let addons = app.host.places.addons();
    let storages = addons.iter().filter(|addon| addon.is_on).filter_map(|addon| {
        Some(manifest(addon.storage.as_ref()?, &addon.package.name, &addon.package.version))
    });
    let storages = storages.collect();
    if app.addons.host_runs(storages) {
        app.addons_kept.follow = None;
        app.follow_addons();
    }
}

/// What its program would say of itself: a place that keeps clips byte for byte.
fn manifest(id: &str, name: &str, version: &str) -> Manifest {
    let abilities = TargetAbilities {
        reads_ranges: true,
        proves_copy: true,
        keeps_bytes: true,
        resumes: true,
        needs_sign_in: false,
        daily_count: false,
    };
    let target = TargetDecl {
        id: id.to_owned(),
        label: name.to_owned(),
        abilities,
        playback: Playback::OneTrack,
    };
    Manifest {
        id: id.to_owned(),
        name: name.to_owned(),
        description: String::new(),
        version: version.to_owned(),
        author: String::new(),
        contract: CONTRACT,
        exe: None,
        background: true,
        hosts: Hosts::default(),
        permissions: Vec::new(),
        own_window: false,
        views: Vec::new(),
        capabilities: vec![Capability::Target { targets: vec![target] }],
        translations: std::collections::BTreeMap::new(),
    }
}
