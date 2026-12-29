//! The third-party notices file read into what the licences dialog lists: every package once, by
//! its name and version, with its licence expression, its source, the programs that hold it and the
//! licence texts the file gives it; the notices of what no package brings (the Inter font, the SDK
//! headers) are entries of their own among them.
//!
//! The format is `scripts/notices.sh`'s (its header): a program's heading between two lines of
//! 80 `#`, a licence block after a line of 80 `=` and `License: <name> (<id>)` with its `Used by:`
//! lines, a notice block after the same line and `Notice: <title> (<id>)` with its `Source:` and
//! `In:` lines. One package sits in several programs' sections and, under an `AND` expression,
//! in several licence blocks of one; it is listed once with all of them. A file of another form
//! gives what can be read of it and never panics: a line that fits no part is skipped.
//!
//! The texts are slices of the embedded file, not copies; the parse runs once, when the page
//! first asks (`super::About::notices`).

use std::collections::HashMap;

use bsp_i18n::t;
/// The line before a licence or a notice block, and the one around a program's heading.
const BLOCK_RULE: &str =
    "================================================================================";
const PROGRAM_RULE: &str =
    "################################################################################";

/// The notices as the dialog lists them (module doc).
#[derive(Debug, Default)]
pub(crate) struct Notices {
    /// Sorted by name, case aside, then version.
    pub packages: Vec<Package>,
    pub licences: Vec<Licence>,
}

/// One licence text and its title, "Mozilla Public License 2.0 (MPL-2.0)".
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Licence {
    pub title: String,
    pub text: &'static str,
}

/// One package, or one notice (module doc).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Package {
    pub name: String,
    /// Empty for a notice.
    pub version: String,
    /// The licence expression in words: "MIT or Apache-2.0".
    pub licence: String,
    /// Where its source is; empty when the file names none.
    pub source: String,
    /// The programs that hold it, in the file's order.
    pub programs: Vec<String>,
    /// Its licence texts, places in [`Notices::licences`].
    pub texts: Vec<usize>,
    /// Its name, licence and licence titles in lower case, one space between words, for the
    /// search.
    words: String,
}

impl Package {
    /// The licence expression in the language in use: "MIT oder Apache-2.0" in German.
    pub(crate) fn licence_words(&self) -> String {
        let said = |words: String, (english, own): (&str, &str)| {
            words.replace(&format!(" {english} "), &format!(" {own} "))
        };
        [("or", t!("licences.or")), ("and", t!("list.join")), ("with", t!("licences.with"))]
            .into_iter()
            .fold(self.licence.clone(), said)
    }

    /// Whether every word of `query` (trimmed, lower case) starts a word of its name or licence:
    /// "mpl" finds MPL-2.0 but not "simplecss", "symph" finds the symphonia crates.
    pub(crate) fn matches(&self, query: &str) -> bool {
        let starts = |word: &str| self.words.split(' ').any(|own| own.starts_with(word));
        query.split_whitespace().all(starts)
    }
}

impl Notices {
    /// The packages `query` (trimmed, lower case) finds, as places in [`Self::packages`]; all of
    /// them for an empty one.
    pub(crate) fn found(&self, query: &str) -> Vec<usize> {
        (0..self.packages.len())
            .filter(|at| self.packages.get(*at).is_some_and(|package| package.matches(query)))
            .collect()
    }

    /// The titles of `package`'s licences, " and " between them.
    pub(crate) fn titles(&self, package: &Package) -> String {
        let titles: Vec<&str> = package
            .texts
            .iter()
            .filter_map(|at| self.licences.get(*at))
            .map(|licence| licence.title.as_str())
            .collect();
        titles.join(&format!(" {} ", t!("list.join")))
    }

    /// `package`'s licence text; several each under its title.
    pub(crate) fn text(&self, package: &Package) -> String {
        let licences: Vec<&Licence> =
            package.texts.iter().filter_map(|at| self.licences.get(*at)).collect();
        match licences.as_slice() {
            [one] => one.text.to_owned(),
            many => {
                let parts: Vec<String> = many
                    .iter()
                    .map(|licence| format!("{}\n\n{}", licence.title, licence.text))
                    .collect();
                parts.join("\n\n\n")
            }
        }
    }
}

