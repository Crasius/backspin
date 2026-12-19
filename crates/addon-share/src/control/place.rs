//! The share as the settings and the key store give it, and its test.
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

use bsp_cloud::KeyStore;
use bsp_cloud::target::Target as _;
use bsp_cloud::target::share::{ShareLogin, ShareTarget};

use crate::mailbox::{Mail, Post};
use crate::settings::{Access, SharePlace, place_id};
use crate::ui::Found;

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
pub(crate) fn test(place: SharePlace, keys: KeyStore, post: Post) {
    let spawned = std::thread::Builder::new().name("share-check".to_owned()).spawn(move || {
        let result = target(&place, &keys).and_then(|share| {
            let share = Arc::new(share);
            let probe = share.check().map_err(|error| error.what)?;
            let free = share.free_space().ok();
            Ok(Found { can_delete: probe.can_delete, free })
        });
        post.send(Mail::Checked { place: Box::new(place), result });
    });
    if let Err(error) = spawned {
        tracing::error!("The test of the share did not start: {error}");
    }
}
