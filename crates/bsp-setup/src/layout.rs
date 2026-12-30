//! Where the setup puts things: the install folder laid out as `dist\` (rule `rust`,
//! Ship), the setup's own copy beside the base for the Apps & Features entry, the registry keys
//! under HKCU, the Start menu shortcut and the user's data. Tests move the registry root, the Start
//! menu folder and the data ([`Places::from_env`]), so they never touch what is the user's.

use std::path::PathBuf;

use bsp_store::AppPaths;

/// The setup's file name, in the download and in the install folder.
pub const SETUP_EXE: &str = "Backspin Setup.exe";
/// The add-ons' folder inside the install folder.
pub const ADDONS_DIR: &str = bsp_store::packages::SHIPPED_FOLDER;
/// Where the add-ons lay before Backspin 2 (`crate::plan`).
pub const OLD_ADDONS_DIR: &str = "addons";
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

/// The variable that names the folder of the user's data for tests.
pub const USER_DATA_VAR: &str = "BSP_SETUP_USER_DATA";

/// The places outside the install folder that an install writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    /// The key under HKCU that `Microsoft\Windows\CurrentVersion` stands under: `Software`.
    pub registry_root: String,
    /// The Start menu's Programs folder; `None` when Windows names none.
    pub start_menu: Option<PathBuf>,
    /// The user's folders, where the update of an add-on lies; `None` when Windows names none.
    pub user: Option<AppPaths>,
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
        let user = std::env::var_os(USER_DATA_VAR).map(PathBuf::from);
        let own = |root: PathBuf| {
            AppPaths::new(root.join("config"), root.join("local"), root.join("clips"))
        };
        let user = user.map(own).or_else(|| AppPaths::for_user().ok());
        let registry_root = registry_root.unwrap_or_else(|| "Software".to_owned());
        Self { registry_root, start_menu, user }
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
