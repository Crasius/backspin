//! The add-on's own settings and files: its data folder (`bsp_store::AppPaths::addon_dir`), which
//! only it writes. Inside: `settings.json` ([`load`], [`save`]), `uploads\<clip id>.json` (the
//! journals of the running copies, [`journal_file`]) and `cache\<clip id>\` (the blocks read of
//! clips that play from the share, [`cache_dir`]).
//!
//! **The settings** are the S3 add-on's rules where they mean the same (the age, the kinds,
//! keep or remove; `bsp_cloud::settings`) and one place ([`SharePlace`]): the folder and how
//! Windows reaches it ([`Access`]). With the add-on's switch off no process touches the share,
//! whatever this file holds. A password never lies here: it lives in Windows' Credential
//! Manager (`bsp_cloud::target::share::ShareLogin`).
//!
//! **Defaults** (our own, as the S3 add-on's): clips go after a month, auto clips and the
//! user's own clips, no long recordings, the video kept on this PC. Every field has a default,
//! so a file without a field reads as before.

use std::io;
use std::path::PathBuf;

use bsp_cloud::settings::{
    AfterUpload, CloudSettings, TargetCheck, TargetId, UploadAge, UploadKinds,
};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_store::AppPaths;
use bsp_store::json_file::{LoadNote, load_json, save_json};
use serde::{Deserialize, Serialize};

/// The add-on's id.
pub const SHARE: &str = "share";
/// The id of the one place, which names its copies in the sidecars and its login.
pub const PLACE_ID: &str = "share";

/// [`SHARE`] as an id.
pub fn share_id() -> AddonId {
    AddonId::new(SHARE).expect("SHARE is spelt as an add-on id")
}

/// [`PLACE_ID`] as a target id.
pub fn place_id() -> TargetId {
    TargetId::new(PLACE_ID).expect("PLACE_ID is spelt as a target id")
}

/// The add-on's settings (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareSettings {
    /// A clip moves once it is older than this, by its `created` time.
    pub upload_after: UploadAge,
    /// The kinds of clips that move.
    pub kinds: UploadKinds,
    /// Where clips go; `None` until the user saved a folder.
    pub place: Option<SharePlace>,
}

/// The folder clips go to (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharePlace {
    /// As the user typed it: `\\server\share\folder` or a drive's folder.
    pub folder: String,
    #[serde(default)]
    pub access: Access,
    /// What happens to the video after a proven copy.
    #[serde(default)]
    pub after_upload: AfterUpload,
    /// The last test that passed; `None` until one did. A new folder or access clears it, and
    /// nothing moves without it.
    #[serde(default)]
    pub last_check: Option<TargetCheck>,
}

impl SharePlace {
    /// The place's name in the library ("NAS · \\nas\clips"): the folder as typed.
    pub fn label(&self) -> String {
        self.folder.trim().to_owned()
    }

    /// The same folder and access: a test of one holds for the other.
    pub fn same_place(&self, other: &Self) -> bool {
        self.folder.trim() == other.folder.trim() && self.access == other.access
    }
}

/// How Windows reaches the folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// The signed-in user, or what the user saved in Windows for that server.
    #[default]
    Windows,
    /// The user name and password the user typed on the page, from the Credential Manager.
    Saved,
}

impl ShareSettings {
    /// The settings with every value in its range (`bsp_cloud::settings`' ranges).
    #[must_use]
    pub fn normalized(self) -> Self {
        let rules = self.as_rules().normalized();
        let place = self.place.map(|mut place| {
            place.folder = place.folder.trim().to_owned();
            place
        });
        Self { upload_after: rules.upload_after, kinds: rules.kinds, place }
    }

    /// The rules as the plan reads them (`bsp_cloud::plan`): the age and the kinds.
    pub fn as_rules(&self) -> CloudSettings {
        CloudSettings {
            upload_after: self.upload_after,
            kinds: self.kinds,
            ..CloudSettings::default()
        }
    }
}

/// The add-on's data folder.
pub fn data_dir(paths: &AppPaths) -> PathBuf {
    paths.addon_dir(&share_id())
}

/// The add-on's settings file.
fn settings_file(paths: &AppPaths) -> PathBuf {
    data_dir(paths).join("settings.json")
}

/// The journals of the running copies, one per clip.
pub fn journals_dir(paths: &AppPaths) -> PathBuf {
    data_dir(paths).join("uploads")
}

/// The journal of the running copy of `clip`.
pub fn journal_file(paths: &AppPaths, clip: ClipId) -> PathBuf {
    journals_dir(paths).join(format!("{clip}.json"))
}

/// The blocks of clips that play from the share, one subfolder per clip.
pub fn cache_dir(paths: &AppPaths) -> PathBuf {
    data_dir(paths).join("cache")
}

/// The settings and why they are not exactly the file's content, if they are not.
pub struct Loaded {
    pub settings: ShareSettings,
    pub note: Option<LoadNote>,
}

/// The add-on's settings, normalised; never fails (`bsp_store::json_file`'s policy).
pub fn load(paths: &AppPaths) -> Loaded {
    let loaded = load_json::<ShareSettings>(&settings_file(paths));
    Loaded { settings: loaded.value.normalized(), note: loaded.note }
}

/// Saves the add-on's settings, normalised, atomically.
pub fn save(paths: &AppPaths, settings: &ShareSettings) -> io::Result<()> {
    save_json(&settings_file(paths), &settings.clone().normalized())
}

#[cfg(test)]
mod tests {
    use bsp_cloud::settings::AgeUnit;

    use super::*;

    #[test]
    fn the_settings_round_trip_in_the_add_ons_own_folder_and_hold_no_password() {
        let dir = std::env::temp_dir().join(format!("bsp-share-settings-{}", std::process::id()));
        let _absent = std::fs::remove_dir_all(&dir);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        assert_eq!(load(&paths).settings, ShareSettings::default(), "nothing saved yet");
        let settings = ShareSettings {
            upload_after: UploadAge { count: 9000, unit: AgeUnit::Weeks },
            place: Some(SharePlace {
                folder: r"  \\nas\clips\backspin ".to_owned(),
                access: Access::Saved,
                after_upload: AfterUpload::Remove,
                last_check: None,
            }),
            ..ShareSettings::default()
        };
        save(&paths, &settings).unwrap();
        let read = load(&paths).settings;
        assert_eq!(read.upload_after.count, 520, "clamped to its unit's range");
        let place = read.place.unwrap();
        assert_eq!((place.folder.as_str(), place.access), (r"\\nas\clips\backspin", Access::Saved));
        let text = std::fs::read_to_string(settings_file(&paths)).unwrap();
        assert!(!text.contains("password"), "{text}");
        assert!(journal_file(&paths, ClipId::from_u128(1)).starts_with(data_dir(&paths)));
        let _cleaned = std::fs::remove_dir_all(&dir);
    }
}
