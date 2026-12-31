//! A package on the disk: the file others install, and the folder that ships in `addons2`.
//!
//! **The file** ([`Made::sealed`]) is a zip with everything of the package but the machine code, which
//! every PC makes for itself: Backspin loads nobody else's (`bsp_host`'s `runner::code`).

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use backspin_contract::group::Group;
use backspin_contract::name_of;
use backspin_contract::op::Words;
use backspin_contract::package::{
    CODE_FILE, COMPILED_FILE, MOST_FILES, MOST_IN_ALL, PACKAGE_FILE, PACKED, Package, Permission,
    SettingKind, Setup,
};
use backspin_contract::place::{Contribution, Place, Stands};
use bsp_integration::Description;
use bsp_wasm::Engine;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::build::{self, Speed};
use crate::locales;
use crate::others;
use crate::project::Project;
use crate::{Result, complain, say};

/// What a package takes along as it lies in the add-on's folder.
const FOLDERS: &[&str] = &["pictures", "game"];

/// What becomes of a package, in the folder the author named or beside what cargo builds.
#[derive(Clone, Copy, Debug)]
pub(crate) enum As {
    /// One file, for others to install.
    File,
    /// A folder, as those of Backspin itself lie beside its programs.
    Folder,
}

/// Builds `projects` and writes a package for each: into `to`, or beside what cargo builds.
pub(crate) fn pack(projects: &[Project], to: Option<&Path>, how: As) -> Result {
    let left = each(projects, |engine, own, made| match how {
        As::File => write_file(own, made, to),
        As::Folder => write_folder(engine, own, made, to),
    })?;
    if left.is_empty() { Ok(()) } else { Err(format!("no package of {}", left.join(", "))) }
}

/// Everything [`pack`] looks at, without a package: the author reads what is wrong, what each adds
/// and what of that may not be what they mean.
pub(crate) fn check(projects: &[Project]) -> Result {
    let left = each(projects, |_, _, made| {
        say(made.told(None));
        Ok(())
    })?;
    if left.is_empty() { Ok(()) } else { Err(format!("look at {} again", left.join(", "))) }
}

/// Builds each, asks it what it adds and does `then` with that; the ids of those that did not get
/// so far, whose reasons the author has read.
fn each<'p>(
    projects: &'p [Project],
    then: impl Fn(&Engine, &Project, &Made) -> Result,
) -> Result<Vec<&'p str>> {
    let all: Vec<_> = projects.iter().filter(|own| own.fault.is_none()).collect();
    let engine = Engine::new().map_err(|error| error.to_string())?;
    let (mut left, mut whole) = (Vec::new(), Vec::new());
    let mut refuse = |own: &'p Project, error: String| {
        complain(format!("{}: {error}", own.package.id));
        left.push(own.package.id.as_str());
    };
    // Together, what they share is built once. When one does not build, the others still can.
    let together = build::modules(&all, Speed::Small);
    if projects.len() == 1 {
        together.clone()?;
    }
    for own in projects {
        let is_built = together.is_ok() || own.fault.is_some();
        let alone = if is_built { Ok(()) } else { build::modules(&[own], Speed::Small) };
        match alone.and_then(|()| made_of(&engine, own)) {
            Ok(made) => whole.push((own, made)),
            Err(error) => refuse(own, error),
        }
    }
    let together: Vec<_> = whole.iter().map(|(_, made)| &made.package).collect();
    for (own, made) in &whole {
        let is_fine = others::no_circle(&made.package, &together, &own.beside);
        if let Err(error) = is_fine.and_then(|()| then(&engine, own, made)) {
            refuse(own, error);
        }
    }
    Ok(left)
}

/// The package of one add-on whose module is built.
fn made_of(engine: &Engine, own: &Project) -> Result<Made> {
    let own = own.sound()?;
    // Before its words: a reason left out leaves a word without use too, and only one is the cause.
    let made = make(engine, own, build::module_of(own, Speed::Small)?.as_deref())?;
    locales::is_whole(own)?;
    Ok(made)
}

