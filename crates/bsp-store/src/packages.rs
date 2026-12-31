//! The add-ons of this PC as packages (`backspin_contract::package`), and what the user chose
//! about them, for the host, the app and the recorder alike.
//!
//! - **Where they lie.** The shipped ones in `addons2\<id>` beside the programs, the user's in
//!   `<local>\addons\<id>` ([`AppPaths::user_packages_dir`]). A folder without `addon.json` is no
//!   package (the data folders of the add-ons before this contract lie there too).
//! - **Whose they are.** Ours are the shipped ones, and those in the user's folder that carry our
//!   signature ([`proof`]). A stranger's never takes the place of a shipped one with its id, so
//!   nobody else takes over its settings and permissions; nor does one with a name that stands for a
//!   shipped storage in the user's files ([`is_reserved`]).
//! - **An update** is one of ours in the user's folder with the id of a shipped one. It counts while
//!   its version is the higher one and it can be used here; else the shipped one does, so a new
//!   Backspin that brings the same or a newer version wins by itself, and [`sweep`] deletes the
//!   update. Settings, permissions and data hang on the id and stay.
//! - **A package that cannot be used** ([`Found::problem`]) is still listed: the user sees what
//!   is wrong with it and can remove it. Every read judges it (`Setup::problems`,
//!   `bsp_integration::Description`, its size), so nothing rests on how it was made or came here.
//! - **The choices** ([`Choices`], [`AppPaths::addon_choices_file`]): which add-ons are on, which
//!   permissions the user took back, what of an add-on they do not want to see, in which order
//!   they have them, and where clips may be sent. The host is the only writer; the app and the
//!   recorder read them, also while no host runs. An add-on nobody switched is
//!   off, but for a shipped one that says it stands for something Backspin did before
//!   (`Setup::enabled_by_default`), and a storage that was on before Backspin 2 ([`name_in_sidecars`]):
//!   the clips that lie there still play before the host first ran. An update leaves that as it was:
//!   what it says of itself switches nothing on.
//! - **One order** ([`in_order`]) for everything several add-ons fill together, in the host, the app
//!   and the tray: as the user put them, then by their ids, so nothing moves with a new language or
//!   a new name.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub use backspin_contract::package::{CODE_FILE, COMPILED_FILE, PACKAGE_FILE};
use backspin_contract::package::{Opening, Package, Permission, is_id};
use backspin_contract::place::Place;
use backspin_contract::storage::STORAGE;
use backspin_contract::{CONTRACT, is_known};
use bsp_i18n::t;
use bsp_integration::Description;
use bsp_model::addon::{AddonId, AddonSettings};
use bsp_signed::Keys;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use self::needs::Stands;
use crate::AppPaths;
use crate::json_file::{self, LoadNote};

pub mod arriving;
pub mod needs;
pub mod proof;

/// The folder of the shipped packages, beside the programs.
pub const SHIPPED_FOLDER: &str = "addons2";
/// What the description of an uninstalled add-on is called until its folder is gone ([`uninstall`]).
const UNINSTALLED_FILE: &str = "addon.json.uninstalled";

/// The folder of a package with its game's screen rules and pictures.
pub const GAME_FOLDER: &str = "game";
/// Below it the screen rules, a folder per language, each with a list of its files and their hashes.
const HUD_FOLDER: &str = "hud";
const HUD_MANIFEST: &str = "manifest.json";

/// The largest description and the largest code of a package (ours).
pub const MOST_DESCRIPTION: u64 = 1 << 20;
const MOST_CODE: u64 = 16 << 20;

/// A package on this PC.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub package: Package,
    /// What tells it from every other package of its id: its description, its code by length and
    /// time, and the screen rules of its games ([`rules_stamp`]), so every program that reads it says
    /// the same.
    pub stamp: u64,
    pub folder: PathBuf,
    /// Whether it is ours: it came with Backspin or carries our signature.
    pub is_ours: bool,
    /// Whether it lies beside the programs, as it came with them.
    pub is_shipped: bool,
    /// The version that came with Backspin, while this update of it counts.
    pub came_with: Option<String>,
    /// Why it cannot be used, in words for the user.
    pub problem: Option<String>,
    /// It is on until the user says otherwise (module doc).
    starts_on: bool,
}

/// Where a package lies, which says whose it can be (module doc).
#[derive(Clone, Copy, Debug)]
pub enum Lies<'a> {
    /// Beside the programs, as it came with them: ours.
    BesidePrograms,
    /// In the user's folder: ours with a proof by one of these keys, else a stranger's.
    WithUser(&'a Keys),
}

/// The id under which clips know the copies of the add-on `addon`. The first two storages wrote it
/// into sidecars, and the user's settings, under other names than their packages have now.
pub fn name_in_sidecars(addon: &str) -> &str {
    match addon {
        "network-share" => "share",
        "s3-storage" => "cloud-s3",
        other => other,
    }
}

/// The storages that have another name in sidecars.
const RENAMED: [&str; 2] = ["network-share", "s3-storage"];

