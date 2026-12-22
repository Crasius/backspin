//! The add-on as it ships: the `addon.json` beside the program is the manifest the program answers
//! `Hello` with, the base accepts it, and its program is named as the ship names it. How the program
//! behaves is held by the crate's process tests.

use std::path::Path;

use addon_backspin_cloud::{BACKSPIN_CLOUD, EXE, MANIFEST_JSON, manifest};
use bsp_addon::manifest::{Manifest, Standing};

#[test]
fn ship_the_package_is_the_programs_manifest_and_the_base_accepts_it() {
    let shipped: Manifest = serde_json::from_str(MANIFEST_JSON).unwrap();
    assert_eq!(shipped, manifest());
    assert_eq!(shipped.problem(BACKSPIN_CLOUD), None);
    assert_eq!(shipped.standing(), Standing::Usable);
    assert_eq!(shipped.exe.as_deref(), Some(EXE));
    let folder = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets the manifest dir");
    let folder = Path::new(&folder);
    assert_eq!(folder.file_name().and_then(|name| name.to_str()), Some("addon-backspin-cloud"));
}
