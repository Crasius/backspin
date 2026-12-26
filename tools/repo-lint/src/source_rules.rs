//! Line-anchored rules on one lexed file: role-suffix type names and vague module names
//! (RS-DONT-08), unsafe outside platform modules (RS-DONT-03), `deny(warnings)` in source
//! (RS-DONT-07), TODO comments (AGENTS.md, Done), `block_on` in shipped app and hot-path code
//! (RS-DONT-06), Win32 APIs that reach into another process (AC-01, `anticheat`), and tests that
//! wait on time (RS-TEST-08, `test_clock`).
//! A finding of these rules can be waived at its line with
//! `// repo-lint: expect(RL007) <reason>` on that line or the line above; an expectation that
//! matches nothing is itself a finding, so waivers can only shrink.

use crate::boundary::anticheat;
use crate::finding::{Finding, Rule};
use crate::items::attribute;
use crate::test_clock;
use crate::tree::Source;

const ROLE_SUFFIXES: &[&str] = &["Manager", "Service", "Helper", "Handler"];
const VAGUE_MODULES: &[&str] = &["utils", "util", "helpers", "helper", "common", "misc"];
const EXPECT_MARKER: &str = "repo-lint: expect(";
/// The recording hot path besides the UI: crates whose threads feed the capture, encode and
/// audio pipelines, where a blocked thread drops frames or samples (`bsp-sdk`: the AMF and oneVPL
/// calls the encoder makes per frame).
const HOT_PATH_CRATES: &[&str] =
    &["bsp-capture", "bsp-encode", "bsp-sdk", "bsp-audio", "bsp-engine"];

/// Shipped code where `block_on` would stall a thread something else waits on: the `bsp-app` bin,
/// every `ui-*` crate, and the recording hot path (`HOT_PATH_CRATES`).
fn is_app_source(path: &str) -> bool {
    let Some((name, inner)) = path.strip_prefix("crates/").and_then(|rest| rest.split_once('/'))
    else {
        return false;
    };
    let watched = name == "bsp-app" || name.starts_with("ui-") || HOT_PATH_CRATES.contains(&name);
    watched && inner.starts_with("src/")
}

/// Checks one file; `file_is_test` says the whole file is test-only code (module tree).
pub fn check_source(path: &str, source: &Source, file_is_test: bool) -> Vec<Finding> {
    let mut findings = Vec::new();
    role_suffixes(path, source, &mut findings);
    vague_modules(path, source, &mut findings);
    unsafe_outside_platform(path, source, &mut findings);
    deny_warnings(path, source, &mut findings);
    todo_comments(path, source, &mut findings);
    if !file_is_test {
        block_on(path, source, &mut findings);
    }
    anticheat::check(path, source, &mut findings);
    test_clock::check(path, source, file_is_test, &mut findings);
    apply_expectations(path, source, findings)
}

fn role_suffixes(path: &str, source: &Source, findings: &mut Vec<Finding>) {
    for pair in source.tokens.windows(2) {
        let [keyword, name] = pair else { continue };
        let declares = matches!(keyword.text.as_str(), "struct" | "enum" | "trait" | "type");
        let Some(suffix) = ROLE_SUFFIXES.iter().find(|s| name.text.ends_with(*s)) else { continue };
        if declares {
            findings.push(Finding::at(
                Rule::RoleSuffix,
                path,
                name.line,
                format!(
                    "type {} ends in {suffix}, a role that names no responsibility; name the work it does (RS-DONT-08)",
                    name.text
                ),
            ));
        }
    }
}

fn vague_modules(path: &str, source: &Source, findings: &mut Vec<Finding>) {
    let declared = source.items.decls.iter().map(|d| (d.name.as_str(), d.line));
    let inline = source.items.inline_mods.iter().map(|(name, line)| (name.as_str(), *line));
    for (name, line) in declared.chain(inline) {
        if VAGUE_MODULES.contains(&name) {
            findings.push(Finding::at(
                Rule::VagueModule,
                path,
                line,
                format!("module `{name}` names no topic; move each item to the module of its topic (RS-DONT-08)"),
            ));
        }
    }
}

pub fn is_platform_path(path: &str) -> bool {
    path.split('/').any(|part| part == "platform" || part == "platform.rs")
}

fn unsafe_outside_platform(path: &str, source: &Source, findings: &mut Vec<Finding>) {
    if is_platform_path(path) {
        return;
    }
    for token in source.tokens.iter().filter(|t| t.text == "unsafe") {
        findings.push(Finding::at(
            Rule::UnsafeOutsidePlatform,
            path,
            token.line,
            "unsafe outside a platform/ module: wrap the FFI call in a safe function there (RS-DONT-03)".to_owned(),
        ));
    }
}