/// The file for others. The folder it is made of stays beside what cargo builds, so the next one is
/// held against it.
fn write_file(own: &Project, made: &Made, to: Option<&Path>) -> Result {
    let folder = beside(own).join(&own.package.id);
    let before = read(&folder);
    made.write_whole(&folder, None)?;
    let to = to.map_or_else(|| beside(own), Path::to_owned);
    let file = to.join(format!("{}-{}.{PACKED}", made.package.id, made.package.version));
    fs::create_dir_all(&to)
        .and_then(|()| fs::write(&file, sealed(&folder)?))
        .map_err(|error| format!("{}: {error}", file.display()))?;
    say(made.told(Some(&file)));
    before.iter().flat_map(|before| gone(before, &made.package.setup)).for_each(say);
    Ok(())
}

/// Everything in the package in `folder` as one file. The same package gives the same bytes: a zip's
/// entries have a time, and here it is none.
fn sealed(folder: &Path) -> io::Result<Vec<u8>> {
    let mut files = Vec::new();
    let mut folders = vec![String::new()];
    while let Some(inside) = folders.pop() {
        for item in fs::read_dir(folder.join(&inside))? {
            let item = item?;
            let path = format!("{inside}{}", item.file_name().to_string_lossy());
            if item.file_type()?.is_dir() {
                folders.push(path + "/");
            } else {
                files.push((path, fs::read(item.path())?));
            }
        }
    }
    files.sort();
    let bytes: usize = files.iter().map(|(_, own)| own.len()).sum();
    if files.len() > MOST_FILES || bytes as u64 > MOST_IN_ALL {
        let why = format!("Backspin takes {MOST_FILES} files of {} MB in all", MOST_IN_ALL >> 20);
        return Err(io::Error::other(why));
    }
    let mut zip = ZipWriter::new(io::Cursor::new(Vec::new()));
    for (path, bytes) in files {
        zip.start_file(path, SimpleFileOptions::default())?;
        zip.write_all(&bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}

fn write_folder(engine: &Engine, own: &Project, made: &Made, to: Option<&Path>) -> Result {
    let to = to.map_or_else(|| beside(own), Path::to_owned).join(&own.package.id);
    let before = read(&to);
    // The machine code is for the PC the tool runs on; a host makes its own where there is none.
    let own = made.module.as_ref().filter(|_| cfg!(windows));
    let compiled = own.map(|wasm| engine.compile(wasm)).transpose();
    let compiled = compiled.map_err(|error| error.to_string())?;
    made.write_whole(&to, compiled.as_deref())?;
    say(made.told(Some(&to)));
    before.iter().flat_map(|before| gone(before, &made.package.setup)).for_each(say);
    Ok(())
}

/// What the package in `folder` adds; `None` where there is none.
pub(crate) fn read(folder: &Path) -> Option<Setup> {
    let bytes = fs::read(folder.join(PACKAGE_FILE)).ok()?;
    serde_json::from_slice::<Package>(&bytes).ok().map(|own| own.setup)
}

/// A line for each thing that the package before had and this one has no more. The user's key and
/// switch lie under its id, which follows the name of its method, so a method that was only
/// renamed would lose them without a word.
pub(crate) fn gone(before: &Setup, now: &Setup) -> Vec<String> {
    let lacks = |setup: &Setup, id: &str| setup.contributions.iter().all(|own| own.id != id);
    let mut new: Vec<_> = now.contributions.iter().filter(|own| lacks(before, &own.id)).collect();
    let gone = before.contributions.iter().filter(|own| lacks(now, &own.id));
    let lines = gone.map(|gone| {
        let is_like = |own: &&Contribution| own.place == gone.place && own.game == gone.game;
        // What still has its words is the same thing, before any other of its place.
        let same = new.iter().position(|own| is_like(own) && own.title == gone.title);
        let Some(at) = same.or_else(|| new.iter().position(is_like)) else {
            return format!("  gone  `{}`", gone.id);
        };
        format!(
            "  gone  `{0}`, and `{1}` is new. Renamed? Keep the user's key and switch with \
             `.id(\"{0}\")`",
            gone.id,
            new.remove(at).id
        )
    });
    lines.collect()
}

/// `target/packages`, or the folder itself for a package without code.
fn beside(own: &Project) -> PathBuf {
    let target = own.code.as_ref().map(|code| code.target.clone());
    target.unwrap_or_else(|| own.folder.join("target")).join("packages")
}

/// A package before it is written.
pub(crate) struct Made {
    pub(crate) package: Package,
    module: Option<Vec<u8>>,
    /// What it says in other languages.
    words: Vec<Words>,
    folder: PathBuf,
}

/// Asks the module what it adds, tries its views and puts the package together.
pub(crate) fn make(engine: &Engine, own: &Project, module: Option<&Path>) -> Result<Made> {
    let mut package = own.package.clone();
    let (mut wasm, mut words) = (None, Vec::new());
    if let Some(file) = module {
        let read = fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
        words = locales::all(own)?;
        let (setup, theirs) = engine.try_out(&read, &words).map_err(|error| error.to_string())?;
        package.setup = setup;
        for (words, setup) in words.iter().zip(theirs) {
            package.learns(&words.language, in_language(&package, words, setup))?;
        }
        wasm = Some(read);
    } else {
        let problems = package.setup.problems();
        if !problems.is_empty() {
            return Err(problems.join("\n       "));
        }
    }
    others::name(&mut package.setup, &own.beside);
    // What holds for every game. That some of it is for the games of Backspin alone says the
    // running Backspin, which knows whose the package is.
    for game in &package.setup.games {
        let problems = Description::read(game)?.problems(true);
        if !problems.is_empty() {
            return Err(problems.join("\n       "));
        }
    }
    Ok(Made { package, module: wasm, words, folder: own.folder.clone() })
}

/// `package` as it says itself in the language of `words`, where its `setup` is `setup`.
fn in_language(package: &Package, words: &Words, setup: Setup) -> Package {
    let own = words.messages.get(&package.id);
    let said =
        |key: &str, english: &String| own.and_then(|own| own.get(key)).unwrap_or(english).clone();
    Package {
        name: said("addon.name", &package.name),
        description: said("addon.description", &package.description),
        setup,
        ..package.clone()
    }
}

impl Made {
    /// Writes it beside `to` and puts it there when it is whole. `compiled` is the module for this
    /// kind of PC; a host makes it itself where there is none.
    pub(crate) fn write_whole(&self, to: &Path, compiled: Option<&[u8]>) -> Result {
        let new = to.with_extension("new");
        let write = || {
            remove(&new)?;
            fs::create_dir_all(&new)?;
            self.write_into(&new)?;
            if let Some(compiled) = compiled {
                fs::write(new.join(COMPILED_FILE), compiled)?;
            }
            remove(to)?;
            place(&new, to)
        };
        write().map_err(|error| match error.kind() {
            io::ErrorKind::PermissionDenied => {
                format!("{} is in use; close the Backspin that runs from there", to.display())
            }
            _ => format!("{}: {error}", to.display()),
        })
    }

    /// Everything but the compiled module, over what is there.
    pub(crate) fn write_into(&self, to: &Path) -> io::Result<()> {
        for name in FOLDERS {
            let from = self.folder.join(name);
            if from.is_dir() {
                remove(&to.join(name))?;
                copy(&from, &to.join(name))?;
            }
        }
        let languages = to.join(locales::FOLDER);
        remove(&languages)?;
        for own in &self.words {
            fs::create_dir_all(&languages)?;
            let file = languages.join(format!("{}.json", own.language));
            fs::write(file, serde_json::to_vec(&own.messages)?)?;
        }
        if let Some(wasm) = &self.module {
            fs::write(to.join(CODE_FILE), wasm)?;
        }
        let mut json = serde_json::to_vec_pretty(&self.package)?;
        json.push(b'\n');
        fs::write(to.join(PACKAGE_FILE), json)
    }

    /// Tells one package from the next: the files it takes along by size and time.
    pub(crate) fn print(&self) -> Vec<u8> {
        let mut print = serde_json::to_vec(&self.package).unwrap_or_default();
        print.extend(self.module.iter().flatten());
        print.extend(self.words.iter().flat_map(|own| format!("{own:?}").into_bytes()));
        let mut folders: Vec<_> = FOLDERS.iter().map(|name| self.folder.join(name)).collect();
        while let Some(folder) = folders.pop() {
            for item in fs::read_dir(folder).into_iter().flatten().flatten() {
                match item.metadata() {
                    Ok(about) if about.is_dir() => folders.push(item.path()),
                    about => {
                        print.extend(format!("{about:?}{}", item.path().display()).into_bytes());
                    }
                }
            }
        }
        print
    }

    /// What the author reads: the size, whom it needs, what it adds and what it may.
    fn told(&self, to: Option<&Path>) -> String {
        let own = &self.package;
        let size = self
            .module
            .as_ref()
            .map_or("no code".to_owned(), |wasm| format!("{} KB", wasm.len().div_ceil(1024)));
        let adds = adds(&own.setup).into_iter().map(|line| format!("  adds  {line}"));
        let wishes = own.setup.permissions.iter();
        let may = wishes.map(|wish| format!("  may   {}, {}", may(&wish.permission), wish.reason));
        let head = format!("\n{} {}  ({size})", own.name, own.version);
        let to = to.map(|to| format!("  in    {}", to.display()));
        let lines = std::iter::once(head).chain(others::told(&own.setup)).chain(adds).chain(may);
        let lines = lines.chain(hints(&own.setup)).chain(others::hints(own));
        lines.chain(to).collect::<Vec<_>>().join("\n")
    }
}

/// A line for each thing that is no mistake and may not be what its author means: a group that only
/// looks like one of Backspin's, words for standing alone in no group, and pages of one group nobody
/// can tell apart.
pub(crate) fn hints(setup: &Setup) -> Vec<String> {
    let groups = setup.contributions.iter().filter_map(|own| Some((own, own.group.as_ref()?)));
    let groups = groups.flat_map(|(own, group)| {
        let hints = bsp_groups::hints(group).into_iter();
        hints.map(|hint| format!("  look  `{}`: {hint}", own.id))
    });
    groups.chain(alone(setup)).chain(same_pages(setup)).collect()
}

/// Those with `.alone(..)` and no group: it takes the place of the title, which nobody sees then.
fn alone(setup: &Setup) -> impl Iterator<Item = String> {
    let all = setup.contributions.iter();
    all.filter(|own| !own.alone.is_empty() && own.group.is_none()).map(|own| {
        format!(
            "  look  `{}`: `.alone(\"{}\")` is for one in a group; say which with `.group(..)`, or \
             make it the title",
            own.id, own.alone
        )
    })
}

/// The pages that stand in one group under one title: the switch between them then says the add-on's
/// name for each.
fn same_pages(setup: &Setup) -> Vec<String> {
    let is_one = |own: &&Contribution| {
        matches!(own.place, Place::Page | Place::Settings) && own.group.is_some()
    };
    let path = |own: &Contribution| own.group.as_ref().map(Group::path);
    let pages: Vec<_> = setup.contributions.iter().filter(is_one).collect();
    let line = |(at, own): (usize, &&Contribution)| {
        let is_same = |before: &&&Contribution| {
            (&before.place, &before.title, path(before)) == (&own.place, &own.title, path(own))
        };
        let first = pages.iter().take(at).find(is_same)?;
        Some(format!(
            "  look  `{}`: it stands beside `{}` in one group and has its title; give each its own",
            own.id, first.id
        ))
    };
    pages.iter().enumerate().filter_map(line).collect()
}

fn adds(setup: &Setup) -> Vec<String> {
    let mut lines: Vec<_> = setup.contributions.iter().map(added).collect();
    if !setup.settings.is_empty() {
        let secrets = setup.settings.iter();
        let secrets = secrets.filter(|own| matches!(own.kind, SettingKind::Secret { .. })).count();
        let kept = if secrets == 0 { "" } else { ", secrets kept by Windows" };
        lines.push(format!("settings ({}{kept})", setup.settings.len()));
    }
    lines.extend(setup.provides.iter().map(|name| format!("the interface {name}, for others")));
    lines
}

fn added(own: &Contribution) -> String {
    let place = match &own.place {
        Place::Region(name) => match own.stands {
            Stands::Beside | Stands::Newer => format!("to {name}"),
            Stands::Around => format!("around {name}"),
            Stands::Instead => format!("instead of {name}"),
        },
        place => words(&name_of(place)),
    };
    let title = if own.title.is_empty() { String::new() } else { format!(": {}", own.title) };
    let game = own.game.as_ref().map(|game| format!(" (for {game})")).unwrap_or_default();
    let key = own.key.as_ref().map(|key| format!(", {key}")).unwrap_or_default();
    format!("{place}{title}{game}{key}  [{}]", own.id)
}

fn may(own: &Permission) -> String {
    match own {
        Permission::Internet(host) => format!("reach {host}"),
        Permission::Entered(key) => format!("reach the address the user enters as `{key}`"),
        Permission::Files(root) => format!("read {root}"),
        other => words(&name_of(other)),
    }
}

/// A name of the contract as people read it: `ClipMenu` as `clip menu`.
fn words(name: &str) -> String {
    let mut words = String::new();
    for letter in name.chars() {
        if letter.is_ascii_uppercase() && !words.is_empty() {
            words.push(' ');
        }
        words.push(letter.to_ascii_lowercase());
    }
    words
}

/// Gives the folder `new` the name `to`. Windows refuses it while a virus scanner or the search index
/// still reads one of the files just written, which it does for some milliseconds.
#[expect(clippy::disallowed_methods, reason = "nothing tells when another program lets a file go")]
fn place(new: &Path, to: &Path) -> io::Result<()> {
    const TRIES: u32 = 20;
    for _ in 1..TRIES {
        match fs::rename(new, to) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done,
        }
    }
    fs::rename(new, to)
}

/// Removes a folder of ours; one that is not there is fine.
fn remove(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for item in fs::read_dir(from)? {
        let item = item?;
        let target = to.join(item.file_name());
        if item.file_type()?.is_dir() {
            copy(&item.path(), &target)?;
        } else {
            fs::copy(item.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use backspin_contract::group::Step;

    use super::*;

    #[test]
    fn a_method_that_was_renamed_is_told_with_the_line_that_keeps_the_users_key() {
        let setup = |own: &[(&str, Place, &str)]| {
            let own = own.iter();
            let own = own.map(|(id, place, title)| Contribution::new(*id, place.clone(), *title));
            Setup { contributions: own.collect(), ..Setup::default() }
        };
        let before = setup(&[
            ("command-try-now", Place::Command, "Try the light"),
            ("command-off", Place::Command, "Off"),
            ("card-badge", Place::Card, ""),
        ]);
        let now = setup(&[
            ("command-on", Place::Command, "On"),
            ("command-test-light", Place::Command, "Try the light"),
        ]);
        let said = gone(&before, &now);
        assert_eq!(
            said[0],
            "  gone  `command-try-now`, and `command-test-light` is new. Renamed? Keep the user's \
             key and switch with `.id(\"command-try-now\")`"
        );
        assert!(said[1].contains("`command-off`, and `command-on` is new"), "{said:?}");
        assert_eq!(said[2], "  gone  `card-badge`");
        assert_eq!(gone(&before, &before), Vec::<String>::new());
    }

    #[test]
    fn who_stands_in_an_area_is_told_with_how_it_stands_there() {
        let own = |area: &str| {
            let place = Place::Region(area.to_owned());
            let own = Contribution::new("mine", place, "Mine");
            Contribution { stands: Stands::Instead, ..own }
        };
        let contributions = ["backspin/player", "league/match"].map(own);
        let setup = Setup { contributions: contributions.into(), ..Setup::default() };
        assert_eq!(hints(&setup), [""; 0], "nothing to look at");
        assert_eq!(adds(&setup)[0], "instead of backspin/player: Mine  [mine]");
    }

    #[test]
    fn a_group_that_looks_like_one_of_backspins_is_told() {
        let step = Step { key: "upload".into(), word: "Uploads".into(), ..Step::default() };
        let group = Some(Group(vec![step]));
        let own = Contribution { group, ..Contribution::new("nas", Place::ClipMenu, "NAS") };
        let said = hints(&Setup { contributions: vec![own], ..Setup::default() });
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("  look  `nas`: the group `upload`"), "{said:?}");
        assert!(said[0].ends_with("`group::UPLOADS`"), "{said:?}");
    }

    #[test]
    fn words_nobody_reads_and_pages_nobody_tells_apart_are_told() {
        let uploads = || Some(Group(vec![Step { key: "uploads".into(), ..Step::default() }]));
        let page = |id: &str, title: &str| Contribution {
            group: uploads(),
            ..Contribution::new(id, Place::Settings, title)
        };
        let entry = |id: &str, group: Option<Group>| Contribution {
            group,
            alone: "Upload to the NAS".into(),
            ..Contribution::new(id, Place::ClipMenu, "NAS")
        };
        let contributions = vec![
            page("account", "NAS"),
            page("rules", "Rules"),
            page("folders", "NAS"),
            entry("upload", uploads()),
            entry("send", None),
        ];
        let said = hints(&Setup { contributions, ..Setup::default() });
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].starts_with("  look  `send`: `.alone(\"Upload to the NAS\")`"), "{said:?}");
        assert!(said[1].starts_with("  look  `folders`: it stands beside `account`"), "{said:?}");
    }
}
