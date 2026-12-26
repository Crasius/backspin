//! The installed add-ons: what the base finds in `addons\<id>\addon.json` beside its own
//! executables.
//!
//! - **Discovery reads and starts nothing.** Only the folder `addons` beside the base is
//!   searched; no path comes from the settings, the registry or the environment. Each subfolder
//!   with a manifest is one add-on, listed also when its manifest does not read or is not one
//!   the base accepts, so the user sees why it does not run.
//! - **Installed** means the folder is there; **usable** means installed, accepted, of a
//!   contract this build speaks, and switched on in the settings ([`UsableAddons`]). Retention
//!   holds a video whose standing copy belongs to an add-on that is not usable
//!   (`crate::retention`).
//! - **Uninstalling** ([`uninstall`]) takes the manifest's name away in one rename, and from then on
//!   nobody finds the add-on: not discovery, not the setup. Its program may still end, and Windows
//!   deletes no program that runs, so the files go with a [`sweep`], at the latest at the app's next
//!   start. Only a folder that carries the renamed manifest is swept. Nothing else writes into
//!   `addons\`; an add-on's own data lives in
//!   [`AppPaths::addon_dir`](crate::AppPaths::addon_dir) and stays.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use bsp_addon::manifest::{MANIFEST_FILE, MAX_MANIFEST_BYTES, Manifest, ManifestProblem, Standing};
use bsp_model::addon::AddonSettings;

/// The folder beside the base's executables that holds the add-on packages.
pub const ADDONS_FOLDER: &str = "addons";
/// What the manifest of an uninstalled add-on is called until its folder is gone (module doc).
const UNINSTALLED_FILE: &str = "addon.json.uninstalled";

/// One add-on folder as discovery found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovered {
    /// The package folder, `addons\<folder name>`.
    pub folder: PathBuf,
    /// The manifest, or why the base does not accept it.
    pub manifest: Result<Manifest, Refusal>,
}

/// Why the base does not accept the manifest of an installed add-on; the app has the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The file does not open, with the system's reason.
    NotOpened(String),
    /// It does not read, with the reason.
    NotRead(String),
    TooLarge,
    /// It reads and is not one the base accepts.
    Refused(ManifestProblem),
}

impl Discovered {
    /// The add-on's id when its manifest was accepted.
    pub fn id(&self) -> Option<&str> {
        self.manifest.as_ref().ok().map(|manifest| manifest.id.as_str())
    }

    /// Whether the base can run it: an accepted manifest of a contract this build speaks with
    /// only kinds it knows.
    pub fn runs_here(&self) -> bool {
        self.manifest.as_ref().is_ok_and(|manifest| manifest.standing() == Standing::Usable)
    }
}

/// The add-ons in `base_dir\addons`, in the folders' order (module doc). A missing folder is
/// no add-on; an unreadable one is none either, since the base runs without.
pub fn discover(base_dir: &Path) -> Vec<Discovered> {
    let root = base_dir.join(ADDONS_FOLDER);
    let Ok(listing) = fs::read_dir(&root) else { return Vec::new() };
    let mut folders: Vec<PathBuf> = listing
        .filter_map(Result::ok)
        .filter(|item| item.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|item| item.path())
        .filter(|folder| folder.join(MANIFEST_FILE).is_file())
        .collect();
    folders.sort();
    folders
        .into_iter()
        .map(|folder| Discovered { manifest: read_manifest(&folder), folder })
        .collect()
}

/// Uninstalls the add-on in the package folder `folder` (module doc); the rest goes with
/// [`sweep_package`].
pub fn uninstall(folder: &Path) -> io::Result<()> {
    fs::rename(folder.join(MANIFEST_FILE), folder.join(UNINSTALLED_FILE))
}

/// Deletes what is left of the uninstalled add-ons in `base_dir\addons` (module doc).
pub fn sweep(base_dir: &Path) {
    let Ok(listing) = fs::read_dir(base_dir.join(ADDONS_FOLDER)) else { return };
    for item in listing.filter_map(Result::ok) {
        sweep_package(&item.path());
    }
}

/// Deletes the package folder `folder` of an uninstalled add-on; an installed one stays. The
/// renamed manifest goes last, so a folder whose program still runs is found again.
pub fn sweep_package(folder: &Path) {
    let mark = folder.join(UNINSTALLED_FILE);
    if !mark.is_file() || folder.join(MANIFEST_FILE).exists() {
        return;
    }
    let Ok(listing) = fs::read_dir(folder) else { return };
    let rest = listing.filter_map(Result::ok).map(|item| item.path()).filter(|path| *path != mark);
    let deleted = rest.map(fs::remove_file).filter(Result::is_err).count() == 0;
    if deleted && fs::remove_dir_all(folder).is_ok() {
        tracing::info!("an uninstalled add-on's folder is gone");
    }
}

/// The manifest in `folder`, checked against the folder's name (`Manifest::problem`).
fn read_manifest(folder: &Path) -> Result<Manifest, Refusal> {
    let path = folder.join(MANIFEST_FILE);
    let file = fs::File::open(&path).map_err(|e| Refusal::NotOpened(e.to_string()))?;
    let mut bytes = Vec::new();
    // One byte past the bound tells a file that is too large from one that fits exactly.
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Refusal::NotRead(e.to_string()))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_MANIFEST_BYTES {
        return Err(Refusal::TooLarge);
    }
    let manifest: Manifest =
        serde_json::from_slice(&bytes).map_err(|e| Refusal::NotRead(e.to_string()))?;
    let name = folder.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
    match manifest.problem(&name) {
        Some(problem) => Err(Refusal::Refused(problem)),
        None => Ok(manifest),
    }
}

