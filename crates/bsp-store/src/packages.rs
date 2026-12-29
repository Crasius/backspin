//! The add-ons of this PC as packages (`backspin_contract::package`), and what the user chose
//! about them, for the host, the app and the recorder alike.
//!
//! - **Where they lie.** The shipped ones in `addons2\<id>` beside the programs, the user's in
//!   `<local>\addons\<id>` ([`AppPaths::user_packages_dir`]). [`find`] reads each `addon.json` and
//!   nothing else. A shipped add-on wins over one of the user's with its id, so nobody else takes
//!   over its settings and permissions. A folder without `addon.json` is no package (the data
//!   folders of the add-ons before this contract lie there too).
//! - **A package that cannot be used** ([`Found::problem`]) is still listed: the user sees what
//!   is wrong with it and can remove it. Every read judges it (`Setup::problems`, its size), so
//!   nothing rests on how it was made or came here.
//! - **The choices** ([`Choices`], [`AppPaths::addon_choices_file`]): which add-ons are on, which
//!   permissions the user took back, and where clips may be sent. The host is the only writer;
//!   the app and the recorder read them, also while no host runs. An add-on nobody switched is
//!   off, but for a shipped one that says it stands for something Backspin did before
//!   (`Setup::on_at_first`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use backspin_contract::CONTRACT;
use backspin_contract::package::{Package, Permission, is_id};
use serde::{Deserialize, Serialize};

use crate::AppPaths;
use crate::json_file::{self, LoadNote};

/// The folder of the shipped packages, beside the programs.
pub const SHIPPED_FOLDER: &str = "addons2";
/// What makes a folder a package.
pub const PACKAGE_FILE: &str = "addon.json";
/// Its code, and the same compiled for this kind of PC.
pub const CODE_FILE: &str = "addon.wasm";
pub const COMPILED_FILE: &str = "addon.cwasm";

/// The largest description and the largest code of a package (ours).
const MOST_DESCRIPTION: u64 = 1 << 20;
const MOST_CODE: u64 = 16 << 20;

/// A package on this PC.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub package: Package,
    pub folder: PathBuf,
    /// Whether it came with Backspin.
    pub is_ours: bool,
    /// Why it cannot be used, in words for the user.
    pub problem: Option<String>,
}

/// The packages of this PC, by their names (module doc). `programs` is the folder of the
/// running program.
pub fn find(paths: &AppPaths, programs: &Path) -> Vec<Found> {
    let mut found = in_folder(&programs.join(SHIPPED_FOLDER), true);
    let ours: BTreeSet<String> = found.iter().map(|own| own.package.id.clone()).collect();
    let theirs = in_folder(&paths.user_packages_dir(), false);
    found.extend(theirs.into_iter().filter(|own| !ours.contains(&own.package.id)));
    found.sort_by(|a, b| {
        let name = |own: &Found| (own.package.name.to_lowercase(), own.package.id.clone());
        name(a).cmp(&name(b))
    });
    found
}

fn in_folder(folder: &Path, is_ours: bool) -> Vec<Found> {
    let Ok(listing) = fs::read_dir(folder) else { return Vec::new() };
    let folders = listing.flatten().map(|item| item.path());
    folders.filter_map(|folder| read(&folder, is_ours)).collect()
}

/// What the package in `folder` says of itself, or why nobody can read it, for the user; `None`
/// for a folder that is no package.
pub fn described(folder: &Path) -> Option<Result<Package, String>> {
    let file = folder.join(PACKAGE_FILE);
    let read = fs::metadata(&file).and_then(|own| {
        let is_small = own.len() <= MOST_DESCRIPTION;
        is_small.then(|| fs::read(&file)).ok_or(io::ErrorKind::FileTooLarge)?
    });
    let read = match read {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(error) => Err(error.to_string()),
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
    };
    Some(read.map_err(|error| {
        tracing::warn!("{} does not read: {error}", file.display());
        "Its description is damaged".to_owned()
    }))
}

