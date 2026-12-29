//! The languages of an add-on: the files in `locales` of its crate, and those of every crate it
//! shares code with, the SDK first of all. The words of a crate stay its own, so an author
//! translates only what they wrote.
//!
//! `pack` puts them into one file per language; English is in the module already. `test` compares
//! the files with each other and with the code.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use backspin_contract::op::{Messages, Words};
use backspin_words::check::{faults, sources};
use backspin_words::message::By;
use backspin_words::rules;

use crate::project::Project;
use crate::{Result, complain, say};

/// The folder of the files, in the crate and in the package.
pub(crate) const FOLDER: &str = "locales";

/// A crate that may have words, by its name.
#[derive(Clone, Debug)]
pub(crate) struct Home {
    pub(crate) name: String,
    pub(crate) folder: PathBuf,
}

/// The files of a crate by their language, English first.
fn files(folder: &Path) -> Result<Vec<(String, String)>> {
    let mut files = Vec::new();
    for item in fs::read_dir(folder.join(FOLDER)).into_iter().flatten().flatten() {
        let path = item.path();
        let tag = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if path.extension().is_some_and(|kind| kind == "json") {
            let text = fs::read_to_string(&path);
            files.push((tag, text.map_err(|error| format!("{}: {error}", path.display()))?));
        }
    }
    files.sort_by_key(|(tag, _)| (tag != "en", tag.clone()));
    Ok(files)
}

/// The name and the description of the add-on in `folder`, as its file for `tag` has them.
pub(crate) fn about(folder: &Path, tag: &str) -> (Option<String>, Option<String>) {
    let file = folder.join(FOLDER).join(format!("{tag}.json"));
    let text = fs::read_to_string(file).unwrap_or_default();
    let mut words = backspin_words::read(&text).unwrap_or_default();
    (words.remove("addon.name"), words.remove("addon.description"))
}

/// Every other language that `own` or something it shares code with has.
pub(crate) fn all(own: &Project) -> Result<Vec<Words>> {
    let mut all: BTreeMap<String, Messages> = BTreeMap::new();
    for home in own.code.iter().flat_map(|code| &code.homes) {
        for (tag, text) in files(&home.folder)?.into_iter().filter(|(tag, _)| tag != "en") {
            let words = backspin_words::read(&text)
                .map_err(|error| format!("{}: {tag}.json: {error}", home.folder.display()))?;
            all.entry(tag).or_default().insert(home.name.clone(), words);
        }
    }
    Ok(all.into_iter().map(|(language, messages)| Words { language, messages }).collect())
}

/// Says what is wrong with the files of `projects`, and of what they share.
pub(crate) fn test(projects: &[Project]) -> Result {
    let homes = projects.iter().filter_map(|own| own.code.as_ref()).flat_map(|code| &code.homes);
    let homes: BTreeMap<&Path, &Home> = homes.map(|own| (own.folder.as_path(), own)).collect();
    let mut is_well = true;
    for home in homes.values() {
        for fault in wrong(&home.folder)? {
            is_well = false;
            complain(fault);
        }
        let files = files(&home.folder)?;
        let lacks = |tag: &&&str| !files.iter().any(|(own, _)| own == **tag);
        let lacks: Vec<_> = rules::KNOWN.iter().filter(lacks).copied().collect();
        if !lacks.is_empty() {
            let lacks = lacks.join(", ");
            say(format!("{} has no {lacks} in {FOLDER}; it speaks English there.", home.name));
        }
    }
    if is_well { Ok(()) } else { Err("its languages do not fit; it says above where".to_owned()) }
}

/// Whether `own` says all it says in every language its workspace asks for.
pub(crate) fn is_whole(own: &Project) -> Result {
    let mut lacks = Vec::new();
    let folders = own.code.iter().flat_map(|code| code.homes.iter().map(|own| &own.folder));
    let folders: BTreeSet<_> = own.code.iter().map(|_| &own.folder).chain(folders).collect();
    for tag in &own.languages {
        let is_told = |own: &Path| own.join(FOLDER).join(format!("{tag}.json")).is_file();
        let silent = folders.iter().filter(|own| !is_told(own));
        lacks.extend(silent.map(|own| format!("there is no {}", shown(own, tag))));
        let theme = own.package.translations.get(tag);
        if own.code.is_none() && !theme.is_some_and(|own| own.contains_key("description")) {
            lacks.push(format!("its `translations` have no `description` in `{tag}`"));
        }
    }
    if !own.languages.is_empty() {
        for folder in folders {
            lacks.extend(wrong(folder)?);
        }
    }
    if lacks.is_empty() { Ok(()) } else { Err(lacks.join("\n       ")) }
}

/// Whether `code` has settings the app shows; one that is `hidden` is said nowhere.
fn shows_settings(code: &str) -> bool {
    // Not where a comment shows how it is done.
    let mut lines = code.lines().map(str::trim);
    while lines.any(|line| line.starts_with("#[derive(") && line.contains("Settings")) {
        let mut is_hidden = false;
        for line in lines.by_ref().skip_while(|line| !line.ends_with('{')).skip(1) {
            match line {
                "}" => break,
                _ if line.starts_with("#[setting(") => is_hidden = line.contains("hidden"),
                _ if line.starts_with(['#', '/']) || line.is_empty() => {}
                _ if !is_hidden => return true,
                _ => is_hidden = false,
            }
        }
    }
    false
}

