//! Where the add-on `cloud-s3` keeps its files: its data folder
//! (`bsp_store::AppPaths::addon_dir`), which only it writes. Inside: `settings.json`
//! ([`read_settings`], [`save_settings`]), `uploads\<clip id>.json` (the journals of the running
//! uploads, [`journal_file`]) and `cache\<clip id>\` (the blocks fetched of clips read from a
//! bucket, [`cache_dir`]).
//!
//! **The settings from before add-ons.** The cloud module kept its settings as the `cloud`
//! section of the base's `settings.json`. While the add-on's own file does not exist,
//! [`read_settings`] reads that section, which the base's drops with its next save. The
//! section's switch became the base's switch of the add-on (`bsp_store::settings_file`).
//!
//! **Journals and caches of the cloud module** lay in `cloud\uploads` and `cloud\cache` of the
//! local folder. They are not moved: an upload whose journal stays behind starts again (the
//! sweep of unfinished uploads removes its parts on the target, `crate::transfer`), and a cache
//! is a cache.

use std::io;
use std::path::PathBuf;

use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_store::AppPaths;
use bsp_store::json_file::{read_json, save_json};
use serde_json::Value;

use crate::settings::CloudSettings;

/// The add-on's data folder.
pub fn data_dir(paths: &AppPaths) -> PathBuf {
    paths.addon_dir(&AddonId::cloud_s3())
}

/// The add-on's settings file.
pub fn settings_file(paths: &AppPaths) -> PathBuf {
    data_dir(paths).join("settings.json")
}

/// The journals of the running uploads, one per clip. The uploader is their only reader and
/// writer.
pub fn journals_dir(paths: &AppPaths) -> PathBuf {
    data_dir(paths).join("uploads")
}

/// The journal of the running upload of `clip`, `<clip id>.json`; written atomically
/// (`bsp_store::atomic`), which creates its folder.
pub fn journal_file(paths: &AppPaths, clip: ClipId) -> PathBuf {
    journals_dir(paths).join(format!("{clip}.json"))
}

/// The blocks the app fetched of clips read from a bucket, one subfolder per clip, under the
/// user's cache budget.
pub fn cache_dir(paths: &AppPaths) -> PathBuf {
    data_dir(paths).join("cache")
}

/// The add-on's settings, normalised, or without its own file the `cloud` section of the base's
/// settings (module doc); `None` when there is neither. Both files stay as they are.
pub fn read_settings(paths: &AppPaths) -> io::Result<Option<CloudSettings>> {
    let own = match read_json(&settings_file(paths))? {
        Some(own) => Some(own),
        None => old_section(paths)?,
    };
    Ok(own.map(CloudSettings::normalized))
}

/// Saves the add-on's settings, normalised, atomically.
pub fn save_settings(paths: &AppPaths, settings: &CloudSettings) -> io::Result<()> {
    save_json(&settings_file(paths), &settings.clone().normalized())
}

/// The `cloud` section of the base's settings file, when there is one.
fn old_section(paths: &AppPaths) -> io::Result<Option<CloudSettings>> {
    let file: Option<Value> = read_json(&paths.settings_file())?;
    let section = file.and_then(|mut file| Some(file.get_mut("cloud")?.take()));
    Ok(section.map(serde_json::from_value).transpose()?)
}

#[cfg(test)]
mod tests {
    use bsp_model::units::ByteSize;

    use super::*;

    fn paths(root: &std::path::Path) -> AppPaths {
        AppPaths::new(root.join("config"), root.join("local"), root.join("clips"))
    }

    fn scratch(test: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("bsp-cloud-{test}-{}", std::process::id()));
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        root
    }

    /// An old settings file's cloud section counts until the add-on has a file of its own.
    #[test]
    fn an_old_settings_files_cloud_section_counts_without_the_add_ons_file() {
        let root = scratch("files-old");
        let paths = paths(&root);
        assert_eq!(read_settings(&paths).unwrap(), None, "nothing at all");
        let old = br#"{"general":{"theme":"light"},"cloud":{"enabled":true,
            "upload_after":{"count":2,"unit":"weeks"},"playback":{"cache_budget":1073741824},
            "targets":[{"id":"r2","name":"R2","kind":{"type":"s3","bucket":"clips"}}]}}"#;
        bsp_store::atomic::write(&paths.settings_file(), old).unwrap();
        let settings = read_settings(&paths).unwrap().unwrap();
        assert_eq!((settings.upload_after.count, settings.targets.len()), (2, 1));
        assert_eq!(settings.playback.cache_budget, ByteSize::from_gib(1));
        assert!(!settings_file(&paths).exists(), "it is only read");

        let mut changed = settings;
        changed.targets.clear();
        save_settings(&paths, &changed).unwrap();
        assert_eq!(read_settings(&paths).unwrap(), Some(changed), "its own file alone counts");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
