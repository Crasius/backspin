//! Temp folders for this crate's tests, removed when the test ends (rule `testing`,
//! RS-TEST-06): never the user's folders.

use bsp_model::scratch::Folder;
use bsp_store::AppPaths;

/// A folder of a test's own that goes with it.
pub(crate) struct Scratch(Folder);

impl Scratch {
    pub(crate) fn new(test: &str) -> Self {
        Self(Folder::new(&format!("bsp-recorder-{test}")))
    }

    /// Data folders inside the scratch folder.
    pub(crate) fn paths(&self) -> AppPaths {
        AppPaths::new(self.0.join("config"), self.0.join("local"), self.0.join("clips"))
    }
}
