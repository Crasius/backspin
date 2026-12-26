//! What the last read of the account brought ([`Seen`]), `account.json` in the add-on's data
//! folder: the plan stands on the page from the add-on's start instead of after its first read
//! (`crate::desk`).
//!
//! It holds the e-mail address the page names, so it goes with the sign-in ([`forget`]). It counts
//! for the account of the settings alone. No token is in it.

use std::io::ErrorKind;
use std::path::PathBuf;

use bsp_cloud::TargetId;
use bsp_store::AppPaths;
use bsp_store::json_file::{load_json, save_json};
use serde::{Deserialize, Serialize};

use crate::addon::addon_id;
use crate::service::answers::{Account, Storage};
use crate::settings::account_id;

/// The account and its space as last read (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Seen {
    pub(crate) account: Account,
    pub(crate) storage: Storage,
}

fn file(paths: &AppPaths) -> PathBuf {
    paths.addon_dir(&addon_id()).join("account.json")
}

/// What was last read of `account`, if anything.
pub(crate) fn load(paths: &AppPaths, account: Option<&TargetId>) -> Option<Seen> {
    let loaded = load_json::<Option<Seen>>(&file(paths));
    if let Some(note) = &loaded.note {
        tracing::warn!("The account as last read: {note:?}");
    }
    loaded.value.filter(|seen| account == Some(&account_id(&seen.account.email)))
}

pub(crate) fn save(paths: &AppPaths, seen: &Seen) {
    if let Err(error) = save_json(&file(paths), seen) {
        tracing::warn!("The account as read was not kept: {error}");
    }
}

pub(crate) fn forget(paths: &AppPaths) {
    if let Err(error) = std::fs::remove_file(file(paths))
        && error.kind() != ErrorKind::NotFound
    {
        tracing::warn!("The account as last read stays: {error}");
    }
}