/// What is wrong with the files of the crate in `folder`, a line for each; nothing for one that
/// has none.
fn wrong(folder: &Path) -> Result<Vec<String>> {
    let files = files(folder)?;
    let files: Vec<(&str, &str)> = files.iter().map(|(tag, text)| (&**tag, &**text)).collect();
    let Some((first, english)) = files.first() else { return Ok(Vec::new()) };
    if *first != "en" {
        let english = shown(folder, "en");
        return Ok(vec![format!("{english} is missing; the others are translations of it")]);
    }
    let read = sources(&folder.join("src"));
    let (calls, code) = read.map_err(|error| format!("{}: {error}", folder.display()))?;
    let forms = |tag: &str, by: By| {
        let is_known = rules::KNOWN.contains(&tag);
        is_known.then(|| rules::forms(tag, by).to_vec())
    };
    let mut wrong = faults(&files, &calls, &forms, &|key| is_said_elsewhere(key, &code));
    let has_settings = backspin_words::read(english)
        .is_ok_and(|own| own.keys().any(|key| key.starts_with("settings.")));
    if shows_settings(&code) && !has_settings {
        wrong.push("en: the settings are said by comments in the code, in English only".to_owned());
    }
    // A fault begins with its language, or with `code` for a line of the sources.
    let placed = wrong.into_iter().map(|fault| match fault.split_once(": ") {
        Some(("code", said)) => format!("{}: {said}", near(&folder.join("src"))),
        Some((tag, said)) => format!("{}: {said}", shown(folder, tag)),
        None => fault,
    });
    Ok(placed.collect())
}

/// The file of a language, as an editor's terminal opens it from where we stand.
fn shown(folder: &Path, tag: &str) -> String {
    near(&folder.join(FOLDER).join(format!("{tag}.json")))
}

fn near(path: &Path) -> String {
    let here = std::env::current_dir().unwrap_or_default();
    path.strip_prefix(here).unwrap_or(path).display().to_string().replace('\\', "/")
}

/// Whether no `t!` says `key` because something else does: the package its name and description,
/// `#[derive(Settings)]` and `#[derive(Choices)]` the words of a field, a variant and a group.
fn is_said_elsewhere(key: &str, code: &str) -> bool {
    let mut parts = key.split('.');
    let has_word = |word: &str| {
        let parted = |c: char| !(c.is_alphanumeric() || c == '_');
        code.split(parted).any(|own| own == word)
    };
    match (parts.next(), parts.next(), parts.next()) {
        (Some("addon"), Some("name" | "description"), None) => true,
        (Some("settings" | "groups"), Some(name), _) => has_word(name),
        (Some("choices"), Some(kind), Some(variant)) => {
            has_word(&type_name(kind)) && has_word(&type_name(variant))
        }
        _ => false,
    }
}

/// `by_hand` as `ByHand`.
fn type_name(key: &str) -> String {
    let word = |word: &str| {
        let mut letters = word.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).collect::<String>())
    };
    key.split('_').filter_map(word).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project;

    /// Those of this repository, as their packages are made.
    #[test]
    fn an_add_on_of_ours_that_lacks_a_word_is_not_packed() {
        let addons = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../addons");
        let ours = project::in_reach(&addons).unwrap();
        for own in &ours {
            assert_eq!(own.languages, ["de", "es"]);
            assert_eq!(is_whole(own), Ok(()), "{}", own.package.id);
            // The list of add-ons gives a description one line, and cuts what does not fit.
            let said = own.languages.iter().map(|tag| match &own.code {
                Some(_) => about(&own.folder, tag).1,
                None => own.package.translations[tag].get("description").cloned(),
            });
            for said in said.flatten().chain([own.package.description.clone()]) {
                assert!(said.chars().count() <= 90, "{}: {said}", own.package.id);
            }
        }
        for own in ["discord", "kovaaks"] {
            let mut own = ours.iter().find(|ours| ours.package.id == own).unwrap().clone();
            own.languages.push("fr".to_owned());
            assert!(is_whole(&own).unwrap_err().contains("fr"));
        }
    }

    #[test]
    fn only_settings_the_app_shows_need_words() {
        let secret = "    #[setting(hidden)]\n    /// Kept.\n    key: Secret,\n";
        let own = |fields: &str| format!("#[derive(Settings)]\nstruct Prefs {{\n{fields}}}\n");
        assert!(!shows_settings(&own(secret)) && !shows_settings("// #[derive(Settings)]"));
        assert!(shows_settings(&own(&format!("{secret}    is_on: bool,\n"))));
        assert!(shows_settings(&format!("{}{}", own(secret), own("    is_on: bool,\n"))));
    }

    #[test]
    fn the_words_of_settings_are_found_by_their_field() {
        let code = "enum PlateColor { NearBlack } struct Prefs { by_itself: bool } group = \"pad\"";
        let is_said = |key| is_said_elsewhere(key, code);
        assert!(is_said("settings.by_itself") && is_said("settings.by_itself.hint"));
        assert!(is_said("choices.plate_color.near_black.name") && is_said("groups.pad"));
        assert!(is_said("addon.name"));
        assert!(!is_said("settings.itself") && !is_said("choices.plate_color.white"));
        assert!(!is_said("addon.title") && !is_said("page.title"));
    }
}
