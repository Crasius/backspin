//! Taking copies out of the sidecars whose object the service holds no more: after a plan ended
//! and its clips were deleted, or when a clip that should play was not there.
//!
//! [`run`] reads the sidecars first and the service's whole list of objects second, so a clip that
//! goes up meanwhile is not judged. Only a list that came whole decides: a call that fails leaves
//! every copy as it is. Only copies of the account that is signed in are looked at: the service names
//! it after the list, so the list of another account, signed in meanwhile, never judges them.

use std::collections::HashSet;

use bsp_addon_kit::library::patch_own_copy;
use bsp_cloud::{CloudCopy, TargetId};
use bsp_model::ids::ClipId;
use bsp_store::library::{self, ClipEntry, CopyPatch};
use bsp_store::{AppPaths, settings_file};

use crate::addon::{BACKSPIN_CLOUD, addon_id};
use crate::target::CloudTarget;

/// Looks at every copy of `account` (module doc); the clips whose copy went, or why nothing was
/// decided.
pub(crate) fn run(
    paths: &AppPaths,
    account: &TargetId,
    target: &CloudTarget,
) -> Result<Vec<ClipId>, String> {
    let storage = settings_file::load(paths).settings.storage;
    let scan = library::scan(&paths.clone().with_storage(&storage));
    let copy_of = |entry: &ClipEntry| CloudCopy::on_addon(&entry.sidecar, BACKSPIN_CLOUD, account);
    let recorded: Vec<(ClipEntry, CloudCopy)> = scan
        .entries
        .into_iter()
        .chain(scan.remote_only)
        .filter_map(|entry| copy_of(&entry).map(|copy| (entry, copy)))
        .collect();
    if recorded.is_empty() {
        return Ok(Vec::new());
    }
    let objects = target.objects().map_err(|error| error.what.source())?;
    if target.account().map_err(|error| error.what.source())? != *account {
        return Err("another account is signed in".to_owned());
    }
    let there: HashSet<&str> = objects.iter().map(|object| object.id.as_str()).collect();
    let mut gone = Vec::new();
    for (entry, copy) in &recorded {
        if there.contains(copy.object.as_str()) {
            continue;
        }
        let patch = CopyPatch::Remove { addon: addon_id(), target: account.as_str().to_owned() };
        match patch_own_copy(&entry.sidecar_path, entry.id, &patch) {
            Ok(_changed) => gone.push(entry.id),
            Err(error) => {
                tracing::warn!("The sidecar of clip {} still names its copy: {error}", entry.id);
            }
        }
    }
    Ok(gone)
}