/// One line of the file and where it starts.
#[derive(Clone, Copy)]
struct Line {
    at: usize,
    text: &'static str,
}

/// Reads the notices file `text` (module doc).
pub(crate) fn parse(text: &'static str) -> Notices {
    let lines = lines_of(text);
    let mut reader = Reader::default();
    let mut index = 0;
    while let Some(line) = lines.get(index) {
        let next = |step: usize| lines.get(index + step).map_or("", |line| line.text);
        if line.text == PROGRAM_RULE
            && next(2) == PROGRAM_RULE
            && let Some(program) = next(1).strip_prefix("Program: ")
        {
            reader.program = Some(program.trim().to_owned());
            index += 3;
            continue;
        }
        if line.text == BLOCK_RULE && is_block_head(next(1)) {
            let end = block_end(&lines, index + 1);
            let block = lines.get(index + 1..end).unwrap_or_default();
            let after = lines.get(end).map_or(text.len(), |line| line.at);
            reader.block(text, block, after);
            index = end;
            continue;
        }
        index += 1;
    }
    reader.finish()
}

fn lines_of(text: &'static str) -> Vec<Line> {
    let mut at = 0;
    text.split_inclusive('\n')
        .map(|raw| {
            let line = Line { at, text: raw.trim_end_matches(['\n', '\r']) };
            at += raw.len();
            line
        })
        .collect()
}

fn is_block_head(line: &str) -> bool {
    line.starts_with("License: ") || line.starts_with("Notice: ")
}

/// Where the block whose head is at `head` ends: at the next block's or program's rule.
fn block_end(lines: &[Line], head: usize) -> usize {
    let starts = |at: usize| {
        let (Some(rule), Some(next)) = (lines.get(at), lines.get(at + 1)) else { return false };
        (rule.text == BLOCK_RULE && is_block_head(next.text))
            || (rule.text == PROGRAM_RULE && next.text.starts_with("Program: "))
    };
    (head + 1..lines.len()).find(|at| starts(*at)).unwrap_or(lines.len())
}

/// "Mozilla Public License 2.0 (MPL-2.0)" as its name and id.
fn name_and_id(title: &str) -> (&str, &str) {
    match title.rsplit_once(" (") {
        Some((name, id)) => (name.trim(), id.trim_end_matches(')').trim()),
        None => (title.trim(), ""),
    }
}

/// An SPDX expression in words: "MIT OR Apache-2.0" as "MIT or Apache-2.0".
fn in_words(expression: &str) -> String {
    expression.replace(" OR ", " or ").replace(" AND ", " and ").replace(" WITH ", " with ")
}

#[derive(Default)]
struct Reader {
    program: Option<String>,
    packages: Vec<Package>,
    by_key: HashMap<(String, String), usize>,
    licences: Vec<Licence>,
    by_text: HashMap<(String, &'static str), usize>,
}

impl Reader {
    /// One block of `text`: its head line and the lines after it, the next part starting at
    /// `after`.
    fn block(&mut self, text: &'static str, block: &[Line], after: usize) {
        let Some((head, rest)) = block.split_first() else { return };
        if let Some(title) = head.text.strip_prefix("License: ") {
            self.licence_block(text, title, rest, after);
        } else if let Some(title) = head.text.strip_prefix("Notice: ") {
            self.notice_block(text, title, rest, after);
        }
    }