/// The add-on that is called `name` in the user's files ([`name_in_sidecars`]).
pub fn with_name_in_sidecars(name: &str) -> &str {
    RENAMED.into_iter().find(|own| name_in_sidecars(own) == name).unwrap_or(name)
}

/// Whether `id` is another add-on's name in the user's files ([`name_in_sidecars`]): a package of
/// that id would get its clips, its folder and its pipes.
pub fn is_reserved(id: &str) -> bool {
    with_name_in_sidecars(id) != id
}

/// What the user calls the storage of `package`: the title of its page in the settings, which is short, or
/// the package's name.
pub fn title_of(package: &Package) -> &str {
    let page = package.setup.contributions.iter().find(|own| own.place == Place::Settings);
    page.map(|page| page.title.as_str()).filter(|title| !title.is_empty()).unwrap_or(&package.name)
}

/// The packages of this PC, by their names (module doc). `programs` is the folder of the
/// running program.
pub fn find(paths: &AppPaths, programs: &Path) -> Vec<Found> {
    let before = old_switches(paths);
    let own = in_folder(&paths.user_packages_dir(), Lies::WithUser(&proof::keys(paths)));
    let own = own.into_iter().map(|own| (own.package.id.clone(), own));
    let mut own: BTreeMap<String, Found> = own.collect();
    let shipped = in_folder(&programs.join(SHIPPED_FOLDER), Lies::BesidePrograms).into_iter();
    let shipped = shipped.filter_map(|shipped| {
        let own = own.remove(&shipped.package.id);
        counting(Some(shipped), own, &before)
    });
    let mut found: Vec<Found> = shipped.collect();
    found.extend(own.into_values().filter_map(|own| counting(None, Some(own), &before)));
    found.sort_by(|a, b| {
        let name = |own: &Found| (own.package.name.to_lowercase(), own.package.id.clone());
        name(a).cmp(&name(b))
    });
    found
}

/// The package of the add-on `id` that counts on this PC ([`find`]).
pub fn one(paths: &AppPaths, programs: &Path, id: &str) -> Option<Found> {
    let own = read(&paths.user_packages_dir().join(id), Lies::WithUser(&proof::keys(paths)));
    counting(shipped(programs, id), own, &old_switches(paths))
}

/// The package of its add-on that counts once `new` lies among the user's.
pub fn with(paths: &AppPaths, programs: &Path, new: Found) -> Option<Found> {
    counting(shipped(programs, &new.package.id), Some(new), &old_switches(paths))
}

/// The add-on `id` as it came with Backspin.
pub fn shipped(programs: &Path, id: &str) -> Option<Found> {
    read(&programs.join(SHIPPED_FOLDER).join(id), Lies::BesidePrograms)
}

/// Which of the shipped package of an add-on and the user's one counts (module doc), and whether it
/// is on `before` the user said anything.
fn counting(shipped: Option<Found>, own: Option<Found>, before: &AddonSettings) -> Option<Found> {
    let starts_on = shipped.as_ref().is_some_and(|own| own.package.setup.enabled_by_default);
    let mut counts = match (shipped, own) {
        (Some(shipped), Some(own)) if own.takes_the_place_of(&shipped) => {
            let came_with = shipped.problem.is_none().then_some(shipped.package.version);
            Found { came_with, ..own }
        }
        (Some(shipped), _) => shipped,
        (None, own) => own.filter(|own| !is_reserved(&own.package.id))?,
    };
    let was_on = counts.is_ours
        && counts.is_storage()
        && before.enabled(name_in_sidecars(&counts.package.id));
    counts.starts_on = starts_on || was_on;
    Some(counts)
}

/// The switches from before Backspin 2. The file is the app's: one that does not read is left to it.
fn old_switches(paths: &AppPaths) -> AddonSettings {
    let read = fs::read(paths.settings_file()).ok();
    let read = read.and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let mut switches = read
        .as_ref()
        .and_then(|settings| AddonSettings::deserialize(settings.get("addons")?).ok())
        .unwrap_or_default();
    // Older still (`bsp_model::addon`).
    let is_on = |settings: &Value| settings.pointer("/cloud/enabled")?.as_bool();
    if read.as_ref().and_then(is_on) == Some(true) {
        switches.set_enabled(AddonId::cloud_s3(), true);
    }
    switches
}

/// Whether `version` of an add-on is newer than `other` of it, also where nobody can read that one.
pub fn is_newer(version: &Version, other: &str) -> bool {
    Some(version) > Version::parse(other).ok().as_ref()
}

/// Uninstalls the package in `folder`: its description's name goes in one step, and from then on
/// nobody finds the add-on, not even while Windows still holds one of its files. The rest goes with
/// the host, or with the next [`sweep`]. What the add-on kept is not in there and stays.
pub fn uninstall(folder: &Path) -> io::Result<()> {
    fs::rename(folder.join(PACKAGE_FILE), folder.join(UNINSTALLED_FILE))
}

/// Takes an [`uninstall`] back.
pub fn install_again(folder: &Path) -> io::Result<()> {
    fs::rename(folder.join(UNINSTALLED_FILE), folder.join(PACKAGE_FILE))
}

