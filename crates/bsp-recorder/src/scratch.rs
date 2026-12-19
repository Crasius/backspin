//! Temp folders for this crate's tests, removed when the test ends (rule `testing`,
//! RS-TEST-06): never the user's folders.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use bsp_store::AppPaths;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A fresh folder under the system temp folder.
pub(crate) struct Scratch {
    root: PathBuf,
}

impl Scratch {
    pub(crate) fn new(test: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("bsp-recorder-{test}-{}-{n}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    /// Data folders inside the scratch folder.
    pub(crate) fn paths(&self) -> AppPaths {
        AppPaths::new(self.root.join("config"), self.root.join("local"), self.root.join("clips"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A file a failed test left open keeps the folder; the next run picks a new name.
        let _left_for_inspection = fs::remove_dir_all(&self.root);
    }
}
