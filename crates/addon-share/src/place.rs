//! The share as the settings and the key store give it, for the threads that serve the app
//! ([`SharePlaces`]), and its test.
//!
//! **The target** ([`target`]): the folder of the settings, and with the access "User name and
//! password" the login from Windows' Credential Manager (`bsp_cloud::target::share::ShareLogin`).
//! Building it touches nothing: the first call that needs the share connects.
//! Nothing here logs or keeps the password; it lives only in the target made from it.
//!
//! **The test** ([`test()`], on a thread of its own): writes a small file into the folder, reads
//! it back and removes it (`Target::check`), then asks Windows for the free space. What it finds
//! is what the page says: reachable and writable, the free space, whether files there can be
//! deleted.

use std::sync::Arc;

use bsp_addon_kit::copies::mailbox::Post;
use bsp_addon_kit::copies::{Place, Words};
use bsp_cloud::target::Target;
use bsp_cloud::target::share::{ShareLogin, ShareTarget};
use bsp_cloud::{CloudCopy, KeyStore};
use bsp_model::addon::AddonId;
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;

use crate::addon::WORDS;
use crate::desk::Mail;
use crate::settings::{self, Access, SHARE, SharePlace, place_id, share_id};
use crate::ui::Found;

/// The share for the threads that serve the app: each call reads the settings file again.
pub(crate) struct SharePlaces {
    paths: AppPaths,
    keys: KeyStore,
}

impl SharePlaces {
    pub(crate) fn new(paths: AppPaths, keys: KeyStore) -> Self {
        Self { paths, keys }
    }

    fn place(&self) -> Option<SharePlace> {
        settings::load(&self.paths).settings.place
    }
}

impl Place for SharePlaces {
    fn addon(&self) -> AddonId {
        share_id()
    }

    fn words(&self) -> &'static Words {
        &WORDS
    }

    /// The folder, once it passed its test.
    fn takes_clips(&self) -> Option<String> {
        self.place().filter(|place| place.last_check.is_some()).map(|place| place.label())
    }

    /// As the last test found.
    fn may_delete(&self) -> bool {
        self.place().and_then(|place| place.last_check).is_some_and(|check| check.can_delete)
    }

    fn copy_of(&self, entry: &ClipEntry) -> Option<CloudCopy> {
        CloudCopy::on_addon(&entry.sidecar, SHARE, &place_id())
    }

    fn current_copy(&self, entry: &ClipEntry) -> Result<Option<CloudCopy>, String> {
        self.place().ok_or_else(gone)?;
        Ok(self.copy_of(entry))
    }

    fn reach(&self, _copy: &CloudCopy) -> Result<Arc<dyn Target>, String> {
        Ok(Arc::new(target(&self.place().ok_or_else(gone)?, &self.keys)?))
    }
}

/// Why nothing is reached without a folder in the settings.
fn gone() -> String {
    "The network share is not in the settings any more.".to_owned()
}

/// The share of `place` (module doc); why not, in the user's words.
pub(crate) fn target(place: &SharePlace, keys: &KeyStore) -> Result<ShareTarget, String> {
    let login = match place.access {
        Access::Windows => None,
        Access::Saved => Some(
            ShareLogin::load(keys, &place_id())
                .map_err(|error| format!("Windows did not return the share's password: {error}."))?
                .ok_or_else(|| {
                    "The share's password is missing. Type it in the settings.".to_owned()
                })?,
        ),
    };
    ShareTarget::new(&place.folder, login).map_err(|error| error.what)
}

/// The user a login is stored for, if one is; a store that cannot be read says none.
pub(crate) fn stored_user(keys: &KeyStore) -> Option<String> {
    match ShareLogin::load(keys, &place_id()) {
        Ok(login) => login.map(|login| login.user().to_owned()),
        Err(error) => {
            tracing::warn!("The share's login could not be read: {error}");
            None
        }
    }
}

/// Tests `place` on a thread of its own and posts what it found (module doc).
pub(crate) fn test(place: SharePlace, keys: KeyStore, post: Post<Mail>) {
    let spawned = std::thread::Builder::new().name("share-check".to_owned()).spawn(move || {
        let result = target(&place, &keys).and_then(|share| {
            let share = Arc::new(share);
            let probe = share.check().map_err(|error| error.what)?;
            let free = share.free_space().ok();
            Ok(Found { can_delete: probe.can_delete, free })
        });
        post.own(Mail::Checked { place: Box::new(place), result });
    });
    if let Err(error) = spawned {
        tracing::error!("The test of the share did not start: {error}");
    }
}