/// The package in `folder`; `None` for a folder that is none.
pub fn read(folder: &Path, is_ours: bool) -> Option<Found> {
    let name = folder.file_name()?.to_string_lossy().into_owned();
    let (package, problem) = match described(folder)? {
        Ok(package) => {
            let problem = problem_of(&package, folder, &name);
            (package, problem)
        }
        Err(problem) => (Package::default(), Some(problem)),
    };
    // A package that cannot be used is known by its folder: its own words may be anybody's.
    let package = match &problem {
        Some(_) if package.id != name => Package { id: name.clone(), name, ..package },
        _ => package,
    };
    Some(Found { package, folder: folder.to_owned(), is_ours, problem })
}

fn problem_of(package: &Package, folder: &Path, name: &str) -> Option<String> {
    if !is_id(&package.id) || package.id != name {
        return Some(format!("Its folder is not named like it (`{}`)", package.id));
    }
    if package.contract != CONTRACT {
        let is_newer = package.contract > CONTRACT;
        let text = if is_newer {
            "It needs a newer Backspin"
        } else {
            "It was made for an older Backspin"
        };
        return Some(text.to_owned());
    }
    if fs::metadata(folder.join(CODE_FILE)).is_ok_and(|own| own.len() > MOST_CODE) {
        return Some("Its code is larger than 16 MB".to_owned());
    }
    let problem = package.setup.problems().into_iter().next()?;
    Some(format!("Its description is wrong: {problem}"))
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
        // FNV-1a: it only has to tell an add-on's own names apart.
        let mix = |sum: u64, byte| (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        let sum = name.bytes().fold(0xcbf2_9ce4_8422_2325, mix);
        spelled.truncate(LONGEST - 17);
        put(&mut spelled, format_args!("~{sum:016x}"));
    }
    // `~` at the end keeps Windows' device names and its trailing dots out of it.
    spelled.push('~');
    spelled
}

/// What the user chose about the add-ons (module doc).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub addons: BTreeMap<String, Choice>,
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
    /// Where the user let it send clips, each a place and a fingerprint of the secret in its
    /// address; the host makes and compares them.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub destinations: BTreeSet<String>,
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

    /// Whether an add-on is on (module doc).
    pub fn is_on(&self, found: &Found) -> bool {
        let choice = self.addons.get(&found.package.id).and_then(|choice| choice.is_on);
        choice.unwrap_or(found.is_on_at_first())
    }
}

impl Choice {
    /// Whether the add-on `found`, which this choice is about, is on.
    pub fn is_on(&self, found: &Found) -> bool {
        self.is_on.unwrap_or(found.is_on_at_first())
    }
}

impl Found {
    /// Whether it is on until the user says otherwise.
    fn is_on_at_first(&self) -> bool {
        self.is_ours && self.package.setup.on_at_first
    }
}

/// The usable packages that are on: what the recorder reads for its games.
pub fn switched_on(paths: &AppPaths, programs: &Path) -> Vec<Found> {
    let (choices, _) = Choices::load(paths, false);
    let mut found = find(paths, programs);
    found.retain(|own| own.problem.is_none() && choices.is_on(own));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn put(folder: &Path, id: &str, json: &str) {
        fs::create_dir_all(folder.join(id)).unwrap();
        fs::write(folder.join(id).join(PACKAGE_FILE), json).unwrap();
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
        put(&user, "tomorrow", &own("tomorrow", "Tomorrow", CONTRACT + 1));
        put(&user, "elsewhere", &own("discord", "Discord", CONTRACT));
        put(&user, "damaged", "{");
        // Nobody has to have made it with `backspin pack`.
        let wide = r#"{"permission":{"Internet":"*.com"},"reason":"to work"}"#;
        let by_hand = own("by-hand", "By hand", CONTRACT);
        put(&user, "by-hand", &by_hand.replace('}', &format!(r#","permissions":[{wide}]}}"#)));
        put(&user, "endless", &format!("{}{}", own("endless", "E", CONTRACT), " ".repeat(1 << 20)));
        put(&user, "large", &own("large", "Large", CONTRACT));
        let code = fs::File::create(user.join("large").join(CODE_FILE)).unwrap();
        code.set_len(MOST_CODE + 1).unwrap();
        fs::create_dir_all(user.join("cloud-s3")).unwrap();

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
                ("large", false, true),
                ("tomorrow", false, true),
            ]
        );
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
        put(&shipped, "game", &json("game", r#","on_at_first":true"#));
        put(&paths.user_packages_dir(), "theirs", &json("theirs", r#","on_at_first":true"#));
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
}