    /// A licence block: its packages from `Used by:` to the first blank line, then its text.
    fn licence_block(&mut self, text: &'static str, title: &str, rest: &[Line], after: usize) {
        let (_, id) = name_and_id(title);
        let start = rest.iter().position(|line| line.text == "Used by:").map_or(0, |at| at + 1);
        let used = rest.get(start..).unwrap_or_default();
        let count = used.iter().position(|line| line.text.trim().is_empty()).unwrap_or(used.len());
        let body = used.get(count..).and_then(|lines| lines.first()).map_or(after, |line| line.at);
        let licence = self.licence(title, text.get(body..after).unwrap_or_default());
        for line in used.get(..count).unwrap_or_default() {
            let mut fields = line.text.trim().split(" | ");
            let mut name_version = fields.next().unwrap_or_default().split_whitespace();
            let (Some(name), Some(version)) = (name_version.next(), name_version.next()) else {
                continue;
            };
            let expression = fields.next().unwrap_or_default().trim();
            let source = fields.next().unwrap_or_default().trim();
            let licence_words = in_words(if expression.is_empty() { id } else { expression });
            let entry = Entry { name, version, licence: &licence_words, source };
            self.add(&entry, self.program.clone(), licence);
        }
    }

    /// A notice block: its `Source:` and `In:` lines, then its text after the blank line.
    fn notice_block(&mut self, text: &'static str, title: &str, rest: &[Line], after: usize) {
        let (name, id) = name_and_id(title);
        let field = |key: &str| {
            rest.iter().find_map(|line| line.text.strip_prefix(key)).unwrap_or_default().trim()
        };
        let (source, programs) = (field("Source: "), field("In: "));
        let blank = rest.iter().position(|line| line.text.trim().is_empty());
        let body = blank.and_then(|at| rest.get(at + 1)).map_or(after, |line| line.at);
        let licence = self.licence(title, text.get(body..after).unwrap_or_default());
        let entry = Entry { name, version: "", licence: id, source };
        for program in programs.split(", ").filter(|program| !program.is_empty()) {
            self.add(&entry, Some(program.to_owned()), licence);
        }
    }

    /// The place of the licence `title` with `text` (trimmed), each text once.
    fn licence(&mut self, title: &str, text: &'static str) -> usize {
        let text = text.trim_matches(['\n', '\r']).trim_end();
        let key = (title.to_owned(), text);
        if let Some(at) = self.by_text.get(&key) {
            return *at;
        }
        let at = self.licences.len();
        self.licences.push(Licence { title: title.to_owned(), text });
        self.by_text.insert(key, at);
        at
    }

    /// `entry` in `program` under `licence`: a new package, or one more place of a known one.
    fn add(&mut self, entry: &Entry<'_>, program: Option<String>, licence: usize) {
        let key = (entry.name.to_owned(), entry.version.to_owned());
        let at = *self.by_key.entry(key).or_insert_with(|| {
            self.packages.push(Package {
                name: entry.name.to_owned(),
                version: entry.version.to_owned(),
                licence: entry.licence.to_owned(),
                source: entry.source.to_owned(),
                programs: Vec::new(),
                texts: Vec::new(),
                words: String::new(),
            });
            self.packages.len() - 1
        });
        let Some(package) = self.packages.get_mut(at) else { return };
        if let Some(program) = program.filter(|program| !package.programs.contains(program)) {
            package.programs.push(program);
        }
        if !package.texts.contains(&licence) {
            package.texts.push(licence);
        }
    }

    fn finish(mut self) -> Notices {
        for package in &mut self.packages {
            let mut words = format!("{} {}", package.name, package.licence);
            for licence in package.texts.iter().filter_map(|at| self.licences.get(*at)) {
                words.push(' ');
                words.push_str(&licence.title);
            }
            let is_apart = |c: char| c.is_whitespace() || "()\",|/".contains(c);
            let lower = words.to_lowercase();
            package.words =
                lower.split(is_apart).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
        }
        self.packages.sort_by(|a, b| {
            let by_name = a.name.to_lowercase().cmp(&b.name.to_lowercase());
            by_name.then_with(|| a.version.cmp(&b.version))
        });
        Notices { packages: self.packages, licences: self.licences }
    }
}

/// A package line's parts.
struct Entry<'a> {
    name: &'a str,
    version: &'a str,
    licence: &'a str,
    source: &'a str,
}

#[cfg(test)]
mod tests {
    use super::{Notices, parse};

    const SHIPPED: &str = include_str!("../../../../assets/notices/THIRD-PARTY-NOTICES.txt");

