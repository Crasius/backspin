//! Where the add-on `cloud-s3` keeps its files: its data folder
//! (`bsp_store::AppPaths::addon_dir`), which only it writes. Inside: `settings.json`
//! ([`load_settings`], [`save_settings`]), `uploads\<clip id>.json` (the journals of the running
//! uploads, [`journal_file`]) and `cache\<clip id>\` (the blocks fetched of clips read from a
//! bucket, [`cache_dir`]).
//!
//! **The settings from before add-ons.** The cloud module kept its settings as the `cloud`
//! section of the base's `settings.json`. While the add-on's own file does not exist,
//! [`load_settings`] reads that section once and writes it as the add-on's file; from then on
//! the add-on's file is the only one, and the base's drops the section with its next save. The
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
use bsp_store::json_file::{LoadNote, load_json, save_json};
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

/// The settings and why they are not exactly the file's content, if they are not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsLoad {
    pub settings: CloudSettings,
    pub note: Option<LoadNote>,
}

/// The add-on's settings, normalised; never fails (`bsp_store::json_file`'s policy). Without
/// its own file, the `cloud` section of the base's settings is read and written as that file
/// (module doc); a file that cannot be written then is only logged, and the next load tries
/// again.
pub fn load_settings(paths: &AppPaths) -> SettingsLoad {
    let own = settings_file(paths);
    if !own.exists()
        && let Some(old) = old_section(paths)
    {
        let settings = old.normalized();
        if let Err(error) = save_json(&own, &settings) {
            tracing::warn!("The cloud settings from before add-ons stay where they were: {error}");
        }
        return SettingsLoad { settings, note: None };
    }
    let loaded = load_json::<CloudSettings>(&own);
    SettingsLoad { settings: loaded.value.normalized(), note: loaded.note }
}

/// Saves the add-on's settings, normalised, atomically.
pub fn save_settings(paths: &AppPaths, settings: &CloudSettings) -> io::Result<()> {
    save_json(&settings_file(paths), &settings.clone().normalized())
}

/// The `cloud` section of the base's settings file, when there is one that reads.
fn old_section(paths: &AppPaths) -> Option<CloudSettings> {
    let bytes = std::fs::read(paths.settings_file()).ok()?;
    let mut file: Value = serde_json::from_slice(&bytes).ok()?;
    let section = file.get_mut("cloud")?.take();
    serde_json::from_value(section).ok()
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

    /// An old settings file's cloud section reads to the same values once, becomes the
    /// add-on's own file, and from then on the add-on's file alone counts.
    #[test]
    fn an_old_settings_files_cloud_section_becomes_the_add_ons_file_once() {
        let root = scratch("files-old");
        let paths = paths(&root);
        assert_eq!(load_settings(&paths).settings, CloudSettings::default(), "nothing at all");
        let old = br#"{"general":{"theme":"light"},"cloud":{"enabled":true,
            "upload_after":{"count":2,"unit":"weeks"},"playback":{"cache_budget":1073741824},
            "targets":[{"id":"r2","name":"R2","kind":{"type":"s3","bucket":"clips"}}]}}"#;
        bsp_store::atomic::write(&paths.settings_file(), old).unwrap();
        let loaded = load_settings(&paths);
        assert_eq!(loaded.note, None);
        let settings = loaded.settings;
        assert_eq!((settings.upload_after.count, settings.targets.len()), (2, 1));
        assert_eq!(settings.playback.cache_budget, ByteSize::from_gib(1));
        assert!(settings_file(&paths).exists(), "the add-on's own file now");

        let mut changed = settings;
        changed.targets.clear();
        save_settings(&paths, &changed).unwrap();
        assert_eq!(load_settings(&paths).settings, changed, "the old section is read only once");
        assert!(journal_file(&paths, ClipId::from_u128(0xab)).starts_with(journals_dir(&paths)));
        assert!(cache_dir(&paths).starts_with(paths.addon_dir(&AddonId::cloud_s3())));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
