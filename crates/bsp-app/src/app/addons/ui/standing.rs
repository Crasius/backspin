//! Why an installed add-on cannot run here, in the user's words: `bsp-addon` and `bsp-store` only
//! name the reason.

use bsp_addon::manifest::{EXE_PREFIX, ManifestProblem, Standing};
use bsp_i18n::t;
use bsp_store::addons::Refusal;

/// What an accepted manifest lacks to run here; `None` for a usable add-on.
pub(super) fn sentence(standing: Standing) -> Option<&'static str> {
    match standing {
        Standing::Usable => None,
        Standing::NeedsUpdate => Some(t!("addon_standing.needs_update")),
        Standing::NeedsNewerBase => Some(t!("addon_standing.needs_newer_base")),
    }
}

/// Why the base does not accept a manifest.
pub(super) fn refused(why: &Refusal) -> String {
    match why {
        Refusal::NotOpened(error) => t!("addon_manifest.not_opened", error),
        Refusal::NotRead(error) => t!("addon_manifest.not_read", error),
        Refusal::TooLarge => t!("addon_manifest.too_large").to_owned(),
        Refusal::Refused(problem) => t!("addon_manifest.refused", problem = told(problem)),
    }
}

fn told(problem: &ManifestProblem) -> String {
    match problem {
        ManifestProblem::BadId => t!("addon_manifest.bad_id").to_owned(),
        ManifestProblem::IdIsNotFolder { folder } => t!("addon_manifest.not_its_folder", folder),
        ManifestProblem::NoName => t!("addon_manifest.no_name").to_owned(),
        ManifestProblem::BadExe => t!("addon_manifest.bad_exe", prefix = EXE_PREFIX),
        ManifestProblem::BadViewId(id) => t!("addon_manifest.bad_view", id = format!("{id:?}")),
        ManifestProblem::NeedsExe => t!("addon_manifest.needs_exe").to_owned(),
    }
}