    fn find<'a>(notices: &'a Notices, name: &str) -> &'a super::Package {
        let found = notices.packages.iter().find(|package| package.name == name);
        found.unwrap_or_else(|| panic!("{name} is in the notices"))
    }

    /// The workspace's own crates, by the folders under `crates/` and `tools/`.
    fn own_crates() -> Vec<String> {
        let root = std::path::Path::new(
            &std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets the manifest dir"),
        )
        .join("../..");
        let mut names = Vec::new();
        for folder in ["crates", "tools"] {
            for entry in std::fs::read_dir(root.join(folder)).unwrap() {
                names.push(entry.unwrap().file_name().to_string_lossy().into_owned());
            }
        }
        assert!(names.iter().any(|name| name == "ui-settings"), "{names:?}");
        names
    }

    /// The shipped file: the known crates of every program and the notices, each with a licence
    /// and its text, none of the workspace's own crates, every package once.
    #[test]
    fn the_shipped_notices_list_each_package_once_with_its_licence_and_none_of_ours() {
        let notices = parse(SHIPPED);
        assert!(notices.packages.len() > 100, "{} packages", notices.packages.len());
        for name in ["egui", "eframe", "windows-sys", "symphonia-core"] {
            let package = find(&notices, name);
            assert!(!package.version.is_empty() && !package.licence.is_empty(), "{package:?}");
        }
        let egui = find(&notices, "egui");
        assert!(egui.programs.contains(&"Backspin.exe".to_owned()), "{:?}", egui.programs);
        assert!(egui.source.starts_with("https://"), "{}", egui.source);
        let inter = find(&notices, "Inter font");
        assert_eq!((inter.version.as_str(), inter.licence.as_str()), ("", "OFL-1.1"));
        assert_eq!(inter.programs, ["Backspin.exe", "Backspin Recorder.exe", "Backspin Setup.exe"]);
        assert!(notices.text(inter).contains("SIL OPEN FONT LICENSE"), "the font's text");
        let amf = find(&notices, "AMD Advanced Media Framework headers");
        assert_eq!(amf.programs, ["Backspin Recorder.exe", "Backspin.exe", "Backspin Host.exe"]);
        let analog = find(&notices, "AnalogSense JavaScript SDK");
        assert_eq!(analog.licence, "MIT");
        assert!(notices.text(analog).contains("Calamity, Inc."), "the SDK's notice");
        let ours = own_crates();
        let mut seen = std::collections::HashSet::new();
        for package in &notices.packages {
            assert!(!ours.contains(&package.name), "{} is our own crate", package.name);
            assert!(seen.insert((&package.name, &package.version)), "{} twice", package.name);
            assert!(!package.texts.is_empty(), "{} has a licence", package.name);
            assert!(!notices.text(package).trim().is_empty(), "{} has its text", package.name);
        }
        let symphonia = notices.found("symph");
        assert!(symphonia.len() >= 2, "{symphonia:?}");
    }

    /// A file of another form parses to what it can and never panics.
    #[test]
    fn a_malformed_file_parses_to_what_it_can() {
        let rule = "=".repeat(80);
        let hashes = "#".repeat(80);
        let cut = format!(
            "{hashes}\nProgram: A.exe\n{hashes}\n{rule}\nLicense: MIT License (MIT)\n\nUsed by:\n  \
             good 1.0.0 | MIT | https://example.org\n  broken\n  bare 2.0.0\n\nThe text.\n{rule}\n\
             License: (\n{rule}\nNotice: \n{rule}\n"
        );
        let text: &'static str = Box::leak(cut.into_boxed_str());
        let notices = parse(text);
        let names: Vec<&str> =
            notices.packages.iter().map(|package| package.name.as_str()).collect();
        assert_eq!(names, ["bare", "good"]);
        assert_eq!(notices.text(&notices.packages[1]), "The text.");
        assert_eq!(notices.packages[0].licence, "MIT", "no expression: the block's id");
        for broken in ["", "\n\n", "License: x", &rule, &format!("{rule}\nLicense: x"), "\u{feff}"]
        {
            let text: &'static str = Box::leak(broken.to_owned().into_boxed_str());
            let _parsed = parse(text);
        }
    }
}
