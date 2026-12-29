//! The languages of an add-on: the files in `locales` of its crate, and those of every crate it
//! shares code with, the SDK first of all. The words of a crate stay its own, so an author
//! translates only what they wrote.
//!
//! `pack` puts them into one file per language; English is in the module already. `test` compares
//! the files with each other and with the code.

use std::collections::BTreeMap;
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

/// The name and the description of the add-on in `folder`, as its English file has them.
pub(crate) fn about(folder: &Path) -> (Option<String>, Option<String>) {
    let text = fs::read_to_string(folder.join(FOLDER).join("en.json")).unwrap_or_default();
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
            complain(format!("{}: {FOLDER}: {fault}", home.name));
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

/// What is wrong with the files of the crate in `folder`, a line for each; nothing for one that
/// has none.
fn wrong(folder: &Path) -> Result<Vec<String>> {
    let files = files(folder)?;
    let files: Vec<(&str, &str)> = files.iter().map(|(tag, text)| (&**tag, &**text)).collect();
    let Some((first, english)) = files.first() else { return Ok(Vec::new()) };
    if *first != "en" {
        return Ok(vec!["en.json is missing; the others are translations of it".to_owned()]);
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
    // Not where a comment shows how it is done.
    let mut lines = code.lines().map(str::trim_start);
    if lines.any(|line| line.starts_with("#[derive(") && line.contains("Settings")) && !has_settings
    {
        wrong.push("en: the settings are said by comments in the code, in English only".to_owned());
    }
    Ok(wrong)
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

    /// The add-ons of this repository and what they share.
    #[test]
    fn every_language_of_ours_has_every_word() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let shared = [root.join("crates/backspin")];
        let addons = fs::read_dir(root.join("addons")).unwrap().map(|own| own.unwrap().path());
        let mut said = Vec::new();
        for folder in addons.chain(shared).filter(|own| own.join(FOLDER).is_dir()) {
            let name = folder.file_name().unwrap().to_string_lossy().into_owned();
            let files = files(&folder).unwrap();
            let tags: Vec<_> = files.iter().map(|(tag, _)| tag.as_str()).collect();
            assert_eq!(tags, ["en", "de", "es"], "{name}");
            said.extend(wrong(&folder).unwrap().iter().map(|fault| format!("{name}: {fault}")));
        }
        assert!(said.is_empty(), "\n{}", said.join("\n"));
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