/// The add-ons that are installed, run here and are switched on (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsableAddons(BTreeSet<String>);

impl UsableAddons {
    /// The usable ones of `discovered` under the user's `switches`.
    pub fn of(discovered: &[Discovered], switches: &AddonSettings) -> Self {
        let usable = discovered
            .iter()
            .filter(|found| found.runs_here())
            .filter_map(Discovered::id)
            .filter(|id| switches.enabled(id));
        Self(usable.map(str::to_owned).collect())
    }

    /// These ids, for a test or a caller that knows them.
    pub fn from_ids<'a>(ids: impl IntoIterator<Item = &'a str>) -> Self {
        Self(ids.into_iter().map(str::to_owned).collect())
    }

    pub fn contains(&self, id: &str) -> bool {
        self.0.contains(id)
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::addon::AddonId;

    use super::*;
    use crate::scratch::Scratch;

    fn manifest(id: &str, contract: u32) -> String {
        format!(
            r#"{{"id":"{id}","name":"Cloud S3","version":"1.0.0","contract":{contract},
                "exe":"Backspin S3 Storage.exe","background":true}}"#
        )
    }

    fn package(base: &Path, folder: &str, manifest: &str) {
        let dir = base.join(ADDONS_FOLDER).join(folder);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(MANIFEST_FILE), manifest).unwrap();
    }

    /// Every folder with a manifest is listed, a refused one with its reason; only an accepted
    /// one of a spoken contract that is switched on is usable.
    #[test]
    fn discovery_lists_every_package_and_only_a_switched_on_accepted_one_is_usable() {
        let scratch = Scratch::new("addons-discover");
        let base = scratch.path();
        assert_eq!(discover(base), [], "no addons folder: no add-on");
        package(base, "cloud-s3", &manifest("cloud-s3", bsp_addon::CONTRACT));
        package(base, "upcoming", &manifest("upcoming", bsp_addon::CONTRACT + 1));
        package(base, "renamed", &manifest("cloud-s3", bsp_addon::CONTRACT));
        package(base, "broken", "{");
        fs::create_dir_all(base.join(ADDONS_FOLDER).join("empty")).unwrap();
        fs::write(base.join(ADDONS_FOLDER).join("stray.json"), "{}").unwrap();

        let found = discover(base);
        let names: Vec<_> =
            found.iter().map(|f| f.folder.file_name().unwrap().to_owned()).collect();
        assert_eq!(names, ["broken", "cloud-s3", "renamed", "upcoming"]);
        assert!(matches!(found[0].manifest, Err(Refusal::NotRead(_))));
        assert!(matches!(
            found[2].manifest,
            Err(Refusal::Refused(ManifestProblem::IdIsNotFolder { .. }))
        ));
        assert!(found[1].runs_here() && !found[3].runs_here(), "a contract this build lacks");

        let mut switches = AddonSettings::default();
        assert!(!UsableAddons::of(&found, &switches).contains("cloud-s3"), "off by default");
        switches.set_enabled(AddonId::cloud_s3(), true);
        switches.set_enabled(AddonId::new("upcoming").unwrap(), true);
        let usable = UsableAddons::of(&found, &switches);
        assert!(usable.contains("cloud-s3") && !usable.contains("upcoming"));
    }

    /// An uninstalled add-on is found no more at once, also while a file of it is held; the sweep
    /// deletes its folder once nothing holds it, and touches no installed add-on.
    #[test]
    fn an_uninstalled_add_on_is_gone_at_once_and_its_folder_with_a_sweep() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let scratch = Scratch::new("addons-uninstall");
        let base = scratch.path();
        package(base, "cloud-s3", &manifest("cloud-s3", bsp_addon::CONTRACT));
        package(base, "share", &manifest("share", bsp_addon::CONTRACT));
        let folder = base.join(ADDONS_FOLDER).join("cloud-s3");
        let program = folder.join("Backspin S3 Storage.exe");
        fs::write(&program, "program").unwrap();
        // As Windows holds a program that runs: nobody may delete it.
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(&program).unwrap();

        uninstall(&folder).unwrap();
        let ids = |base: &Path| -> Vec<String> {
            discover(base).iter().filter_map(Discovered::id).map(str::to_owned).collect()
        };
        assert_eq!(ids(base), ["share"]);
        sweep(base);
        assert!(program.is_file(), "a held program stays for the next sweep");
        drop(held);
        sweep(base);
        assert!(!folder.exists());
        assert_eq!(ids(base), ["share"], "an installed one stays");
    }

    #[test]
    fn a_manifest_over_the_bound_is_refused_unread() {
        let scratch = Scratch::new("addons-large");
        let padding = " ".repeat(usize::try_from(MAX_MANIFEST_BYTES).unwrap());
        package(scratch.path(), "cloud-s3", &format!("{}{padding}", manifest("cloud-s3", 1)));
        let found = discover(scratch.path());
        assert_eq!(found[0].manifest, Err(Refusal::TooLarge));
    }
}
