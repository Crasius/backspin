//! The add-on's own settings, `settings.json` in its data folder (`bsp_store::AppPaths::addon_dir`),
//! which only it writes ([`load`], [`save`]); the kit keeps its files beside it
//! (`bsp_addon_kit::copies::Files`).
//!
//! They are the rules every storage add-on has (`bsp_cloud::settings`) and the account of the last
//! sign-in ([`account_id`]). The account names the copies in the sidecars, so clips of another
//! account are never taken for this one's; it stays after a sign-out, because the clips do. No
//! token and no e-mail address is in this file.
//!
//! **Defaults** (our own, as the other storage add-ons'): clips go after a month, auto clips and
//! the user's own clips, no long recordings, the video kept on this PC, links in the recorded
//! quality. Every field has a default, so a file without a field reads as before.

use std::io;
use std::path::PathBuf;

use bsp_cloud::settings::{AfterUpload, CloudSettings, TargetId, UploadAge, UploadKinds};
use bsp_store::AppPaths;
use bsp_store::json_file::{LoadNote, load_json, save_json};
use ring::digest;
use serde::{Deserialize, Serialize};

use crate::addon::addon_id;
use crate::share::Quality;

/// The add-on's settings (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudStorageSettings {
    /// A clip goes up once it is older than this, by its `created` time.
    pub upload_after: UploadAge,
    /// The kinds of clips that go up.
    pub kinds: UploadKinds,
    /// What happens to the video after a proven upload.
    pub after_upload: AfterUpload,
    /// What a link plays unless the user picks the other quality.
    pub link_quality: Quality,
    /// The account of the last sign-in; `None` before the first.
    pub account: Option<TargetId>,
}

impl CloudStorageSettings {
    /// The settings with every value in its range (`bsp_cloud::settings`' ranges).
    #[must_use]
    fn normalized(self) -> Self {
        let rules = self.as_rules().normalized();
        let account = self.account.filter(TargetId::is_valid);
        Self { upload_after: rules.upload_after, kinds: rules.kinds, account, ..self }
    }

    /// The rules as the plan reads them (`bsp_cloud::plan`): the age and the kinds.
    pub(crate) fn as_rules(&self) -> CloudSettings {
        CloudSettings {
            upload_after: self.upload_after,
            kinds: self.kinds,
            ..CloudSettings::default()
        }
    }
}

/// The id the copies of the account of `email` are recorded under: 16 bytes of the address's
/// SHA-256, so a sidecar that is shared names no one.
pub(crate) fn account_id(email: &str) -> TargetId {
    let hash = digest::digest(&digest::SHA256, email.trim().to_lowercase().as_bytes());
    let (half, _) = hash.as_ref().split_first_chunk().expect("a SHA-256 has 32 bytes");
    TargetId::new(&format!("account-{:032x}", u128::from_be_bytes(*half)))
        .expect("lower-case hex is spelt as a target id")
}

fn settings_file(paths: &AppPaths) -> PathBuf {
    paths.addon_dir(&addon_id()).join("settings.json")
}

/// The settings and why they are not exactly the file's content, if they are not.
pub(crate) struct Loaded {
    pub(crate) settings: CloudStorageSettings,
    pub(crate) note: Option<LoadNote>,
}

/// The add-on's settings, normalised; never fails (`bsp_store::json_file`'s policy).
pub(crate) fn load(paths: &AppPaths) -> Loaded {
    let loaded = load_json::<CloudStorageSettings>(&settings_file(paths));
    Loaded { settings: loaded.value.normalized(), note: loaded.note }
}

/// Saves the add-on's settings, normalised, atomically.
pub(crate) fn save(paths: &AppPaths, settings: &CloudStorageSettings) -> io::Result<()> {
    save_json(&settings_file(paths), &settings.clone().normalized())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_named_by_no_address_and_the_same_however_it_is_typed() {
        let id = account_id("Ada@Example.com ");
        assert_eq!(id, account_id("ada@example.com"));
        assert_ne!(id, account_id("ada@example.org"));
        assert!(id.is_valid() && !id.as_str().contains("ada"), "{id}");
    }
}
