//! Folders of a user for one test, removed when it ends.

use std::cell::RefCell;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use bsp_store::AppPaths;

pub(crate) struct Scratch {
    pub(crate) paths: AppPaths,
    root: PathBuf,
    after: RefCell<Vec<Receiver<Infallible>>>,
}

impl Scratch {
    pub(crate) fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("bsp-host-{name}-{}", std::process::id()));
        let _none = std::fs::remove_dir_all(&root);
        let [config, local, clips] = ["config", "local", "clips"].map(|own| root.join(own));
        for folder in [&config, &local, &clips] {
            std::fs::create_dir_all(folder).unwrap();
        }
        Self { paths: AppPaths::new(config, local, clips), root, after: RefCell::default() }
    }

    /// The folders stay until the last [`crate::Alive`] of `gone` is.
    pub(crate) fn goes_after(&self, gone: Receiver<Infallible>) {
        self.after.borrow_mut().push(gone);
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A test that fails says that, and not what it left.
        if std::thread::panicking() {
            let _left = std::fs::remove_dir_all(&self.root);
            return;
        }
        for gone in self.after.take() {
            let _nobody = gone.recv();
        }
        let gone = std::fs::remove_dir_all(&self.root);
        gone.expect("the test ended everything that has a file of its folder open");
    }
}