/// Uninstalls the update of the add-on `id`, if there is one (module doc): the add-on that came with
/// Backspin goes.
pub fn remove_update(paths: &AppPaths, id: &str) {
    let folder = paths.user_packages_dir().join(id);
    if !read(&folder, Lies::WithUser(&proof::keys(paths))).is_some_and(|own| own.is_ours) {
        return;
    }
    match uninstall(&folder) {
        Ok(()) => sweep_package(&folder),
        Err(error) => tracing::warn!("the update of {id} stays: {error}"),
    }
}

/// Deletes what is left of uninstalled add-ons ([`sweep_package`]), and the updates Backspin has
/// caught up with (module doc).
pub fn sweep(paths: &AppPaths, programs: &Path) {
    let mut updates = in_folder(&paths.user_packages_dir(), Lies::WithUser(&proof::keys(paths)));
    updates.retain(|own| own.is_ours);
    for update in updates {
        let shipped = shipped(programs, &update.package.id);
        if !shipped.is_some_and(|shipped| shipped.is_level_with(&update)) {
            continue;
        }
        match uninstall(&update.folder) {
            Ok(()) => tracing::info!("{} came with Backspin meanwhile", update.package.id),
            Err(error) => tracing::warn!("an old update of {} stays: {error}", update.package.id),
        }
    }
    for root in [programs.join(SHIPPED_FOLDER), paths.user_packages_dir()] {
        let Ok(listing) = fs::read_dir(root) else { continue };
        for folder in listing.flatten().map(|item| item.path()) {
            sweep_package(&folder);
        }
    }
}

/// Deletes the folder of an uninstalled add-on; an installed one stays. The renamed description
/// goes last, so a folder Windows still holds a file of is found again.
pub fn sweep_package(folder: &Path) {
    let mark = folder.join(UNINSTALLED_FILE);
    if !mark.is_file() || folder.join(PACKAGE_FILE).exists() {
        return;
    }
    let Ok(listing) = fs::read_dir(folder) else { return };
    let mut is_empty = true;
    for item in listing.flatten().filter(|item| item.path() != mark) {
        let is_folder = item.file_type().is_ok_and(|kind| kind.is_dir());
        let gone =
            if is_folder { fs::remove_dir_all(item.path()) } else { fs::remove_file(item.path()) };
        is_empty &= gone.is_ok();
    }
    if is_empty && fs::remove_dir_all(folder).is_ok() {
        tracing::info!("the folder of an uninstalled add-on is gone");
    }
}

fn in_folder(folder: &Path, lies: Lies<'_>) -> Vec<Found> {
    let Ok(listing) = fs::read_dir(folder) else { return Vec::new() };
    let folders = listing.flatten().map(|item| item.path());
    folders.filter_map(|folder| read(&folder, lies)).collect()
}

/// What the package in `folder` says of itself, or why nobody can read it, for the user; `None`
/// for a folder that is no package.
pub fn described(folder: &Path) -> Option<Result<Package, String>> {
    description(folder).map(|own| own.and_then(|bytes| understood(folder, &bytes)))
}

/// The bytes of a description, as [`described`] says.
fn description(folder: &Path) -> Option<Result<Vec<u8>, String>> {
    let file = folder.join(PACKAGE_FILE);
    let read = fs::metadata(&file).and_then(|own| {
        let is_small = own.len() <= MOST_DESCRIPTION;
        is_small.then(|| fs::read(&file)).ok_or(io::ErrorKind::FileTooLarge)?
    });
    match read {
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        read => Some(read.map_err(|error| damaged(folder, &error))),
    }
}

fn understood(folder: &Path, bytes: &[u8]) -> Result<Package, String> {
    serde_json::from_slice(bytes).map_err(|error| {
        // One of another generation may say things nobody knows here.
        let own = serde_json::from_slice::<Generation>(bytes).ok();
        own.and_then(|own| stranger(own.contract)).unwrap_or_else(|| damaged(folder, &error))
    })
}

fn damaged(folder: &Path, error: &dyn std::error::Error) -> String {
    tracing::warn!("{} in {} does not read: {error}", PACKAGE_FILE, folder.display());
    t!("package.damaged").to_owned()
}

/// [`Found::stamp`] of the package in `folder` with this description.
fn stamp(folder: &Path, description: &[u8]) -> u64 {
    let code = fs::metadata(folder.join(CODE_FILE)).ok();
    let length = code.as_ref().map_or(0, fs::Metadata::len);
    let time = code.and_then(|own| own.modified().ok()?.duration_since(UNIX_EPOCH).ok());
    let time = time.map_or(0, |own| own.as_nanos());
    let sum = mixed(FNV, description);
    let sum = mixed(mixed(sum, &length.to_le_bytes()), &time.to_le_bytes());
    // Zero says that nobody knows.
    mixed(sum, &rules_stamp(&folder.join(GAME_FOLDER)).to_le_bytes()).max(1)
}

