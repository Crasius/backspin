//! Where the setup puts things: the install folder laid out as `dist\` (rule `rust`,
//! Ship), the setup's own copy beside the base for the Apps & Features entry, the registry keys
//! under HKCU and the Start menu shortcut. Tests move the registry root and the Start menu folder
//! ([`Places::from_env`]), so they never touch the user's entries.

use std::path::{Path, PathBuf};

/// The setup's file name, in the download and in the install folder.
pub const SETUP_EXE: &str = "Backspin Setup.exe";
/// The add-ons' folder inside the install folder.
pub const ADDONS_DIR: &str = "addons";
/// The install folder's name under `%LOCALAPPDATA%\Programs`.
pub const FOLDER_NAME: &str = "Backspin";
/// The name of the Uninstall key and of nothing else of ours.
pub const UNINSTALL_NAME: &str = "Backspin";
/// The recorder's autostart value (`bsp_recorder::autostart::RUN_VALUE`, which the setup does not
/// link).
pub const RUN_VALUE: &str = "BackspinRecorder";
/// The Start menu shortcut's file name.
pub const SHORTCUT: &str = "Backspin.lnk";
/// The publisher Apps & Features shows: Northbyte, as the
/// programs' file properties and the settings' About name it.
pub const PUBLISHER: &str = "Northbyte";

/// Folders the setup works in while it installs, inside the install folder so that every swap is
/// a rename on one volume. A leftover of a crashed run is removed by the next.
pub const STAGING_DIR: &str = ".setup-new";
pub const RETIRED_DIR: &str = ".setup-old";

/// The variable that moves the registry root (`Software`) for tests.
pub const REGISTRY_ROOT_VAR: &str = "BSP_SETUP_REGISTRY_ROOT";
/// The variable that moves the Start menu's Programs folder for tests.
pub const START_MENU_VAR: &str = "BSP_SETUP_START_MENU";

/// The places outside the install folder that an install writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    /// The key under HKCU that `Microsoft\Windows\CurrentVersion` stands under: `Software`.
    pub registry_root: String,
    /// The Start menu's Programs folder; `None` when Windows names none.
    pub start_menu: Option<PathBuf>,
}

impl Places {
    /// The real places, or the ones the test variables name.
    pub fn from_env() -> Self {
        let registry_root =
            std::env::var(REGISTRY_ROOT_VAR).ok().filter(|root| !root.trim().is_empty());
        let start_menu = std::env::var_os(START_MENU_VAR).map(PathBuf::from).or_else(|| {
            let roaming = PathBuf::from(std::env::var_os("APPDATA")?);
            Some(roaming.join(r"Microsoft\Windows\Start Menu\Programs"))
        });
        Self { registry_root: registry_root.unwrap_or_else(|| "Software".to_owned()), start_menu }
    }

    /// The Uninstall entry's key.
    pub fn uninstall_key(&self) -> String {
        format!(
            r"{}\Microsoft\Windows\CurrentVersion\Uninstall\{UNINSTALL_NAME}",
            self.registry_root
        )
    }

    /// The per-user `Run` key.
    pub fn run_key(&self) -> String {
        format!(r"{}\Microsoft\Windows\CurrentVersion\Run", self.registry_root)
    }

    /// The shortcut's path.
    pub fn shortcut(&self) -> Option<PathBuf> {
        self.start_menu.as_ref().map(|folder| folder.join(SHORTCUT))
    }
}

/// The default install folder: `%LOCALAPPDATA%\Programs\Backspin`, where per-user programs go.
pub fn default_install_dir() -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    Some(local.join("Programs").join(FOLDER_NAME))
}

/// The base's programs in `dir`: the files the setup stops before it swaps.
pub fn base_programs(dir: &Path) -> [PathBuf; 2] {
    [dir.join(bsp_model::exe::APP), dir.join(bsp_model::exe::RECORDER)]
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::registry::{Value, entry};

    /// Apps & Features names the publisher as the About page and the file properties do.
    #[test]
    fn apps_and_features_names_northbyte_as_the_publisher() {
        let values = entry(Path::new(r"C:\Programs\Backspin"), "0.3.0", 1);
        let publisher = values.iter().find(|(name, _)| *name == "Publisher").map(|(_, v)| v);
        assert_eq!(publisher, Some(&Value::Text("Northbyte".to_owned())));
    }
}