fn deny_warnings(path: &str, source: &Source, findings: &mut Vec<Finding>) {
    let tokens = &source.tokens;
    let lines: Vec<&str> = source.text.lines().collect();
    for (index, token) in tokens.iter().enumerate() {
        let Some((attr, _)) = attribute(tokens, index, &lines) else { continue };
        let body = tokens.get(attr.body).unwrap_or_default();
        let denies = body.iter().any(|t| matches!(t.text.as_str(), "deny" | "forbid"));
        if denies && body.iter().any(|t| t.text == "warnings") {
            findings.push(Finding::at(
                Rule::DenyWarnings,
                path,
                token.line,
                "deny(warnings) in source breaks the build on every new compiler; -D warnings comes from the command line (RS-DONT-07)".to_owned(),
            ));
        }
    }
}

fn todo_comments(path: &str, source: &Source, findings: &mut Vec<Finding>) {
    for (line, text) in &source.scanned.comments {
        if let Some(marker) = todo_marker(text) {
            findings.push(Finding::at(
                Rule::TodoComment,
                path,
                *line,
                format!("{marker} comment: finish the work in this change or drop the note (AGENTS.md, Done)"),
            ));
        }
    }
}

/// `TODO` or `FIXME` that opens the comment or is followed by `:` or `(`. A prose mention
/// ("no TODO is left") is not a marker.
pub fn todo_marker(comment: &str) -> Option<&'static str> {
    let text =
        comment.trim_start_matches(|c: char| c == '/' || c == '!' || c == '*' || c.is_whitespace());
    ["TODO", "FIXME"].into_iter().find(|marker| {
        let opens = text
            .strip_prefix(marker)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric()));
        opens || text.contains(&format!("{marker}:")) || text.contains(&format!("{marker}("))
    })
}

fn block_on(path: &str, source: &Source, findings: &mut Vec<Finding>) {
    if !is_app_source(path) {
        return;
    }
    for token in
        source.tokens.iter().filter(|t| t.text == "block_on" && !source.is_test_line(t.line))
    {
        findings.push(Finding::at(
            Rule::BlockOn,
            path,
            token.line,
            "block_on in shipped app or hot-path code blocks its thread; spawn the async work on a worker and wake the waiting side once (RS-DONT-06)".to_owned(),
        ));
    }
}

/// An expectation comment: the rules it waives, its reason, and the line it covers.
#[derive(Debug, PartialEq, Eq)]
pub struct Expectation {
    pub line: usize,
    pub rules: Vec<String>,
    pub reason: String,
}

/// Parses `repo-lint: expect(RL001, RL007) reason` from a comment's text.
/// The comment must start with the marker; doc comments and prose that mention it do not count.
pub fn parse_expectation(line: usize, comment: &str) -> Option<Expectation> {
    let rest = comment.trim_start().strip_prefix(EXPECT_MARKER)?;
    let (ids, reason) = rest.split_once(')')?;
    let rules = ids.split(',').map(|id| id.trim().to_owned()).filter(|id| !id.is_empty()).collect();
    Some(Expectation { line, rules, reason: reason.trim().to_owned() })
}

fn apply_expectations(path: &str, source: &Source, mut findings: Vec<Finding>) -> Vec<Finding> {
    let mut extra = Vec::new();
    for (line, text) in &source.scanned.comments {
        let Some(expectation) = parse_expectation(*line, text) else { continue };
        let target = target_line(source, expectation.line);
        if expectation.reason.len() < 10 {
            extra.push(Finding::at(
                Rule::Expectation,
                path,
                *line,
                "an expectation needs a reason that names the cause".to_owned(),
            ));
        }
        for id in &expectation.rules {
            let Some(rule) = Rule::from_id(id).filter(|rule| rule.is_waivable()) else {
                extra.push(Finding::at(
                    Rule::Expectation,
                    path,
                    *line,
                    format!("{id} is not a rule that a comment can waive"),
                ));
                continue;
            };
            let covers =
                |f: &Finding| f.rule == rule && f.line.is_some_and(|l| l == *line || l == target);
            let before = findings.len();
            findings.retain(|f| !(covers(f) && anticheat::is_waivable(f, &expectation.reason)));
            if findings.iter().any(covers) {
                extra.push(Finding::at(
                    Rule::Expectation,
                    path,
                    *line,
                    format!("{id} cannot waive this finding: {}", anticheat::WAIVER_SCOPE),
                ));
            } else if findings.len() == before {
                extra.push(Finding::at(
                    Rule::Expectation,
                    path,
                    *line,
                    format!("expectation for {id} matches no finding: remove the comment"),
                ));
            }
        }
    }
    findings.extend(extra);
    findings
}

