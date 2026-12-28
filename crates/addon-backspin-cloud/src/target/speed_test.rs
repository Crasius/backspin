//! The speed test's upload at the service. While it runs the service counts its declared size as used
//! space, so it must not be forgotten: its id lies in `speed-test.json` in the add-on's data folder
//! from its begin until it was given up. What a test left that a game, a pause or the program's end
//! stopped is found by that file ([`left`]), and the kit clears it after the stop, before the next
//! test and with the sweep (`bsp_cloud::measure::clear_leftovers`). A file that could not be written
//! costs the space until the upload's time runs out and it is cleared as an ended one (`super`).

use std::path::Path;

use bsp_cloud::target::Session;
use bsp_store::json_file::{load_json, save_json};
use serde::{Deserialize, Serialize};

use super::session_of;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Left {
    upload: Option<String>,
}

/// The test's upload is `upload`.
pub(super) fn began(file: &Path, upload: &str) {
    if let Err(error) = save_json(file, &Left { upload: Some(upload.to_owned()) }) {
        tracing::warn!("The speed test's upload was not noted: {error}");
    }
}

/// The upload the last test left, if one did.
pub(super) fn left(file: &Path) -> Option<Session> {
    if !file.exists() {
        return None;
    }
    load_json::<Left>(file).value.upload.map(session_of)
}

/// `upload` was given up.
pub(super) fn ended(file: &Path, upload: &str) {
    if left(file).is_some_and(|left| left.object == upload)
        && let Err(error) = std::fs::remove_file(file)
    {
        tracing::warn!("The note of the speed test stays: {error}");
    }
}
