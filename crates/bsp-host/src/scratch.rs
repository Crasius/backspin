//! Folders of a user for one test, removed when it ends.

use std::path::PathBuf;

use bsp_store::AppPaths;

pub(crate) struct Scratch {
    pub(crate) paths: AppPaths,
    root: PathBuf,
}

impl Scratch {
    pub(crate) fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("bsp-host-{name}-{}", std::process::id()));
        let _none = std::fs::remove_dir_all(&root);
        let [config, local, clips] = ["config", "local", "clips"].map(|own| root.join(own));
        for folder in [&config, &local, &clips] {
            std::fs::create_dir_all(folder).unwrap();
        }
        Self { paths: AppPaths::new(config, local, clips), root }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _left = std::fs::remove_dir_all(&self.root);
    }
}
