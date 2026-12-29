//! The add-on's program: the kit's loop around one place (`bsp_addon_kit::copies::run`) with the
//! share's own part ([`serve`]).

use std::io;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use bsp_addon_kit::copies::run::{self, Ended, Package, Parts, Setup};
use bsp_addon_kit::view::Pages;

use crate::addon;
use crate::desk::ShareDesk;
use crate::place::SharePlaces;
use crate::settings::{SHARE, share_id};
use crate::ui::{self, Model};

/// The add-on's log file under the local folder.
pub const ADDON_LOG: &str = "addon-share.log";

/// The user's add-on: serves until it ends. `SUCCESS` also for a second instance that stepped
/// aside; `FAILURE` when the data folders or the single-instance check failed.
pub fn run() -> ExitCode {
    match Setup::for_owner(SHARE).and_then(serve) {
        Ok(_) => ExitCode::SUCCESS,
        Err(_unchecked) => ExitCode::FAILURE,
    }
}

/// Serves `setup` on the calling thread until it ends.
pub fn serve(setup: Setup) -> io::Result<Ended> {
    let package = Package {
        id: share_id(),
        manifest: addon::manifest(),
        log: ADDON_LOG,
        name: "Backspin Share",
    };
    run::serve(package, setup, |ground| {
        let model = Arc::new(Mutex::new(Model::default()));
        let shown = Arc::clone(&model);
        let post = ground.post;
        Parts {
            desk: ShareDesk::new(ground.paths.clone(), ground.keys.clone(), model),
            place: Arc::new(SharePlaces::new(ground.paths, ground.keys)),
            shows: Arc::new(Pages::new(move || ui::page(Arc::clone(&shown), post.clone()))),
        }
    })
}
