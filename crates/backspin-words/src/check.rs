//! The files of a crate against each other and against its sources. Every fault at once:
//!
//! - a message that does not read, or an amount that lacks a form its language has;
//! - a key one language has and another lacks, or one whose values differ between them;
//! - a `t!`, `kept!` or `text!` in the sources whose key no file has, or whose values are not the
//!   message's;
//! - a key no source names, so words go with the code that showed them.
//!
//! **A key built at run time** cannot be read from the sources; there is no such call: a choice
//! between messages is a `match` over `t!` or `text!`, or a `select` in one message.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::{fs, io, iter};

use crate::message::{By, Message};

/// A `t!`, `kept!` or `text!` in the sources: its key and, but for a `text!`, the names of its
/// values.
#[derive(Debug, PartialEq, Eq)]
pub struct Call {
    pub key: String,
    pub names: Option<BTreeSet<String>>,
}

/// The forms of the amounts and ranks of a language; `None` for a language nobody speaks here.
pub type Forms<'f> = &'f dyn Fn(&str, By) -> Option<Vec<&'static str>>;

/// The calls in every `.rs` file below `folder`, and their text.
pub fn sources(folder: &Path) -> io::Result<(Vec<Call>, String)> {
    let (mut calls, mut all) = (Vec::new(), String::new());
    for source in rust_files(folder)? {
        let text = fs::read_to_string(&source)?;
        calls.extend(calls_in(&text));
        all.push_str(&text);
    }
    Ok((calls, all))
}

fn rust_files(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            files.extend(rust_files(&path)?);
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// The faults of `files`, each a tag with its JSON and the source language first. `is_named` says
/// of a key no call has whether something else uses it.
pub fn faults(
    files: &[(&str, &str)],
    calls: &[Call],
    forms: Forms<'_>,
    is_named: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut faults = Vec::new();
    let read: Vec<(&str, BTreeMap<String, String>)> =
        files.iter().map(|(tag, json)| (*tag, read(tag, json, &mut faults))).collect();
    let read: Vec<(&str, BTreeMap<&str, Message<'_>>)> =
        read.iter().map(|(tag, file)| (*tag, messages(tag, file, forms, &mut faults))).collect();
    let Some(((_, source), others)) = read.split_first() else { return faults };
    for (tag, other) in others {
        for key in source.keys().filter(|key| !other.contains_key(*key)) {
            faults.push(format!("{tag}: `{key}` is missing"));
        }
        for (key, message) in other {
            match source.get(key) {
                None => faults.push(format!("{tag}: `{key}` is not in en")),
                Some(en) if en.names() != message.names() => faults.push(format!(
                    "{tag}: `{key}` takes {:?}, en takes {:?}",
                    message.names(),
                    en.names()
                )),
                Some(_) => {}
            }
        }
    }
    for Call { key, names } in calls {
        match (source.get(key.as_str()), names) {
            (None, _) => faults.push(format!("code: no message `{key}`")),
            (Some(message), Some(names))
                if !message.names().into_iter().eq(names.iter().map(String::as_str)) =>
            {
                faults.push(format!("code: `{key}` takes {:?}, given {names:?}", message.names()));
            }
            _ => {}
        }
    }
    let named: BTreeSet<&str> = calls.iter().map(|call| call.key.as_str()).collect();
    let unused = source.keys().filter(|key| !named.contains(*key) && !is_named(key));
    faults.extend(unused.map(|key| format!("en: no code says `{key}`")));
    faults
}

fn read(tag: &str, json: &str, faults: &mut Vec<String>) -> BTreeMap<String, String> {
    crate::read(json).unwrap_or_else(|error| {
        faults.push(format!("{tag}: the file is no JSON: {error}"));
        BTreeMap::new()
    })
}

fn messages<'f>(
    tag: &str,
    file: &'f BTreeMap<String, String>,
    forms: Forms<'_>,
    faults: &mut Vec<String>,
) -> BTreeMap<&'f str, Message<'f>> {
    if forms(tag, By::Amount).is_none() {
        faults.push(format!("{tag}: no language of the app"));
        return BTreeMap::new();
    }
    let mut read = BTreeMap::new();
    for (key, words) in file {
        match Message::parse(words) {
            Ok(message) => {
                let own = |by| forms(tag, by).unwrap_or_default();
                if let Some((by, form)) = message.missing_form(own) {
                    let all: Vec<_> = own(by).iter().map(|own| format!("{own} {{..}}")).collect();
                    faults.push(format!(
                        "{tag}: `{key}` has an amount without `{form}`; `{tag}` needs {}",
                        all.join(" ")
                    ));
                }
                read.insert(key.as_str(), message);
            }
            Err(error) => faults.push(format!("{tag}: `{key}`: {error}")),
        }
    }
    read
}

/// The calls in a source text. Lines that are comments are left out.
pub fn calls_in(source: &str) -> Vec<Call> {
    let lines = source.lines().filter(|line| !line.trim_start().starts_with("//"));
    let code: String = lines.flat_map(|line| [line, "\n"]).collect();
    let calls = code.match_indices("t!(").filter_map(|(at, found)| {
        let before = code.get(..at)?;
        let is_text = before.ends_with("tex");
        let start = ["tex", "kep"].iter().find_map(|name| before.strip_suffix(name));
        let start = start.unwrap_or(before);
        // `format!(` and `assert!(` end in the same letters; `bsp_i18n::t!(` is a call.
        if start.ends_with(|last: char| last.is_alphanumeric() || last == '_') {
            return None;
        }
        let rest = code.get(at + found.len()..)?.trim_start().strip_prefix('"')?;
        let (key, rest) = rest.split_once('"')?;
        Some(Call { key: key.to_owned(), names: (!is_text).then(|| names(rest)) })
    });
    calls.collect()
}

/// The names of the values after a key, up to the bracket that closes the call.
fn names(rest: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let (mut depth, mut in_text, mut last) = (0_u32, false, ' ');
    let mut value = String::new();
    for next in rest.chars().chain(iter::once(')')) {
        let is_quote = next == '"' && last != '\\';
        in_text ^= is_quote;
        let ends = !in_text && depth == 0 && matches!(next, ',' | ')');
        if ends {
            let name: String =
                value.trim().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if !name.is_empty() {
                names.insert(name);
            }
            value.clear();
            if next == ')' {
                break;
            }
        } else {
            match next {
                '(' | '[' | '{' if !in_text => depth += 1,
                ')' | ']' | '}' if !in_text => depth = depth.saturating_sub(1),
                _ => {}
            }
            value.push(next);
        }
        last = next;
    }
    names
}