/// What tells the screen rules in a package's folder `game` from others: every language's
/// manifest, which names the hash of each of its files. A package without them has zero.
pub fn rules_stamp(game: &Path) -> u64 {
    let Ok(listing) = fs::read_dir(game.join(HUD_FOLDER)) else { return 0 };
    let mut languages: Vec<PathBuf> = listing.flatten().map(|item| item.path()).collect();
    languages.sort();
    languages.iter().fold(FNV, |sum, language| {
        let name = language.file_name().unwrap_or_default();
        let manifest = fs::read(language.join(HUD_MANIFEST)).unwrap_or_default();
        mixed(mixed(sum, name.as_encoded_bytes()), &manifest)
    })
}

/// FNV-1a, which only has to tell an add-on's own things apart.
const FNV: u64 = 0xcbf2_9ce4_8422_2325;

fn mixed(sum: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(sum, |sum, byte| (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

/// What every description says, whatever else is in it.
#[derive(Deserialize)]
struct Generation {
    contract: u32,
}

/// Why a package of this generation of the contract does not run here, for the user.
fn stranger(contract: u32) -> Option<String> {
    let text = if contract > CONTRACT { t!("package.newer") } else { t!("package.older") };
    (!is_known(contract)).then(|| text.to_owned())
}

/// The package in `folder`; `None` for a folder that is none.
pub fn read(folder: &Path, lies: Lies<'_>) -> Option<Found> {
    let name = folder.file_name()?.to_string_lossy().into_owned();
    let description = description(folder)?;
    let (is_shipped, proof) = match lies {
        Lies::BesidePrograms => (true, None),
        Lies::WithUser(keys) => (false, proof::of(folder, keys, description.as_deref().ok())),
    };
    let is_ours = is_shipped || matches!(proof, Some(Ok(_)));
    // Before what else is wrong with it: one for a later Backspin may say things nobody knows here.
    let not_ours = proof.and_then(|proof| match proof {
        Ok(proof) => (proof.backspin > this_version())
            .then(|| t!("package.needs", version = proof.backspin.to_string())),
        Err(refusal) => Some(proof::why(refusal).to_owned()),
    });
    let stamp = description.as_ref().map_or(0, |bytes| stamp(folder, bytes));
    let (package, problem) = match description.and_then(|bytes| understood(folder, &bytes)) {
        Ok(mut package) => {
            package.setup.skip_unknown();
            let problem = not_ours.or_else(|| problem_of(&package, folder, &name, is_ours));
            (package, problem)
        }
        Err(problem) => (Package::default(), Some(not_ours.unwrap_or(problem))),
    };
    // A package that cannot be used is known by its folder: its own words may be anybody's.
    let package = match &problem {
        Some(_) if package.id != name => Package { id: name.clone(), name, ..package },
        _ => package,
    };
    let folder = folder.to_owned();
    let (came_with, starts_on) = (None, false);
    Some(Found { package, stamp, folder, is_ours, is_shipped, came_with, problem, starts_on })
}

/// Why a package for this contract and for the Backspins from `backspin` on does not run here, for the
/// user.
pub fn why_not_here(contract: u32, backspin: &Version) -> Option<String> {
    let is_later = *backspin > this_version();
    let later = is_later.then(|| t!("package.needs_version", version = backspin.to_string()));
    later.or_else(|| stranger(contract))
}

/// The version of this Backspin.
fn this_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0))
}

fn problem_of(package: &Package, folder: &Path, name: &str, is_ours: bool) -> Option<String> {
    if !is_id(&package.id) || package.id != name {
        return Some(t!("package.folder", name = package.id.as_str()));
    }
    if let Some(text) = stranger(package.contract) {
        return Some(text);
    }
    let (own, setup) = (package.setup.storage, &package.setup);
    if setup.is_storage() && own != STORAGE {
        let text = if own > STORAGE { t!("package.newer") } else { t!("package.older") };
        return Some(text.to_owned());
    }
    if fs::metadata(folder.join(CODE_FILE)).is_ok_and(|own| own.len() > MOST_CODE) {
        return Some(t!("package.too_large").to_owned());
    }
    let games = package.setup.games.iter().flat_map(|game| match Description::read(game) {
        Ok(game) => game.problems(is_ours),
        Err(problem) => vec![problem],
    });
    let problem = package.setup.problems().into_iter().chain(games).next()?;
    Some(t!("package.wrong", problem))
}

/// What Backspin opens for the games of `package` (`Description::opens`): nothing for a description
/// nobody can read, whose package cannot be used either.
pub fn opens(package: &Package) -> Vec<Opening> {
    let games = package.setup.games.iter().filter_map(|game| Description::read(game).ok());
    games.flat_map(|game| game.opens()).collect()
}