/// The line an expectation on `line` covers: the next line with code, or `line` itself when it
/// carries code (a trailing comment).
fn target_line(source: &Source, line: usize) -> usize {
    let has_code =
        |l: usize| source.scanned.code.get(l - 1).is_some_and(|code| !code.trim().is_empty());
    if has_code(line) {
        return line;
    }
    (line + 1..=source.scanned.code.len()).find(|&l| has_code(l)).unwrap_or(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_expectations_with_several_ids() {
        let parsed =
            parse_expectation(4, " repo-lint: expect(RL007, RL013) GL query of the driver name");
        assert_eq!(
            parsed,
            Some(Expectation {
                line: 4,
                rules: vec!["RL007".to_owned(), "RL013".to_owned()],
                reason: "GL query of the driver name".to_owned()
            })
        );
        assert_eq!(parse_expectation(1, " plain comment"), None);
        assert_eq!(parse_expectation(1, "/ Waive with `repo-lint: expect(RL007) reason`."), None);
    }

    #[test]
    fn todo_markers_open_the_comment_or_carry_a_colon() {
        assert_eq!(todo_marker(" TODO handle the error"), Some("TODO"));
        assert_eq!(todo_marker("/ FIXME(owner): wrong offset"), Some("FIXME"));
        assert_eq!(todo_marker(" see the note. TODO: later"), Some("TODO"));
        assert_eq!(todo_marker(" Leave no TODO in a commit."), None);
        assert_eq!(todo_marker(" TODOS are tracked elsewhere"), None);
    }

    #[test]
    fn platform_paths_are_platform_directories_or_files() {
        assert!(is_platform_path("crates/bsp-app/src/platform/windows/caption.rs"));
        assert!(is_platform_path("crates/bsp-store/src/platform.rs"));
        assert!(!is_platform_path("crates/bsp-app/src/shell/platform_bar.rs"));
    }

    #[test]
    fn app_source_is_the_bin_the_ui_crates_and_the_hot_path() {
        assert!(is_app_source("crates/bsp-app/src/main.rs"));
        assert!(is_app_source("crates/ui-library/src/grid.rs"));
        assert!(is_app_source("crates/bsp-capture/src/platform/wgc.rs"));
        assert!(is_app_source("crates/bsp-engine/src/lib.rs"));
        assert!(!is_app_source("crates/bsp-store/src/lib.rs"));
        assert!(!is_app_source("crates/bsp-recorder/src/main.rs"));
        assert!(!is_app_source("crates/bsp-encode/tests/nvenc.rs"));
        assert!(!is_app_source("crates/bsp-app"));
        assert!(!is_app_source("tools/repo-lint/src/main.rs"));
    }

    fn findings_of(text: &str) -> Vec<(Rule, Option<usize>)> {
        check_source("crates/bsp-recorder/src/game.rs", &Source::parse(text.to_owned()), false)
            .into_iter()
            .map(|finding| (finding.rule, finding.line))
            .collect()
    }

    #[test]
    fn an_anti_cheat_waiver_clears_its_line_only() {
        let text = "// repo-lint: expect(RL016) PROCESS_QUERY_LIMITED_INFORMATION for the image path\n\
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);\n\
            let other = OpenProcess(PROCESS_VM_READ, 0, pid);\n";
        assert_eq!(findings_of(text), [(Rule::AntiCheatApi, Some(3))]);
    }

    #[test]
    fn an_anti_cheat_waiver_needs_a_reason() {
        // Too short, and naming no access right, it clears nothing.
        let text = "let handle = OpenProcess(0x1000, 0, pid); // repo-lint: expect(RL016) ok\n";
        assert_eq!(
            findings_of(text),
            [
                (Rule::AntiCheatApi, Some(1)),
                (Rule::Expectation, Some(1)),
                (Rule::Expectation, Some(1))
            ]
        );
    }

    #[test]
    fn only_open_process_can_be_waived() {
        let text = "// repo-lint: expect(RL016) PROCESS_VM_READ to read the score from memory\n\
            let read = ReadProcessMemory(handle, address, buffer, size, read);\n";
        assert_eq!(
            findings_of(text),
            [(Rule::AntiCheatApi, Some(2)), (Rule::Expectation, Some(1))]
        );
    }

    /// RL016 knows the kernel's process table: a waiver clears it only when its reason names
    /// `SystemProcessIdInformation`, the class that reads one pid's image name; any other class,
    /// and `OpenProcess` without its access right, stays a finding.
    #[test]
    fn a_system_information_waiver_must_name_the_process_id_class() {
        let allowed = "// repo-lint: expect(RL016) SystemProcessIdInformation, one pid's image name\n\
            let status = NtQuerySystemInformation(PROCESS_ID_INFORMATION, info, size, None);\n";
        assert_eq!(findings_of(allowed), []);
        let other = "// repo-lint: expect(RL016) SystemHandleInformation to list the handles\n\
            let status = NtQuerySystemInformation(HANDLES, info, size, None);\n";
        let refused = [(Rule::AntiCheatApi, Some(2)), (Rule::Expectation, Some(1))];
        assert_eq!(findings_of(other), refused);
        let bare = "let status = ZwQuerySystemInformation(ID_INFORMATION, info, size, None);\n";
        assert_eq!(findings_of(bare), [(Rule::AntiCheatApi, Some(1))]);
        let open = "// repo-lint: expect(RL016) to read the image path of a game\n\
            let handle = OpenProcess(PROCESS_ALL_ACCESS, 0, pid);\n";
        assert_eq!(findings_of(open), refused);
    }
}
