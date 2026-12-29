//! The speed test's upload at a place that signs its addresses. While it runs the service counts
//! its declared size as used space, so it must not be forgotten: its id lies in `speed-test.json`
//! in the add-on's data folder from its begin until it was given up. What a test left that a game,
//! a pause or Backspin's end stopped is found by that file ([`left`]), and it is cleared after the
//! stop, before the next test and with the sweep (`bsp_cloud::measure::clear_leftovers`). A file
//! that could not be written costs the space until the upload's time runs out and it is cleared as
//! an ended one (`super::signed`).

use std::path::Path;

use bsp_store::json_file::{load_json, save_json};
use serde::{Deserialize, Serialize};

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
pub(super) fn left(file: &Path) -> Option<String> {
    if !file.exists() {
        return None;
    }
    load_json::<Left>(file).value.upload
}

/// `upload` was given up.
pub(super) fn ended(file: &Path, upload: &str) {
    if left(file).is_some_and(|left| left == upload)
        && let Err(error) = std::fs::remove_file(file)
    {
        tracing::warn!("The note of the speed test stays: {error}");
    }
}