/// The file name for something an add-on named: small letters, digits, `-`, `_` and `.` stay, every
/// other byte is `~` and its two hex digits, so two names never meet in one file of Windows,
/// which does not tell `A` from `a`. A long name ends in a number made of all of it.
pub fn file_name(name: &str) -> String {
    const LONGEST: usize = 120;
    // Writing into a text never fails.
    let put = |text: &mut String, own: std::fmt::Arguments<'_>| {
        let _written = std::fmt::Write::write_fmt(text, own);
    };
    let mut spelled = String::new();
    for (at, byte) in name.bytes().enumerate() {
        match byte {
            b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => spelled.push(char::from(byte)),
            // A name of dots alone is a folder's.
            b'.' if at > 0 => spelled.push('.'),
            _ => put(&mut spelled, format_args!("~{byte:02x}")),
        }
    }
    if spelled.len() > LONGEST {
        let sum = mixed(FNV, name.as_bytes());
        spelled.truncate(LONGEST - 17);
        put(&mut spelled, format_args!("~{sum:016x}"));
    }
    // `~` at the end keeps Windows' device names and its trailing dots out of it.
    spelled.push('~');
    spelled
}

/// An add-on that is on and cannot say its name any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub id: String,
    /// Its package is there and does not read; else it is not installed.
    pub is_damaged: bool,
}

/// The add-ons that are on without a package that reads, by the user's choice or, before they made
/// one, by the switches of the programs before Backspin 2.
pub fn missing(paths: &AppPaths, programs: &Path) -> Vec<Missing> {
    let (Choices { addons, .. }, _) = Choices::load(paths, false);
    let chosen = |id: &str| addons.get(id).and_then(|choice| choice.is_on);
    let before = old_switches(paths);
    let before = before.switched_on().map(|id| with_name_in_sidecars(id.as_str()).to_owned());
    let mut on: BTreeSet<String> = before.filter(|id| chosen(id).is_none()).collect();
    on.extend(addons.keys().filter(|id| chosen(id) == Some(true)).cloned());
    let found = find(paths, programs);
    let missing = on.into_iter().map(|id| (found.iter().find(|own| own.package.id == id), id));
    let missing = missing.filter(|(own, _)| own.is_none_or(|own| own.package.contract == 0));
    missing.map(|(own, id)| Missing { id, is_damaged: own.is_some() }).collect()
}

/// What the user chose about the add-ons (module doc).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub addons: BTreeMap<String, Choice>,
    /// The ids of the add-ons the user put in an order, in that ([`in_order`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// The storages that go on from what the programs before Backspin 2 knew, or had nothing to
    /// go on from. One that could not be read then is not among them, whatever the user chose.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub taken_over: BTreeSet<String>,
}

/// What the user chose about one add-on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// `None` while the user never switched it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_on: Option<bool>,
    /// When the user switched it on last, in milliseconds since 1970: of two strangers with the
    /// same game the first reads it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// The permissions the user took back.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<Permission>,
    /// The pieces of it the user does not want to see, by their ids.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden: BTreeSet<String>,
    /// Where the user let it send clips, each a place and a fingerprint of the secret in its
    /// address; the host makes and compares them.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub destinations: BTreeSet<String>,
}

/// Puts `all`, each of the add-on with this `id`, in the user's `order` of the add-ons, and those
/// it does not name after them by their ids. Several of one add-on stay as they are.
pub fn in_order<T>(all: &mut [T], order: &[String], id: impl Fn(&T) -> &str) {
    let place = |own: &T| order.iter().position(|named| named == id(own)).unwrap_or(order.len());
    all.sort_by(|a, b| (place(a), id(a)).cmp(&(place(b), id(b))));
}

impl Choices {
    /// The choices on the disk; a missing file has none. A damaged one is set aside, which only
    /// the host may do (`sets_aside`); for everybody else it has none.
    pub fn load(paths: &AppPaths, sets_aside: bool) -> (Self, Option<LoadNote>) {
        let file = paths.addon_choices_file();
        if sets_aside {
            let loaded = json_file::load_json(&file);
            return (loaded.value, loaded.note);
        }
        let read = fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        (read.unwrap_or_default(), None)
    }

    pub fn save(&self, paths: &AppPaths) -> io::Result<()> {
        json_file::save_json(&paths.addon_choices_file(), self)
    }

    /// Whether the user switched the add-on with this id off; of one that is not here nothing is known.
    pub fn is_switched_off(&self, id: &str) -> bool {
        self.addons.get(id).is_some_and(|choice| choice.is_on == Some(false))
    }

    /// Whether an add-on is on (module doc).
    pub fn is_on(&self, found: &Found) -> bool {
        let choice = self.addons.get(&found.package.id).and_then(|choice| choice.is_on);
        choice.unwrap_or(found.starts_on)
    }
}

impl Choice {
    /// Whether the add-on `found`, which this choice is about, is on.
    pub fn is_on(&self, found: &Found) -> bool {
        self.is_on.unwrap_or(found.starts_on)
    }
}

impl Found {
    /// Whether this one from the user's folder counts instead of the shipped one with its id
    /// (module doc).
    fn takes_the_place_of(&self, shipped: &Self) -> bool {
        let is_usable = self.is_ours && self.problem.is_none();
        is_usable && (shipped.problem.is_some() || !shipped.is_level_with(self))
    }

    /// Whether this one can be used and `other`, of the same add-on, is no newer.
    fn is_level_with(&self, other: &Self) -> bool {
        self.problem.is_none() && !other.is_newer_than(&self.package.version)
    }

