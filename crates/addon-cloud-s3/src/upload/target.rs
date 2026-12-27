//! The target the uploads go to, as the settings and the key store give it.
//!
//! The settings hold a list of targets with one entry at first (`docs/architecture.md`, Cloud,
//! Credentials and settings); the uploader uploads to the first. Its keys come from Windows'
//! Credential Manager at each settings reload and live only in the [`S3Target`] made from
//! them; nothing here logs or keeps them. Building the target sends nothing.
//!
//! Two target objects are made of the one entry, each with connections of its own: one for
//! what the add-on starts by itself and one for the uploads the user starts by hand
//! (`crate::upload::jobs`, Two sets of connections).

use std::sync::Arc;

use bsp_addon_kit::uploads::line::Address;
use bsp_cloud::KeyStore;
use bsp_cloud::settings::{CloudSettings, CloudTarget};
use bsp_cloud::target::s3::S3Target;
use bsp_i18n::{Kept, kept};

/// The configured target and what the uploader could make of it.
pub(crate) struct Live {
    pub(crate) config: CloudTarget,
    /// The target's keys are in the Credential Manager.
    pub(crate) keys_stored: bool,
    /// The target to send to, or why there is none, in the user's words.
    pub(crate) s3: Result<Arc<S3Target>, Kept>,
    /// The same target with connections of its own, for the uploads the user starts by hand.
    pub(crate) by_hand: Option<Arc<S3Target>>,
}

impl Live {
    /// Where the bucket is, for the quiet line and the speed test.
    pub(crate) fn address(&self) -> Option<Address> {
        let target = Arc::clone(self.s3.as_ref().ok()?);
        Some(Address::Named(Arc::new(move || target.address())))
    }
}

/// The target of `live` once more, with connections of its own (`crate::restore`).
pub(crate) fn another(live: &Live, keys: &KeyStore) -> Result<S3Target, Kept> {
    let stored = keys.load(&live.config.id).ok().flatten();
    let keys = stored.ok_or_else(|| kept!("target.no_keys"))?;
    S3Target::of(&live.config, &keys).map_err(|error| error.what)
}

/// The first target of `cloud`, with its keys from `keys`.
pub(crate) fn load(cloud: &CloudSettings, keys: &KeyStore) -> Option<Live> {
    let config = cloud.targets.first()?.clone();
    let stored = keys.load(&config.id).unwrap_or_else(|error| {
        tracing::warn!("The keys of target {} could not be read: {error}", config.id);
        None
    });
    let keys_stored = stored.is_some();
    let made = |keys| S3Target::of(&config, keys).map(Arc::new).map_err(|error| error.what);
    let (s3, by_hand) = match &stored {
        Some(keys) => (made(keys), made(keys).ok()),
        None => (Err(kept!("target.no_keys")), None),
    };
    Some(Live { config, keys_stored, s3, by_hand })
}