    /// Whether it is newer than `version` of the same add-on. A version nobody can read is newer than
    /// none, and older than every other.
    pub fn is_newer_than(&self, version: &str) -> bool {
        let own = Version::parse(&self.package.version);
        own.is_ok_and(|own| is_newer(&own, version))
    }

    /// Whether it keeps clips elsewhere.
    pub fn is_storage(&self) -> bool {
        self.package.setup.is_storage()
    }
}

/// The packages of `found` that work: usable, on, and nothing they need is missing ([`needs`]).
pub fn working<'a>(found: &'a [Found], choices: &Choices) -> impl Fn(&Found) -> bool + use<'a> {
    let all: Vec<_> = found.iter().map(|own| Stands::of(own, choices)).collect();
    let resting = needs::resting(&all);
    let on = all.iter().filter(|own| own.is_usable && own.is_on).map(|own| own.package.id.as_str());
    let works: BTreeSet<&str> = on.filter(|id| !resting.contains_key(*id)).collect();
    move |own| works.contains(own.package.id.as_str())
}

/// The packages that work: what the recorder reads for its games.
pub fn switched_on(paths: &AppPaths, programs: &Path) -> Vec<Found> {
    let (choices, _) = Choices::load(paths, false);
    let found = find(paths, programs);
    let works = working(&found, &choices);
    found.iter().filter(|own| works(own)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::{Setup, Wish};
    use backspin_contract::place::{Contribution, Place};

    use super::*;
    use crate::scratch::Scratch;

    fn put(folder: &Path, id: &str, json: &str) {
        fs::create_dir_all(folder.join(id)).unwrap();
        fs::write(folder.join(id).join(PACKAGE_FILE), json).unwrap();
    }

    /// Regression: a package with a place only a newer Backspin knows was called damaged.
    #[test]
    fn a_package_of_another_generation_says_so_whatever_is_in_it() {
        let scratch = Scratch::new("generations");
        let user = scratch.paths().user_packages_dir();
        let own = |id: &str, contract: u32| {
            let place = r#"[{"id":"a","place":"OnTheMoon","does":"Shows","title":"A"}]"#;
            format!(r#"{{"id":"{id}","name":"A","contract":{contract},"contributions":{place}}}"#)
        };
        let all = [
            ("newer", CONTRACT + 1, t!("package.newer")),
            ("older", 0, t!("package.older")),
            ("today", CONTRACT, t!("package.damaged")),
        ];
        for (id, contract, expected) in all {
            put(&user, id, &own(id, contract));
            let found =
                read(&user.join(id), Lies::WithUser(&proof::keys(&scratch.paths()))).unwrap();
            assert_eq!((found.package.id.as_str(), found.problem.as_deref()), (id, Some(expected)));
        }
    }

    /// Every program that reads a package says the same of it, and something else of one that was put
    /// in its place, also where that has the same words.
    #[test]
    fn a_stamp_is_of_one_package_and_of_no_other() {
        let scratch = Scratch::new("stamps");
        let user = scratch.paths().user_packages_dir();
        let own = |name: &str| format!(r#"{{"id":"a","name":"{name}","contract":{CONTRACT}}}"#);
        let stamp =
            || read(&user.join("a"), Lies::WithUser(&proof::keys(&scratch.paths()))).unwrap().stamp;
        put(&user, "a", &own("A"));
        let bare = stamp();
        assert!(bare > 0 && bare == stamp());
        let code = user.join("a").join(CODE_FILE);
        fs::write(&code, "one").unwrap();
        let first = stamp();
        let file = fs::File::options().write(true).open(&code).unwrap();
        let later =
            file.metadata().unwrap().modified().unwrap() + std::time::Duration::from_secs(1);
        file.set_modified(later).unwrap();
        let second = stamp();
        put(&user, "a", &own("B"));
        let renamed = stamp();
        // New screen rules alone: the manifest names the hash of every one of their files.
        let rules = user.join("a").join(GAME_FOLDER).join(HUD_FOLDER).join("en");
        fs::create_dir_all(&rules).unwrap();
        fs::write(rules.join(HUD_MANIFEST), "one").unwrap();
        let read_anew = stamp();
        fs::write(rules.join(HUD_MANIFEST), "other").unwrap();
        let mut all = vec![bare, first, second, renamed, read_anew, stamp()];
        all.dedup();
        assert_eq!(all.len(), 6, "{all:?}");
    }

    /// It was made for a Backspin with more areas and groups: what it has beside that works here too.
    #[test]
    fn what_nobody_knows_here_is_skipped_and_the_rest_works() {
        let scratch = Scratch::new("areas");
        let user = scratch.paths().user_packages_dir();
        let own = |id: &str, area: &str, stands: &str| {
            let place = format!(r#"{{"Region":"backspin/{area}"}}"#);
            format!(
                r#"{{"id":"{id}","place":{place},"stands":"{stands}","does":"Shows","title":"A"}}"#
            )
        };
        let all = [
            r#"{"id":"page","place":"Page","does":"Shows","title":"A"}"#.to_owned(),
            own("speed", "player/controls/speed", "Around"),
            own("floats", "player", "Floating"),
            own("picture", "player/picture", "Instead"),
            own("player", "player", "Instead"),
            r#"{"id":"later","place":"ClipMenu","does":"Runs","title":"A","group":[{"key":"later"}]}"#
                .to_owned(),
        ];
        let json = format!(
            r#"{{"id":"newer","name":"A","contract":{CONTRACT},"contributions":[{}]}}"#,
            all.join(",")
        );
        put(&user, "newer", &json);
        let found =
            read(&user.join("newer"), Lies::WithUser(&proof::keys(&scratch.paths()))).unwrap();
        assert_eq!(found.problem, None);
        let ids: Vec<_> = found.package.setup.contributions.iter().map(|own| &*own.id).collect();
        assert_eq!(ids, ["page", "player", "later"]);
        assert_eq!(found.package.setup.contributions[2].group, None, "it stands in no group");
        let whole = described(&user.join("newer")).unwrap().unwrap();
        assert_eq!(whole.setup.problems().len(), 4, "`backspin check` says each");
    }

    #[test]
    fn a_strangers_package_never_takes_the_place_of_a_shipped_one_and_a_broken_one_says_why() {
        let scratch = Scratch::new("packages");
        let paths = scratch.paths();
        let programs = paths.local_dir().join("programs");
        let own = |id: &str, name: &str, contract: u32| {
            format!(r#"{{"id":"{id}","name":"{name}","contract":{contract},"contributions":[]}}"#)
        };
        let shipped = programs.join(SHIPPED_FOLDER);
        put(&shipped, "discord", &own("discord", "Discord", CONTRACT));
        let user = paths.user_packages_dir();
        put(&user, "discord", &own("discord", "A stranger", CONTRACT));
        // What the user's clips call the shipped storages.
        put(&user, "cloud-s3", &own("cloud-s3", "A stranger", CONTRACT));
        put(&user, "share", &own("share", "A stranger", CONTRACT));
        put(&user, "tomorrow", &own("tomorrow", "Tomorrow", CONTRACT + 1));
        put(&user, "elsewhere", &own("discord", "Discord", CONTRACT));
        put(&user, "damaged", "{");
        // Nobody has to have made it with `backspin pack`.
        let wide = r#"{"permission":{"Internet":"*.com"},"reason":"to work"}"#;
        let by_hand = own("by-hand", "By hand", CONTRACT);
        put(&user, "by-hand", &by_hand.replace('}', &format!(r#","permissions":[{wide}]}}"#)));
        let game = |code: &str| {
            let game = format!(
                r#"{{"id":"a","hud":{{"languages":[{{"code":"{code}"}}],"needs":{{"colours":"any"}}}}}}"#
            );
            let games = serde_json::to_string(&[game]).unwrap();
            own("a-game", "Game", CONTRACT).replace('}', &format!(r#","games":{games}}}"#))
        };
        put(&user, "a-game", &game("en"));
        put(&user, "a-way-out", &game("../../..").replace("a-game", "a-way-out"));
        put(&user, "endless", &format!("{}{}", own("endless", "E", CONTRACT), " ".repeat(1 << 20)));
        put(&user, "large", &own("large", "Large", CONTRACT));
        let code = fs::File::create(user.join("large").join(CODE_FILE)).unwrap();
        code.set_len(MOST_CODE + 1).unwrap();
        fs::create_dir_all(user.join("backspin-cloud")).unwrap();

        let found = find(&paths, &programs);

        let said: Vec<_> = found
            .iter()
            .map(|own| (own.package.id.as_str(), own.is_ours, own.problem.is_some()))
            .collect();
        assert_eq!(
            said,
            [
                ("by-hand", false, true),
                ("damaged", false, true),
                ("discord", true, false),
                ("elsewhere", false, true),
                ("endless", false, true),
                ("a-game", false, false),
                ("a-way-out", false, true),
                ("large", false, true),
                ("tomorrow", false, true),
            ]
        );
    }

    /// An uninstalled add-on is found no more at once, also while a file of it is held; the sweep
    /// deletes its folder once nothing holds it, and touches no installed add-on.
    #[test]
    fn an_uninstalled_add_on_is_gone_at_once_and_its_folder_with_a_sweep() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let scratch = Scratch::new("packages-uninstall");
        let paths = scratch.paths();
        let programs = paths.local_dir().join("programs");
        let shipped = programs.join(SHIPPED_FOLDER);
        for id in ["s3-storage", "network-share"] {
            put(&shipped, id, &format!(r#"{{"id":"{id}","name":"{id}","contract":{CONTRACT}}}"#));
        }
        let folder = shipped.join("s3-storage");
        let code = folder.join(CODE_FILE);
        fs::write(&code, "code").unwrap();
        fs::create_dir_all(folder.join("locales")).unwrap();
        // As Windows holds a file that is in use: nobody may delete it.
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(&code).unwrap();

        uninstall(&folder).unwrap();
        let ids = || -> Vec<String> {
            find(&paths, &programs).into_iter().map(|own| own.package.id).collect()
        };
        assert_eq!(ids(), ["network-share"]);
        sweep(&paths, &programs);
        assert!(code.is_file(), "a held file stays for the next sweep");
        drop(held);
        sweep(&paths, &programs);
        assert!(!folder.exists());
        assert_eq!(ids(), ["network-share"], "an installed one stays");
    }

    #[test]
    fn two_names_of_an_add_on_never_share_a_file() {
        assert_eq!(file_name("last-match"), "last-match~");
        assert_eq!(file_name("A"), "~41~");
        assert_eq!(file_name("../x"), "~2e.~2fx~");
        assert_eq!(file_name("con"), "con~");
        let (one, two) = ("x".repeat(300), format!("{}y", "x".repeat(299)));
        assert_ne!(file_name(&one), file_name(&two));
        assert!(file_name(&one).len() <= 121);
    }

    #[test]
    fn only_a_shipped_add_on_that_was_part_of_backspin_is_on_before_the_user_says_so() {
        let scratch = Scratch::new("choices");
        let paths = scratch.paths();
        let programs = paths.local_dir().join("programs");
        let json = |id: &str, more: &str| {
            format!(r#"{{"id":"{id}","contract":{CONTRACT},"contributions":[]{more}}}"#)
        };
        let shipped = programs.join(SHIPPED_FOLDER);
        put(&shipped, "a", &json("a", ""));
        put(&shipped, "game", &json("game", r#","enabled_by_default":true"#));
        put(&paths.user_packages_dir(), "theirs", &json("theirs", r#","enabled_by_default":true"#));
        let on = || -> Vec<String> {
            switched_on(&paths, &programs).into_iter().map(|own| own.package.id).collect()
        };
        assert_eq!(on(), ["game"]);

        let mut choices = Choices::default();
        choices.addons.entry("a".to_owned()).or_default().is_on = Some(true);
        choices.addons.entry("game".to_owned()).or_default().is_on = Some(false);
        choices.save(&paths).unwrap();

        assert_eq!(on(), ["a"]);
        assert_eq!(Choices::load(&paths, true), (choices, None));
    }

    /// The user's clips lie at places that programs of version 0.7 looked after: their add-ons
    /// count as on before the host first ran, until the user says something else.
    #[test]
    fn what_is_on_without_a_package_that_reads_is_missing() {
        let scratch = Scratch::new("packages-missing");
        let paths = scratch.paths();
        let programs = paths.local_dir().join("programs");
        put(&programs.join(SHIPPED_FOLDER), "damaged", "{");
        let old = r#"{"addons":{"share":{"enabled":true},"cloud-s3":{"enabled":true}}}"#;
        fs::create_dir_all(paths.config_dir()).unwrap();
        fs::write(paths.settings_file(), old).unwrap();
        let mut choices = Choices::default();
        let mut choose = |id: &str, is_on| {
            choices.addons.entry(id.to_owned()).or_default().is_on = is_on;
        };
        choose("damaged", Some(true));
        choose("gone", Some(true));
        choose("off", Some(false));
        choose("network-share", None);
        choose("s3-storage", Some(false));
        choices.save(&paths).unwrap();
        let own = |id: &str, is_damaged| Missing { id: id.to_owned(), is_damaged };
        let expected = [own("damaged", true), own("gone", false), own("network-share", false)];
        assert_eq!(missing(&paths, &programs), expected);
    }

    #[test]
    fn a_storage_that_was_on_before_is_on_until_the_user_says_so() {
        let scratch = Scratch::new("choices-before");
        let paths = scratch.paths();
        let programs = paths.local_dir().join("programs");
        let shipped = programs.join(SHIPPED_FOLDER);
        for id in ["network-share", "s3-storage"] {
            let place = Contribution::new("place", Place::Storage, "NAS");
            let wish = Wish { permission: Permission::Storage, reason: "keep clips".to_owned() };
            let (contributions, permissions) = (vec![place], vec![wish]);
            let setup = Setup { contributions, permissions, storage: STORAGE, ..Setup::default() };
            let package =
                Package { id: id.to_owned(), contract: CONTRACT, setup, ..Package::default() };
            put(&shipped, id, &serde_json::to_string(&package).unwrap());
        }
        let on = || -> Vec<String> {
            switched_on(&paths, &programs).into_iter().map(|own| own.package.id).collect()
        };
        assert_eq!(on(), Vec::<String>::new());
        let settings = paths.settings_file();
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        fs::write(&settings, r#"{"addons":{"share":{"enabled":true}}}"#).unwrap();
        assert_eq!(on(), ["network-share"]);
        fs::write(&settings, r#"{"cloud":{"enabled":true}}"#).unwrap();
        assert_eq!(on(), ["s3-storage"]);

        let mut choices = Choices::default();
        choices.addons.entry("s3-storage".to_owned()).or_default().is_on = Some(false);
        choices.save(&paths).unwrap();
        assert_eq!(on(), Vec::<String>::new());
    }
}
